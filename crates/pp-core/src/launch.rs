//! Avvio del gioco tramite umu-run + Proton.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use tokio::process::Command;

use crate::config::Config;
use crate::{gpu, intel_fix, paths, runner, GAME_EXE};

#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub intel_fix: bool,
    pub proton: String,
}

#[derive(Debug)]
pub struct LaunchResult {
    pub exit_code: Option<i32>,
    pub hangs: Vec<gpu::HangReport>,
    pub log: PathBuf,
    pub duration_secs: u64,
    pub stats: crate::stats::Stats,
}

fn set_env(env: &mut Vec<(String, String)>, key: String, val: String) {
    if let Some((_, existing)) = env.iter_mut().find(|(k, _)| *k == key) {
        *existing = val;
    } else {
        env.push((key, val));
    }
}

fn build_plan(
    cfg: &Config,
    proton: runner::Proton,
    umu: PathBuf,
    fix: bool,
    fix_env: Vec<(String, String)>,
) -> Result<LaunchPlan> {
    let exe = cfg.game_dir.join(GAME_EXE);
    if !exe.is_file() {
        bail!("gioco non installato: manca {}", exe.display());
    }
    let pfx = crate::prefix::pfx(&cfg.prefix_dir);

    let mut env: Vec<(String, String)> = vec![
        ("WINEPREFIX".into(), pfx.display().to_string()),
        ("PROTONPATH".into(), proton.path.display().to_string()),
        ("UMU_USE_STEAM".into(), "1".into()),
        ("STORE".into(), "none".into()),
    ];
    if fix {
        for (k, v) in fix_env {
            set_env(&mut env, k, v);
        }
    }
    if cfg.mangohud {
        set_env(&mut env, "MANGOHUD".into(), "1".into());
    }
    if cfg.wayland {
        set_env(&mut env, "PROTON_ENABLE_WAYLAND".into(), "1".into());
    }
    if cfg.fsr {
        // Richiede un Proton con supporto FSR (GE-Proton / dwproton) e una
        // risoluzione di gioco inferiore a quella dello schermo.
        set_env(&mut env, "WINE_FULLSCREEN_FSR".into(), "1".into());
        set_env(
            &mut env,
            "WINE_FULLSCREEN_FSR_STRENGTH".into(),
            cfg.fsr_strength.min(5).to_string(),
        );
    }
    for (k, v) in &cfg.env {
        set_env(&mut env, k.clone(), v.clone());
    }

    let mut game: Vec<String> = Vec::new();
    if cfg.gamescope {
        game.extend(["gamescope".into(), "-f".into(), "--".into()]);
    }
    if cfg.gamemode {
        game.push("gamemoderun".into());
    }
    game.push(umu.display().to_string());
    game.push(exe.display().to_string());
    game.extend(cfg.game_args.iter().cloned());

    let mut argv = apply_launch_command(&cfg.launch_command, game)?;
    let program = PathBuf::from(argv.remove(0));
    Ok(LaunchPlan { program, args: argv, env, cwd: cfg.game_dir.clone(), intel_fix: fix, proton: proton.name })
}

/// Divide una riga di comando in parole, rispettando le virgolette.
fn split_words(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                in_word = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    in_word = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            (None, c) => {
                cur.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        bail!("comando di avvio: virgolette non chiuse");
    }
    if in_word {
        words.push(cur);
    }
    Ok(words)
}

/// Applica il comando di avvio personalizzato: `%command%` diventa il comando
/// del gioco; senza `%command%` il gioco viene aggiunto in fondo.
pub fn apply_launch_command(template: &str, game: Vec<String>) -> Result<Vec<String>> {
    let words = split_words(template)?;
    if words.is_empty() {
        return Ok(game);
    }
    if !words.iter().any(|w| w == "%command%") {
        let mut out = words;
        out.extend(game);
        return Ok(out);
    }
    let mut out = Vec::new();
    for w in words {
        if w == "%command%" {
            out.extend(game.iter().cloned());
        } else {
            out.push(w);
        }
    }
    Ok(out)
}

pub fn plan(cfg: &Config) -> Result<LaunchPlan> {
    let exe = cfg.game_dir.join(GAME_EXE);
    if !exe.is_file() {
        bail!("gioco non installato: manca {}", exe.display());
    }
    let proton = runner::resolve(cfg.proton.as_deref())?;
    let umu = runner::umu_run()?;
    let fix = intel_fix::active(cfg);
    let fix_env = if fix { intel_fix::env(cfg)? } else { Vec::new() };
    build_plan(cfg, proton, umu, fix, fix_env)
}

/// Avvia il gioco e aspetta che termini, poi controlla i GPU hang.
pub async fn run(plan: &LaunchPlan) -> Result<LaunchResult> {
    if let Some((_, pfx)) = plan.env.iter().rfind(|(k, _)| k == "WINEPREFIX") {
        std::fs::create_dir_all(pfx)?;
    }
    let start = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let started = Instant::now();
    let logs = paths::logs_dir();
    std::fs::create_dir_all(&logs)?;
    let log = logs.join(format!("game-{start}.log"));
    let out = std::fs::File::create(&log)?;

    tracing::info!(
        program = %plan.program.display(),
        args = ?plan.args,
        proton = %plan.proton,
        intel_fix = plan.intel_fix,
        log = %log.display(),
        "avvio gioco"
    );

    let mut cmd = Command::new(&plan.program);
    crate::host_env::apply(cmd.as_std_mut());
    let status = cmd
        .args(&plan.args)
        .envs(plan.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .spawn()
        .with_context(|| format!("avvio di {}", plan.program.display()))?
        .wait()
        .await?;

    let end = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let duration_secs = started.elapsed().as_secs();
    let stats = crate::stats::Stats::add_session(duration_secs, end);
    let hangs = gpu::find_hangs(&format!("@{start}"));
    tracing::info!(
        exit_code = ?status.code(),
        duration_secs,
        gpu_hangs = hangs.len(),
        "gioco terminato"
    );
    if !hangs.is_empty() {
        for h in &hangs {
            tracing::warn!(hang = %h.line, intel_fix = plan.intel_fix, "rilevato GPU hang durante la sessione");
        }
    }
    Ok(LaunchResult { exit_code: status.code(), hangs, log, duration_secs, stats })
}

impl LaunchResult {
    pub fn exit_text(&self) -> String {
        match self.exit_code {
            Some(c) => c.to_string(),
            None => "terminato da un segnale".into(),
        }
    }
}

/// Petit Planet è già in esecuzione? (cerca `PetitPlanet.exe` in /proc)
pub fn game_running() -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else { return false };
    entries.flatten().any(|e| {
        e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit())
            && std::fs::read_to_string(e.path().join("comm")).map(|c| c.trim() == GAME_EXE).unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_command_template() {
        let game = || vec!["umu-run".to_string(), "Game.exe".to_string()];
        assert_eq!(apply_launch_command("", game()).unwrap(), game());
        assert_eq!(apply_launch_command("%command%", game()).unwrap(), game());
        assert_eq!(
            apply_launch_command("gamescope -f -- %command% -foo", game()).unwrap(),
            vec!["gamescope", "-f", "--", "umu-run", "Game.exe", "-foo"]
        );
        assert_eq!(apply_launch_command("strace -f", game()).unwrap(), vec!["strace", "-f", "umu-run", "Game.exe"]);
        assert_eq!(
            apply_launch_command("env 'A B=1' %command%", game()).unwrap(),
            vec!["env", "A B=1", "umu-run", "Game.exe"]
        );
        assert!(apply_launch_command("env 'A", game()).is_err());
    }

    fn test_proton() -> runner::Proton {
        runner::Proton { name: "dwproton-10".into(), path: PathBuf::from("/opt/dwproton-10") }
    }

    #[test]
    fn build_plan_requires_exe() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::default();
        cfg.game_dir = dir.path().to_path_buf();
        assert!(build_plan(&cfg, test_proton(), PathBuf::from("/usr/bin/umu-run"), false, vec![]).is_err());
    }

    #[test]
    fn build_plan_env_overrides_and_wrappers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(GAME_EXE), b"exe").unwrap();

        let mut cfg = Config::default();
        cfg.game_dir = dir.path().to_path_buf();
        cfg.prefix_dir = dir.path().join("prefix");
        cfg.gamemode = true;
        cfg.mangohud = true;
        cfg.game_args = vec!["-screen-fullscreen".into(), "0".into()];
        cfg.env.insert("WINEPREFIX".into(), "/custom/pfx".into());
        cfg.env.insert("STORE".into(), "epic".into());
        cfg.env.insert("EXTRA".into(), "1".into());

        let fix_env = vec![
            ("VK_DRIVER_FILES".into(), "/tmp/icd.json".into()),
            ("PP_NO_STENCIL_PMA".into(), "1".into()),
        ];
        let p = build_plan(&cfg, test_proton(), PathBuf::from("/usr/bin/umu-run"), true, fix_env).unwrap();

        assert_eq!(p.program, PathBuf::from("gamemoderun"));
        assert_eq!(
            p.args,
            vec![
                "/usr/bin/umu-run",
                &dir.path().join(GAME_EXE).display().to_string(),
                "-screen-fullscreen",
                "0",
            ]
        );
        assert!(p.intel_fix);
        assert_eq!(p.proton, "dwproton-10");
        assert_eq!(p.cwd, dir.path());

        // Overridden keys must appear once with the user's value.
        let wineprefixes: Vec<_> = p.env.iter().filter(|(k, _)| k == "WINEPREFIX").collect();
        assert_eq!(wineprefixes.len(), 1);
        assert_eq!(wineprefixes[0].1, "/custom/pfx");
        let stores: Vec<_> = p.env.iter().filter(|(k, _)| k == "STORE").collect();
        assert_eq!(stores.len(), 1);
        assert_eq!(stores[0].1, "epic");
        assert!(p.env.iter().any(|(k, v)| k == "MANGOHUD" && v == "1"));
        assert!(p.env.iter().any(|(k, v)| k == "VK_DRIVER_FILES" && v == "/tmp/icd.json"));
        assert!(p.env.iter().any(|(k, v)| k == "EXTRA" && v == "1"));
    }

    #[test]
    fn build_plan_without_gamemode() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(GAME_EXE), b"exe").unwrap();
        let mut cfg = Config::default();
        cfg.game_dir = dir.path().to_path_buf();
        cfg.gamemode = false;

        let p = build_plan(&cfg, test_proton(), PathBuf::from("/usr/bin/umu-run"), false, vec![]).unwrap();
        assert_eq!(p.program, PathBuf::from("/usr/bin/umu-run"));
        assert_eq!(p.args, vec![dir.path().join(GAME_EXE).display().to_string()]);
    }

    #[test]
    fn build_plan_fsr() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(GAME_EXE), b"exe").unwrap();

        let mut cfg = Config::default();
        cfg.game_dir = dir.path().to_path_buf();
        cfg.fsr = true;
        cfg.fsr_strength = 3;

        let p = build_plan(&cfg, test_proton(), PathBuf::from("/usr/bin/umu-run"), false, vec![]).unwrap();
        assert_eq!(p.args, vec![dir.path().join(GAME_EXE).display().to_string()]);
        assert!(p.env.iter().any(|(k, v)| k == "WINE_FULLSCREEN_FSR" && v == "1"));
        assert!(p.env.iter().any(|(k, v)| k == "WINE_FULLSCREEN_FSR_STRENGTH" && v == "3"));

        // Strength > 5 viene limitata a 5.
        cfg.fsr_strength = 9;
        cfg.game_args = vec!["-custom".into()];
        let p2 = build_plan(&cfg, test_proton(), PathBuf::from("/usr/bin/umu-run"), false, vec![]).unwrap();
        assert!(p2.args.iter().any(|a| a == "-custom"));
        assert!(p2.env.iter().any(|(k, v)| k == "WINE_FULLSCREEN_FSR_STRENGTH" && v == "5"));

        // Con fsr=false nessuna variabile FSR viene impostata.
        cfg.fsr = false;
        let p3 = build_plan(&cfg, test_proton(), PathBuf::from("/usr/bin/umu-run"), false, vec![]).unwrap();
        assert!(!p3.env.iter().any(|(k, _)| k == "WINE_FULLSCREEN_FSR"));
        assert!(!p3.env.iter().any(|(k, _)| k == "WINE_FULLSCREEN_FSR_STRENGTH"));
    }

    #[test]
    fn exit_text_formats_code_and_signal() {
        let r_ok = LaunchResult {
            exit_code: Some(0),
            hangs: vec![],
            log: PathBuf::new(),
            duration_secs: 1,
            stats: crate::stats::Stats::default(),
        };
        assert_eq!(r_ok.exit_text(), "0");
        let r_sig = LaunchResult { exit_code: None, ..r_ok };
        assert_eq!(r_sig.exit_text(), "terminato da un segnale");
    }
}
