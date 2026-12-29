//! Statistiche locali: tempo di gioco e ultima sessione.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub playtime_secs: u64,
    pub sessions: u64,
    pub last_session_secs: u64,
    pub last_played_unix: u64,
}

fn file() -> std::path::PathBuf {
    paths::data_dir().join("stats.toml")
}

impl Stats {
    fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    fn add_session_to(path: &Path, secs: u64, ended_unix: u64) -> Self {
        let mut s = Self::load_from(path);
        s.playtime_secs = s.playtime_secs.saturating_add(secs);
        s.sessions = s.sessions.saturating_add(1);
        s.last_session_secs = secs;
        s.last_played_unix = ended_unix;
        if let Ok(t) = toml::to_string(&s) {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = path.with_extension("toml.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
        s
    }

    pub fn load() -> Self {
        Self::load_from(&file())
    }

    pub fn add_session(secs: u64, ended_unix: u64) -> Self {
        Self::add_session_to(&file(), secs, ended_unix)
    }
}

/// "3 h 12 min", "45 min", "meno di un minuto".
pub fn human_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    match (h, m) {
        (0, 0) => "meno di un minuto".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(human_duration(0), "meno di un minuto");
        assert_eq!(human_duration(30), "meno di un minuto");
        assert_eq!(human_duration(59), "meno di un minuto");
        assert_eq!(human_duration(60), "1 min");
        assert_eq!(human_duration(45 * 60), "45 min");
        assert_eq!(human_duration(3600), "1 h");
        assert_eq!(human_duration(3 * 3600 + 12 * 60), "3 h 12 min");
    }

    #[test]
    fn add_session_persists_and_handles_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/stats.toml");

        let s1 = Stats::add_session_to(&path, 120, 1_700_000_000);
        assert_eq!(s1.playtime_secs, 120);
        assert_eq!(s1.sessions, 1);
        assert_eq!(s1.last_session_secs, 120);
        assert_eq!(s1.last_played_unix, 1_700_000_000);

        let s2 = Stats::add_session_to(&path, 300, 1_700_001_000);
        assert_eq!(s2.playtime_secs, 420);
        assert_eq!(s2.sessions, 2);
        assert_eq!(s2.last_session_secs, 300);

        let loaded = Stats::load_from(&path);
        assert_eq!(loaded.playtime_secs, 420);
        assert_eq!(loaded.sessions, 2);

        // Corrupt stats file falls back to defaults without panicking.
        std::fs::write(&path, "corrupt = [").unwrap();
        let fallback = Stats::load_from(&path);
        assert_eq!(fallback.playtime_secs, 0);
        assert_eq!(fallback.sessions, 0);
    }
}
