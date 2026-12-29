//! Inizializzazione dei log del launcher su file e su stderr tramite `tracing`.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use crate::paths;

/// Percorso del file di log principale per l'applicazione indicata (`<logs_dir>/<app>.log`).
pub fn log_file(app: &str) -> PathBuf {
    paths::logs_dir().join(format!("{app}.log"))
}

fn open_rotated_log_in(logs_dir: &Path, app: &str) -> io::Result<File> {
    std::fs::create_dir_all(logs_dir)?;
    let current = logs_dir.join(format!("{app}.log"));
    let old = logs_dir.join(format!("{app}.old.log"));
    if current.exists() {
        let _ = std::fs::rename(&current, &old);
    }
    File::create(&current)
}

#[derive(Clone)]
struct SharedFileWriter {
    file: Arc<Mutex<File>>,
}

struct LockedFileGuard {
    file: Arc<Mutex<File>>,
}

impl Write for LockedFileGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self.file.lock().unwrap_or_else(|e| e.into_inner());
        guard.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self.file.lock().unwrap_or_else(|e| e.into_inner());
        guard.flush()
    }
}

impl<'a> MakeWriter<'a> for SharedFileWriter {
    type Writer = LockedFileGuard;

    fn make_writer(&'a self) -> Self::Writer {
        LockedFileGuard {
            file: Arc::clone(&self.file),
        }
    }
}

/// Inizializza `tracing-subscriber` scrivendo sia su `<logs_dir>/<app>.log`
/// (ruotando l'eventuale file precedente in `<app>.old.log`) sia su `stderr`.
/// Livello predefinito `info`, sovrascrivibile con `RUST_LOG`.
/// Non fallisce mai se la cartella dei log non è scrivibile o se chiamata più volte.
pub fn init(app: &str) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let stderr_layer = tracing_subscriber::fmt::layer().with_writer(io::stderr);

    match open_rotated_log_in(&paths::logs_dir(), app) {
        Ok(file) => {
            let writer = SharedFileWriter {
                file: Arc::new(Mutex::new(file)),
            };
            let file_layer = tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(writer);
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(stderr_layer)
                .with(file_layer)
                .try_init();
        }
        Err(_) => {
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(stderr_layer)
                .try_init();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_file_points_to_logs_dir() {
        let p = log_file("ppl");
        assert_eq!(p, paths::logs_dir().join("ppl.log"));
    }

    #[test]
    fn open_rotated_log_rotates_previous_and_fails_gracefully_when_unwritable() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");

        {
            let mut f1 = open_rotated_log_in(&logs, "ppl").unwrap();
            writeln!(f1, "primo avvio").unwrap();
        }
        assert!(logs.join("ppl.log").is_file());
        assert!(!logs.join("ppl.old.log").exists());

        {
            let mut f2 = open_rotated_log_in(&logs, "ppl").unwrap();
            writeln!(f2, "secondo avvio").unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(logs.join("ppl.old.log")).unwrap(),
            "primo avvio\n"
        );
        assert_eq!(
            std::fs::read_to_string(logs.join("ppl.log")).unwrap(),
            "secondo avvio\n"
        );

        // Cartella non creabile (file regolare al posto della directory): restituisce Err senza panic.
        let blocker = dir.path().join("not-a-dir");
        std::fs::write(&blocker, b"x").unwrap();
        assert!(open_rotated_log_in(&blocker.join("sub"), "ppl").is_err());
    }
}
