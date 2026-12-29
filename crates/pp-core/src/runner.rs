//! Ricerca di Proton e di umu-run.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use crate::paths;

#[derive(Debug, Clone)]
pub struct Proton {
    pub name: String,
    pub path: PathBuf,
}

fn is_proton(dir: &Path) -> bool {
    dir.join("proton").is_file()
}

fn scan(dir: &Path, out: &mut Vec<Proton>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if is_proton(&p) {
            out.push(Proton {
                name: e.file_name().to_string_lossy().to_string(),
                path: p,
            });
        }
    }
}

fn list_in(dirs: &[PathBuf]) -> Vec<Proton> {
    let mut out = Vec::new();
    for dir in dirs {
        scan(dir, &mut out);
    }
    out.sort_by_key(|p| (!p.name.starts_with("dwproton"), std::cmp::Reverse(p.name.clone())));
    let mut seen = HashSet::new();
    out.retain(|p| {
        let key = p.path.canonicalize().unwrap_or_else(|_| p.path.clone());
        seen.insert(key)
    });
    out
}

/// Proton disponibili, dwproton per primi (l'unico testato con Petit Planet).
pub fn list() -> Vec<Proton> {
    let home = paths::home();
    list_in(&[
        paths::runners_dir(),
        home.join(".local/share/anime-games-launcher/packages/persistent/ff748b3efc59b21a-lua_proton/versions"),
        home.join(".local/share/Steam/compatibilitytools.d"),
        home.join(".steam/root/compatibilitytools.d"),
    ])
}

pub fn resolve(configured: Option<&Path>) -> Result<Proton> {
    if let Some(p) = configured.filter(|p| !p.as_os_str().is_empty()) {
        if !is_proton(p) {
            bail!("Proton non valido: {}", p.display());
        }
        return Ok(Proton {
            name: p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            path: p.to_path_buf(),
        });
    }
    list()
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("nessun Proton trovato: installa dwproton"))
}

fn umu_run_in(candidates: &[PathBuf]) -> Result<PathBuf> {
    for p in candidates {
        if p.is_file() {
            return Ok(p.clone());
        }
    }
    bail!("umu-run non trovato: puoi scaricarlo dal launcher oppure installare umu-launcher")
}

/// `umu-run`: sistema (`/usr/bin`, `~/.local/bin`), gestito dal launcher,
/// oppure quello di anime-games-launcher.
pub fn umu_run() -> Result<PathBuf> {
    umu_run_in(&[
        PathBuf::from("/usr/bin/umu-run"),
        paths::home().join(".local/bin/umu-run"),
        crate::umu::managed_path(),
        paths::home().join(".local/share/anime-games-launcher/packages/persistent/ff748b3efc59b21a-lua_proton/umu-run"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_in_prefers_dwproton_and_dedupes_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let steam_real = dir.path().join("steam_real");
        let steam_link = dir.path().join("steam_link");
        std::fs::create_dir_all(steam_real.join("GE-Proton9-20")).unwrap();
        std::fs::write(steam_real.join("GE-Proton9-20/proton"), b"").unwrap();
        std::fs::create_dir_all(steam_real.join("dwproton-10-1")).unwrap();
        std::fs::write(steam_real.join("dwproton-10-1/proton"), b"").unwrap();
        std::fs::create_dir_all(steam_real.join("dwproton-10-2")).unwrap();
        std::fs::write(steam_real.join("dwproton-10-2/proton"), b"").unwrap();
        std::fs::create_dir_all(steam_real.join("not_a_proton")).unwrap();
        std::os::unix::fs::symlink(&steam_real, &steam_link).unwrap();

        let found = list_in(&[steam_real, steam_link]);
        let names: Vec<_> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["dwproton-10-2", "dwproton-10-1", "GE-Proton9-20"]);
    }

    #[test]
    fn resolve_validates_configured_path() {
        let dir = tempfile::tempdir().unwrap();
        let valid = dir.path().join("dwproton-test");
        std::fs::create_dir_all(&valid).unwrap();
        std::fs::write(valid.join("proton"), b"").unwrap();

        let p = resolve(Some(&valid)).unwrap();
        assert_eq!(p.name, "dwproton-test");
        assert_eq!(p.path, valid);

        assert!(resolve(Some(&dir.path().join("missing"))).is_err());
    }

    #[test]
    fn umu_run_in_follows_priority_order_and_mentions_download() {
        let dir = tempfile::tempdir().unwrap();
        let sys = dir.path().join("usr_bin_umu");
        let local = dir.path().join("local_bin_umu");
        let managed = dir.path().join("managed_umu");
        let agl = dir.path().join("agl_umu");

        // None present -> error mentions launcher download
        let err = umu_run_in(&[sys.clone(), local.clone(), managed.clone(), agl.clone()])
            .unwrap_err()
            .to_string();
        assert!(err.contains("scaricarlo"), "unexpected error: {err}");

        // Only AGL present -> picks AGL
        std::fs::write(&agl, b"").unwrap();
        assert_eq!(
            umu_run_in(&[sys.clone(), local.clone(), managed.clone(), agl.clone()]).unwrap(),
            agl
        );

        // Managed overrides AGL
        std::fs::write(&managed, b"").unwrap();
        assert_eq!(
            umu_run_in(&[sys.clone(), local.clone(), managed.clone(), agl.clone()]).unwrap(),
            managed
        );

        // Local overrides managed
        std::fs::write(&local, b"").unwrap();
        assert_eq!(
            umu_run_in(&[sys.clone(), local.clone(), managed.clone(), agl.clone()]).unwrap(),
            local
        );

        // System overrides local
        std::fs::write(&sys, b"").unwrap();
        assert_eq!(
            umu_run_in(&[sys.clone(), local.clone(), managed.clone(), agl.clone()]).unwrap(),
            sys
        );
    }
}
