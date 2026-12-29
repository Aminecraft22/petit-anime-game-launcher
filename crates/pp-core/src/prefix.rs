//! Gestione del prefisso Wine/Proton e degli strumenti di configurazione.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};

use crate::config::Config;
use crate::runner;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WineTool {
    Winecfg,
    Regedit,
    Explorer,
    Taskmgr,
    Console,
}

impl WineTool {
    pub fn command(self) -> &'static str {
        match self {
            Self::Winecfg => "winecfg",
            Self::Regedit => "regedit",
            Self::Explorer => "explorer",
            Self::Taskmgr => "taskmgr",
            Self::Console => "wineconsole",
        }
    }
}

impl fmt::Display for WineTool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.command())
    }
}

/// Percorso `WINEPREFIX` effettivo (`<prefix_dir>/pfx`), usato anche da `launch.rs`.
pub fn pfx(prefix_dir: &Path) -> PathBuf {
    prefix_dir.join("pfx")
}

/// Cartella dati locali / log di Petit Planet dentro il prefisso Wine.
pub fn game_data_dir(prefix_dir: &Path) -> PathBuf {
    pfx(prefix_dir).join("drive_c/users/steamuser/AppData/LocalLow/miHoYo/PetitPlanet")
}

/// Dimensione totale in byte del prefisso (ricorsiva, senza seguire i symlink).
pub fn size_bytes(prefix_dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![prefix_dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            let Ok(entries) = std::fs::read_dir(&path) else {
                continue;
            };
            for entry in entries.flatten() {
                stack.push(entry.path());
            }
        }
    }
    total
}

/// Sposta il prefisso in `<prefix_dir>.bak-<unix_ts>` senza eliminarlo, restituendo il percorso del backup.
pub fn reset(prefix_dir: &Path) -> Result<PathBuf> {
    if std::fs::symlink_metadata(prefix_dir).is_err() {
        bail!("prefisso non trovato: {}", prefix_dir.display());
    }
    let name = prefix_dir
        .file_name()
        .with_context(|| format!("percorso prefisso non valido: {}", prefix_dir.display()))?;
    let parent = prefix_dir.parent().unwrap_or_else(|| Path::new("."));
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let mut base = name.to_os_string();
    base.push(format!(".bak-{ts}"));
    let mut backup = parent.join(&base);
    let mut suffix = 1u32;
    while std::fs::symlink_metadata(&backup).is_ok() {
        let mut alt = base.clone();
        alt.push(format!("-{suffix}"));
        backup = parent.join(alt);
        suffix += 1;
    }

    std::fs::rename(prefix_dir, &backup).with_context(|| {
        format!(
            "impossibile spostare il prefisso {} in {}",
            prefix_dir.display(),
            backup.display()
        )
    })?;
    Ok(backup)
}

fn build_tool_command(umu: &Path, proton_path: &Path, prefix_dir: &Path, tool: WineTool) -> Command {
    let mut cmd = Command::new(umu);
    crate::host_env::apply(&mut cmd);
    cmd.arg(tool.command())
        .env("WINEPREFIX", pfx(prefix_dir))
        .env("PROTONPATH", proton_path)
        .env_remove("UMU_USE_STEAM")
        .current_dir(prefix_dir);
    cmd
}

/// Avvia uno strumento Wine (`winecfg`, `regedit`, `explorer`) nel prefisso tramite `umu-run`.
pub fn run_tool(cfg: &Config, tool: WineTool) -> Result<Child> {
    let proton = runner::resolve(cfg.proton.as_deref())?;
    let umu = runner::umu_run()?;
    std::fs::create_dir_all(&cfg.prefix_dir)
        .with_context(|| format!("creazione di {}", cfg.prefix_dir.display()))?;
    let mut cmd = build_tool_command(&umu, &proton.path, &cfg.prefix_dir, tool);
    cmd.spawn()
        .with_context(|| format!("avvio di {} tramite {}", tool.command(), umu.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn path_helpers_build_expected_paths() {
        let base = Path::new("/home/user/.local/share/petit-anime-game-launcher/prefix");
        assert_eq!(pfx(base), base.join("pfx"));
        assert_eq!(
            game_data_dir(base),
            base.join("pfx/drive_c/users/steamuser/AppData/LocalLow/miHoYo/PetitPlanet")
        );
    }

    #[test]
    fn size_bytes_is_recursive_and_does_not_follow_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("prefix");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(prefix.join("pfx/drive_c")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        std::fs::write(prefix.join("pfx/a.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(prefix.join("pfx/drive_c/b.bin"), vec![1u8; 250]).unwrap();
        std::fs::write(outside.join("huge.bin"), vec![2u8; 10_000]).unwrap();

        // Symlink to outside directory and symlink to outside file must NOT be followed.
        std::os::unix::fs::symlink(&outside, prefix.join("pfx/ext_dir")).unwrap();
        std::os::unix::fs::symlink(outside.join("huge.bin"), prefix.join("pfx/ext_file")).unwrap();
        // Self-referencing symlink loop must not hang.
        std::os::unix::fs::symlink(&prefix, prefix.join("pfx/loop")).unwrap();

        assert_eq!(size_bytes(&prefix), 350);
        assert_eq!(size_bytes(&dir.path().join("missing")), 0);
    }

    #[test]
    fn reset_creates_backup_without_deleting_and_handles_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("my.prefix");
        std::fs::create_dir_all(prefix.join("pfx")).unwrap();
        std::fs::write(prefix.join("pfx/system.reg"), b"regdata").unwrap();

        let bak1 = reset(&prefix).unwrap();
        assert!(!prefix.exists());
        assert!(bak1.is_dir());
        assert_eq!(std::fs::read(bak1.join("pfx/system.reg")).unwrap(), b"regdata");
        let bak1_name = bak1.file_name().unwrap().to_string_lossy();
        assert!(
            bak1_name.starts_with("my.prefix.bak-"),
            "unexpected backup name: {bak1_name}"
        );

        // Recreate prefix and reset again within same second -> must not overwrite bak1.
        std::fs::create_dir_all(prefix.join("pfx")).unwrap();
        std::fs::write(prefix.join("pfx/system.reg"), b"regdata2").unwrap();
        let bak2 = reset(&prefix).unwrap();
        assert_ne!(bak1, bak2);
        assert_eq!(std::fs::read(bak1.join("pfx/system.reg")).unwrap(), b"regdata");
        assert_eq!(std::fs::read(bak2.join("pfx/system.reg")).unwrap(), b"regdata2");

        // Resetting a missing prefix returns an error.
        assert!(reset(&prefix).is_err());
    }

    #[test]
    fn build_tool_command_sets_expected_env_and_unsets_umu_use_steam() {
        let umu = Path::new("/usr/bin/umu-run");
        let proton = Path::new("/opt/dwproton-10");
        let prefix = Path::new("/tmp/pp-prefix");

        let cmd = build_tool_command(umu, proton, prefix, WineTool::Winecfg);
        assert_eq!(cmd.get_program(), OsStr::new("/usr/bin/umu-run"));
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, vec![OsStr::new("winecfg")]);
        assert_eq!(cmd.get_current_dir(), Some(prefix));

        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(envs.contains(&(OsStr::new("WINEPREFIX"), Some(OsStr::new("/tmp/pp-prefix/pfx")))));
        assert!(envs.contains(&(OsStr::new("PROTONPATH"), Some(OsStr::new("/opt/dwproton-10")))));
        assert!(envs.contains(&(OsStr::new("UMU_USE_STEAM"), None)));

        assert_eq!(WineTool::Regedit.command(), "regedit");
        assert_eq!(WineTool::Explorer.command(), "explorer");
    }
}
