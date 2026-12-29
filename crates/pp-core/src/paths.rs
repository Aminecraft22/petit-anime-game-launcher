//! Cartelle del launcher.

use std::path::{Path, PathBuf};

const APP: &str = "petit-anime-game-launcher";
/// Nome usato fino alla 0.1.0 di sviluppo.
const OLD_APP: &str = "petit-planet-launcher";

/// `~/.local/share/petit-anime-game-launcher`
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| home().join(".local/share"))
        .join(APP)
}

/// `~/.config/petit-anime-game-launcher`
pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| home().join(".config"))
        .join(APP)
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn default_game_dir() -> PathBuf {
    data_dir().join("game")
}

pub fn default_prefix_dir() -> PathBuf {
    data_dir().join("prefix")
}

pub fn runners_dir() -> PathBuf {
    data_dir().join("runners")
}

pub fn drivers_dir() -> PathBuf {
    data_dir().join("drivers")
}

pub fn cache_dir() -> PathBuf {
    data_dir().join("cache")
}

pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Sposta dati e configurazione dal vecchio nome del launcher a quello nuovo.
/// Da chiamare all'avvio, prima di creare qualsiasi file (log compresi).
pub fn migrate_legacy() -> std::io::Result<()> {
    let data = data_dir();
    let config = config_dir();
    migrate_dirs(&data.with_file_name(OLD_APP), &data, &config.with_file_name(OLD_APP), &config)
}

fn is_real_dir(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn migrate_dirs(old_data: &Path, data: &Path, old_config: &Path, config: &Path) -> std::io::Result<()> {
    if is_real_dir(old_data) && data.symlink_metadata().is_err() {
        std::fs::rename(old_data, data)?;
        // Il prefisso Wine e i collegamenti dell'utente possono contenere il
        // percorso assoluto precedente: resta valido con un link simbolico.
        std::os::unix::fs::symlink(data, old_data)?;
        replace_in_file(&data.join("drivers/anv-gen9-fix/intel_icd.json"), old_data, data)?;
    }
    if is_real_dir(old_config) && config.symlink_metadata().is_err() {
        std::fs::rename(old_config, config)?;
        replace_in_file(&config.join("config.toml"), old_data, data)?;
    }
    Ok(())
}

/// Sostituisce il percorso `old` con `new` (solo come cartella: seguito da `/`).
fn replace_in_file(file: &Path, old: &Path, new: &Path) -> std::io::Result<()> {
    let Ok(text) = std::fs::read_to_string(file) else { return Ok(()) };
    let updated = text.replace(&format!("{}/", old.display()), &format!("{}/", new.display()));
    if updated != text {
        let tmp = file.with_extension("migrate.tmp");
        std::fs::write(&tmp, updated)?;
        std::fs::rename(&tmp, file)?;
    }
    Ok(())
}

/// Installazione di anime-games-launcher, da cui si può importare il gioco.
pub fn agl_game_dir() -> PathBuf {
    home().join(".local/share/anime-games-launcher/packages/persistent/e61f0d9aa7ab7ca1-petit_planet/global_game_files")
}

/// Prefisso Wine di anime-games-launcher per Petit Planet.
pub fn agl_prefix_dir() -> PathBuf {
    home().join(".local/share/anime-games-launcher/packages/persistent/ff748b3efc59b21a-lua_proton/prefixes/petit_planet")
}

/// Il prefisso contiene già un'installazione di Wine?
pub fn prefix_initialized(prefix_dir: &std::path::Path) -> bool {
    prefix_dir.join("pfx/system.reg").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_moves_data_once_and_fixes_paths() {
        let t = tempfile::tempdir().unwrap();
        let (od, nd) = (t.path().join("share/old"), t.path().join("share/new"));
        let (oc, nc) = (t.path().join("config/old"), t.path().join("config/new"));
        let drv = od.join("drivers/anv-gen9-fix");
        std::fs::create_dir_all(&drv).unwrap();
        std::fs::create_dir_all(&oc).unwrap();
        std::fs::write(drv.join("intel_icd.json"), format!("{}/drivers/x.so", od.display())).unwrap();
        std::fs::write(oc.join("config.toml"), format!("prefix_dir = \"{}/prefix\"", od.display())).unwrap();

        migrate_dirs(&od, &nd, &oc, &nc).unwrap();
        let cfg = std::fs::read_to_string(nc.join("config.toml")).unwrap();
        assert_eq!(cfg, format!("prefix_dir = \"{}/prefix\"", nd.display()));
        let icd = std::fs::read_to_string(nd.join("drivers/anv-gen9-fix/intel_icd.json")).unwrap();
        assert_eq!(icd, format!("{}/drivers/x.so", nd.display()));
        assert_eq!(std::fs::read_link(&od).unwrap(), nd);
        assert!(!oc.exists());

        // Seconda esecuzione: non cambia nulla.
        migrate_dirs(&od, &nd, &oc, &nc).unwrap();
        assert!(is_real_dir(&nd));
    }

    #[test]
    fn migration_never_overwrites_new_data() {
        let t = tempfile::tempdir().unwrap();
        let (od, nd) = (t.path().join("old"), t.path().join("new"));
        std::fs::create_dir_all(&od).unwrap();
        std::fs::create_dir_all(&nd).unwrap();
        std::fs::write(nd.join("a"), "1").unwrap();
        migrate_dirs(&od, &nd, &t.path().join("co"), &t.path().join("cn")).unwrap();
        assert!(is_real_dir(&od));
        assert_eq!(std::fs::read_to_string(nd.join("a")).unwrap(), "1");
    }
}
