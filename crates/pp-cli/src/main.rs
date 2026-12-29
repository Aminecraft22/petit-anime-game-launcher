use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand, ValueEnum};
use pp_core::components::{self, RunnerFamily};
use pp_core::config::{Config, IntelFixMode};
use pp_core::prefix::{self, WineTool};
use pp_core::sophon::{self, Progress, VerifyMode};
use pp_core::{accounts, api, diagnostics, gpu, intel_fix, launch, logging, paths, runner, umu};
use tokio::sync::mpsc;

#[derive(Parser)]
#[command(name = "ppl", about = "Launcher di Petit Planet per Linux (riga di comando)")]
struct Cli {
    /// Usa questa cartella del gioco invece di quella in configurazione.
    #[arg(long, global = true)]
    game_dir: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Mostra GPU, driver, Proton e versione del gioco.
    Status,
    /// Usa il gioco e il prefisso già installati da anime-games-launcher.
    ImportAgl,
    /// Controlla i file del gioco (senza --full: solo dimensioni).
    Verify {
        #[arg(long)]
        full: bool,
    },
    /// Installa o aggiorna il gioco.
    Install,
    /// Verifica completa (MD5) e riscarica i file danneggiati.
    Repair,
    /// Avvia il gioco.
    Launch {
        /// Mostra solo il comando, senza avviare.
        #[arg(long)]
        dry_run: bool,
    },
    /// Gestisce "Fix OLD Intel Integrated Graphics".
    IntelFix {
        #[command(subcommand)]
        action: FixAction,
    },
    /// Gestisce i runner Proton (dwproton, GE-Proton).
    Runners {
        #[command(subcommand)]
        action: RunnersAction,
    },
    /// Gestisce il prefisso Wine/Proton.
    Prefix {
        #[command(subcommand)]
        action: PrefixAction,
    },
    /// Gestisce umu-run (scaricabile dal launcher).
    Umu {
        #[command(subcommand)]
        action: UmuAction,
    },
    /// Gestisce più account di Petit Planet.
    Accounts {
        #[command(subcommand)]
        action: AccountsAction,
    },
    /// Stampa il rapporto diagnostico pronto per una segnalazione.
    Diagnostics,
}

#[derive(Subcommand)]
enum UmuAction {
    /// Mostra il percorso e la versione di umu-run.
    Status,
    /// Scarica e installa l'ultima release di umu-run gestita dal launcher.
    Install,
}

#[derive(Subcommand)]
enum AccountsAction {
    /// Elenca gli account salvati.
    List,
    /// Salva l'account attualmente nel prefisso con questo nome.
    Save { name: String },
    /// Passa a un account salvato.
    Switch { name: String },
    /// Salva l'account attuale e prepara un nuovo account vuoto.
    New { name: String },
    /// Rinomina un account salvato.
    Rename { old: String, new: String },
    /// Rimuove un account salvato.
    Remove { name: String },
}

#[derive(Subcommand)]
enum RunnersAction {
    /// Elenca i runner installati o disponibili online (--remote).
    List {
        /// Interroga le API remote (dwproton e GE-Proton).
        #[arg(long)]
        remote: bool,
        /// Numero massimo di release per famiglia con --remote.
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Scarica e installa un runner remoto per nome (es. dwproton-...).
    Install { name: String },
    /// Rimuove un runner gestito dal launcher.
    Remove { name: String },
}

#[derive(Subcommand)]
enum PrefixAction {
    /// Mostra percorsi, stato e dimensione del prefisso.
    Info,
    /// Sposta il prefisso in un backup (.bak-<timestamp>) senza eliminarlo.
    Reset,
    /// Avvia winecfg nel prefisso.
    Winecfg,
    /// Avvia regedit nel prefisso.
    Regedit,
    /// Avvia explorer nel prefisso.
    Explorer,
}

#[derive(Subcommand)]
enum FixAction {
    /// Installa il driver patchato (predefinito: build di ~/Progetti/mesa-pp).
    Install {
        #[arg(long)]
        from: Option<PathBuf>,
    },
    /// Scarica e installa il driver precompilato da GitHub Releases.
    Download,
    Uninstall,
    /// auto = solo su GPU Intel Gen9.
    Mode { mode: Mode },
    /// Accende/spegne i singoli interruttori (on/off).
    Set {
        #[arg(long)]
        no_stencil_pma: Option<Toggle>,
        #[arg(long)]
        stencil_stall: Option<Toggle>,
        #[arg(long)]
        draw_stall: Option<Toggle>,
        #[arg(long)]
        dxvk_disable_gpl: Option<Toggle>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Toggle {
    On,
    Off,
}

impl Toggle {
    fn b(self) -> bool {
        matches!(self, Toggle::On)
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Auto,
    On,
    Off,
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else if bytes >= 1_000 {
        format!("{:.1} KB", bytes as f64 / 1e3)
    } else {
        format!("{bytes} B")
    }
}

fn progress_printer() -> (sophon::ProgressTx, tokio::task::JoinHandle<()>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<Progress>();
    let h = tokio::spawn(async move {
        let mut last = Instant::now();
        let started = Instant::now();
        while let Some(p) = rx.recv().await {
            match p {
                Progress::Stage(s) => println!("==> {s}"),
                Progress::Warning(w) => println!("  ! {w}"),
                Progress::Verify { done, total } => {
                    if done == total || last.elapsed().as_millis() > 1000 {
                        last = Instant::now();
                        println!("  verifica {done}/{total}");
                    }
                }
                Progress::Download { done, total } => {
                    if done == total || last.elapsed().as_millis() > 2000 {
                        last = Instant::now();
                        let secs = started.elapsed().as_secs_f64().max(0.1);
                        println!(
                            "  {:.1}/{:.1} GB ({:.1}%) {:.1} MB/s",
                            done as f64 / 1e9,
                            total as f64 / 1e9,
                            if total > 0 { done as f64 * 100.0 / total as f64 } else { 100.0 },
                            done as f64 / 1e6 / secs
                        );
                    }
                }
            }
        }
    });
    (tx, h)
}

async fn manifests(cfg: &Config) -> Result<(String, Vec<sophon::LoadedManifest>, pp_core::reqwest::Client)> {
    let client = api::http_client()?;
    let branches = api::get_branches(&client).await?;
    let build = api::get_build(&client, &branches.main).await?;
    let m = sophon::manifest::fetch_for(&client, &build, &cfg.voice_languages).await?;
    Ok((build.tag, m, client))
}

#[tokio::main]
async fn main() -> Result<()> {
    if let Err(e) = pp_core::paths::migrate_legacy() {
        eprintln!("Migrazione dei dati dal vecchio nome non riuscita: {e}");
    }
    logging::init("ppl");
    let cli = Cli::parse();
    let mut cfg = Config::load()?;
    if let Some(d) = cli.game_dir.clone() {
        cfg.game_dir = d;
    }

    match cli.cmd {
        Cmd::Status => {
            println!("Configurazione: {}", paths::config_file().display());
            for g in gpu::detect() {
                println!("GPU: {} driver={} gen9={}", g.label(), g.driver, g.is_intel_gen9());
            }
            println!(
                "Fix OLD Intel Integrated Graphics: modo={:?} attivo={} driver installato={}",
                cfg.intel_fix,
                intel_fix::active(&cfg),
                intel_fix::is_installed()
            );
            match runner::resolve(cfg.proton.as_deref()) {
                Ok(p) => println!("Proton: {} ({})", p.name, p.path.display()),
                Err(e) => println!("Proton: {e}"),
            }
            println!("Cartella gioco: {}", cfg.game_dir.display());
            println!("Prefisso: {}", cfg.prefix_dir.display());
            println!(
                "Versione installata: {}",
                sophon::installed_version(&cfg.game_dir).unwrap_or_else(|| "nessuna".into())
            );
            let client = api::http_client()?;
            match api::get_branches(&client).await {
                Ok(b) => println!("Versione disponibile: {}", b.main.tag),
                Err(e) => println!("Versione disponibile: errore ({e})"),
            }
        }
        Cmd::ImportAgl => {
            let game = paths::agl_game_dir();
            let pfx = paths::agl_prefix_dir();
            if !game.join(pp_core::GAME_EXE).is_file() {
                bail!("gioco di anime-games-launcher non trovato in {}", game.display());
            }
            cfg.game_dir = game;
            if pfx.join("pfx").is_dir() && !paths::prefix_initialized(&cfg.prefix_dir) {
                std::fs::create_dir_all(&cfg.prefix_dir)?;
                let st = std::process::Command::new("cp")
                    .args(["-a", "--reflink=auto"])
                    .arg(pfx.join("."))
                    .arg(&cfg.prefix_dir)
                    .status()?;
                if !st.success() {
                    bail!("copia del prefisso fallita");
                }
                println!("Prefisso copiato in {}", cfg.prefix_dir.display());
            }
            cfg.save()?;
            println!("Gioco: {}", cfg.game_dir.display());
        }
        Cmd::Verify { full } => {
            let (tag, m, _client) = manifests(&cfg).await?;
            let (tx, h) = progress_printer();
            let mode = if full { VerifyMode::Full } else { VerifyMode::Fast };
            let bad = sophon::verify(&cfg.game_dir, &m, mode, cfg.download_threads, Some(tx)).await?;
            h.await?;
            println!("Versione {tag}: {} file da riparare", bad.len());
            for j in bad.iter().take(20) {
                println!("  {}", j.asset.name);
            }
        }
        Cmd::Install | Cmd::Repair => {
            let full = matches!(cli.cmd, Cmd::Repair);
            let (tag, m, client) = manifests(&cfg).await?;
            let (tx, h) = progress_printer();
            let mode = if full { VerifyMode::Full } else { VerifyMode::Fast };
            sophon::sync(&client, &cfg.game_dir, &tag, &m, mode, cfg.download_threads, Some(tx)).await?;
            h.await?;
            println!("Petit Planet {tag} pronto in {}", cfg.game_dir.display());
        }
        Cmd::Launch { dry_run } => {
            let plan = launch::plan(&cfg)?;
            println!("Proton: {}  Fix Intel: {}", plan.proton, plan.intel_fix);
            for (k, v) in &plan.env {
                println!("  {k}={v}");
            }
            println!("  {} {}", plan.program.display(), plan.args.join(" "));
            if dry_run {
                return Ok(());
            }
            let res = launch::run(&plan).await?;
            println!("Gioco terminato (codice {}), log: {}", res.exit_text(), res.log.display());
            if res.hangs.is_empty() {
                println!("Nessun GPU hang rilevato.");
            } else {
                println!("ATTENZIONE: GPU hang rilevati durante la sessione:");
                for h in &res.hangs {
                    println!("  {}", h.line);
                }
                if !plan.intel_fix {
                    println!("Prova ad attivare: ppl intel-fix mode on");
                }
            }
        }
        Cmd::IntelFix { action } => match action {
            FixAction::Install { from } => {
                let lib = from.unwrap_or_else(intel_fix::default_build_lib);
                intel_fix::install_from(&lib)?;
                println!("Driver installato in {}", intel_fix::driver_dir().display());
            }
            FixAction::Download => {
                let client = api::http_client()?;
                let (tx, h) = progress_printer();
                let res = intel_fix::download_and_install(&client, Some(tx)).await;
                let _ = h.await;
                res?;
                println!("Driver installato in {}", intel_fix::driver_dir().display());
            }
            FixAction::Uninstall => {
                intel_fix::uninstall()?;
                println!("Driver rimosso");
            }
            FixAction::Mode { mode } => {
                cfg.intel_fix = match mode {
                    Mode::Auto => IntelFixMode::Auto,
                    Mode::On => IntelFixMode::On,
                    Mode::Off => IntelFixMode::Off,
                };
                cfg.save()?;
                println!("Fix OLD Intel Integrated Graphics: {:?} (attivo ora: {})", cfg.intel_fix, intel_fix::active(&cfg));
            }
            FixAction::Set { no_stencil_pma, stencil_stall, draw_stall, dxvk_disable_gpl } => {
                let o = &mut cfg.intel_fix_options;
                if let Some(t) = no_stencil_pma { o.no_stencil_pma = t.b(); }
                if let Some(t) = stencil_stall { o.stencil_stall = t.b(); }
                if let Some(t) = draw_stall { o.draw_stall = t.b(); }
                if let Some(t) = dxvk_disable_gpl { o.dxvk_disable_gpl = t.b(); }
                cfg.save()?;
                println!("{:?}", cfg.intel_fix_options);
            }
        },
        Cmd::Runners { action } => match action {
            RunnersAction::List { remote, limit } => {
                let installed = components::installed();
                if !remote {
                    if installed.is_empty() {
                        println!("Nessun runner installato.");
                    } else {
                        for r in &installed {
                            let tag = if r.managed { "gestito" } else { "esterno" };
                            println!("{} [{}] ({})", r.name, tag, r.path.display());
                        }
                    }
                } else {
                    let client = api::http_client()?;
                    let installed_names: std::collections::HashSet<&str> =
                        installed.iter().map(|r| r.name.as_str()).collect();
                    for family in RunnerFamily::ALL {
                        println!("=== {family} ===");
                        let list = components::list_remote(&client, family, limit).await?;
                        if list.is_empty() {
                            println!("  (nessuna release compatibile)");
                        }
                        for r in list {
                            let mark = if installed_names.contains(r.name.as_str()) {
                                " [installato]"
                            } else {
                                ""
                            };
                            let date = r.published.get(..10).unwrap_or(r.published.as_str());
                            println!(
                                "  {:<28} {:>9}  {}{}",
                                r.name,
                                format_bytes(r.size),
                                date,
                                mark
                            );
                        }
                    }
                }
            }
            RunnersAction::Install { name } => {
                let client = api::http_client()?;
                let mut found = None;
                let mut errors = Vec::new();
                for family in RunnerFamily::ALL {
                    match components::list_remote(&client, family, 30).await {
                        Ok(list) => {
                            if let Some(r) = list.into_iter().find(|r| r.name == name) {
                                found = Some(r);
                                break;
                            }
                        }
                        Err(e) => errors.push(format!("{family}: {e}")),
                    }
                }
                let Some(remote_runner) = found else {
                    if errors.is_empty() {
                        bail!("runner '{name}' non trovato tra le release remote");
                    } else {
                        bail!(
                            "runner '{name}' non trovato (errori API: {})",
                            errors.join("; ")
                        );
                    }
                };
                let (tx, h) = progress_printer();
                let res = components::install(&client, &remote_runner, Some(tx)).await;
                let _ = h.await;
                let dest = res?;
                println!("Runner {} installato in {}", remote_runner.name, dest.display());
            }
            RunnersAction::Remove { name } => {
                components::uninstall(&name)?;
                println!("Runner '{name}' rimosso.");
            }
        },
        Cmd::Prefix { action } => match action {
            PrefixAction::Info => {
                let pfx = prefix::pfx(&cfg.prefix_dir);
                let data = prefix::game_data_dir(&cfg.prefix_dir);
                let init = paths::prefix_initialized(&cfg.prefix_dir);
                let size = prefix::size_bytes(&cfg.prefix_dir);
                println!("Prefisso: {}", cfg.prefix_dir.display());
                println!("WINEPREFIX: {}", pfx.display());
                println!("Inizializzato: {}", if init { "sì" } else { "no" });
                println!(
                    "Dati di gioco: {} ({})",
                    data.display(),
                    if data.is_dir() { "presenti" } else { "assenti" }
                );
                println!("Dimensione: {} ({size} byte)", format_bytes(size));
            }
            PrefixAction::Reset => {
                let bak = prefix::reset(&cfg.prefix_dir)?;
                println!("Prefisso spostato in backup: {}", bak.display());
            }
            PrefixAction::Winecfg | PrefixAction::Regedit | PrefixAction::Explorer => {
                let tool = match action {
                    PrefixAction::Winecfg => WineTool::Winecfg,
                    PrefixAction::Regedit => WineTool::Regedit,
                    PrefixAction::Explorer => WineTool::Explorer,
                    _ => unreachable!(),
                };
                let mut child = prefix::run_tool(&cfg, tool)?;
                let status = child.wait()?;
                if !status.success() {
                    bail!("{tool} terminato con stato {status}");
                }
            }
        },
        Cmd::Umu { action } => match action {
            UmuAction::Status => {
                match runner::umu_run() {
                    Ok(p) => println!("umu-run: {}", p.display()),
                    Err(e) => println!("umu-run: {e}"),
                }
                println!(
                    "Gestito dal launcher: {} (versione: {})",
                    umu::managed_path().display(),
                    umu::installed_version().unwrap_or_else(|| "non installato".into())
                );
            }
            UmuAction::Install => {
                let client = api::http_client()?;
                let (tx, h) = progress_printer();
                let res = umu::install(&client, Some(tx)).await;
                let _ = h.await;
                let path = res?;
                println!(
                    "umu-run {} installato in {}",
                    umu::installed_version().unwrap_or_default(),
                    path.display()
                );
            }
        },
        Cmd::Accounts { action } => match action {
            AccountsAction::List => {
                let cur = accounts::current();
                let list = accounts::list();
                if list.is_empty() {
                    println!("Nessun account salvato.");
                } else {
                    for name in list {
                        let mark = if cur.as_deref() == Some(name.as_str()) { " *" } else { "" };
                        println!("{name}{mark}");
                    }
                }
            }
            AccountsAction::Save { name } => {
                accounts::save_current_as(&cfg.prefix_dir, &name)?;
                println!("Account '{name}' salvato.");
            }
            AccountsAction::Switch { name } => {
                accounts::switch_to(&cfg.prefix_dir, &name)?;
                println!("Account attivo: '{name}'.");
            }
            AccountsAction::New { name } => {
                accounts::new_empty(&cfg.prefix_dir, &name)?;
                println!("Nuovo account '{name}' pronto: avvia il gioco per accedere.");
            }
            AccountsAction::Rename { old, new } => {
                accounts::rename(&old, &new)?;
                println!("Account '{old}' rinominato in '{new}'.");
            }
            AccountsAction::Remove { name } => {
                accounts::remove(&name)?;
                println!("Account '{name}' rimosso.");
            }
        },
        Cmd::Diagnostics => {
            println!("{}", diagnostics::report(&cfg));
        }
    }
    Ok(())
}
