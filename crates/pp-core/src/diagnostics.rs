//! Raccolta informazioni di diagnosi da incollare nelle segnalazioni di bug.

use std::ffi::CString;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::{gpu, intel_fix, paths, runner, sophon, umu, GAME_EXE};

const VULKANINFO_TIMEOUT: Duration = Duration::from_secs(3);

/// Byte liberi disponibili per l'utente sul filesystem che contiene `path`.
/// Se `path` non esiste ancora, risale al primo antenato esistente.
pub fn free_space(path: &Path) -> Option<u64> {
    let mut cur: Option<&Path> = Some(path);
    let existing = loop {
        match cur {
            Some(p) if p.exists() => break p,
            Some(p) => cur = p.parent(),
            None => break Path::new("/"),
        }
    };
    let cpath = CString::new(existing.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    let block_size = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    Some((stat.f_bavail as u64).saturating_mul(block_size))
}

fn redact_home(text: &str, home: &Path) -> String {
    let home_str = home.to_string_lossy();
    let trimmed = home_str.trim_end_matches('/');
    if trimmed.is_empty() {
        return text.to_string();
    }
    let with_slash = format!("{trimmed}/");
    let step1 = text.replace(&with_slash, "~/");
    // Sostituisce anche la home esatta senza slash finale quando è un percorso intero
    // o seguita da separatore (spazio, virgola, parentesi, fine stringa).
    let mut out = String::with_capacity(step1.len());
    let mut rest = step1.as_str();
    while let Some(idx) = rest.find(trimmed) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + trimmed.len()..];
        let boundary = after
            .chars()
            .next()
            .map_or(true, |c| matches!(c, ' ' | ')' | ']' | ',' | ';' | ':' | '\n' | '\r' | '\t'));
        if boundary {
            out.push('~');
        } else {
            out.push_str(trimmed);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn redact_path(path: &Path, home: &Path) -> String {
    redact_home(&path.display().to_string(), home)
}

fn parse_os_release(content: &str) -> Option<String> {
    for line in content.lines() {
        let line = line.trim();
        if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
            let unquoted = val
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .trim();
            if !unquoted.is_empty() {
                return Some(unquoted.to_string());
            }
        }
    }
    None
}

fn parse_cpuinfo(content: &str) -> Option<String> {
    for line in content.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        if k.trim() == "model name" {
            let name = v.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn parse_meminfo_total_bytes(content: &str) -> Option<u64> {
    for line in content.lines() {
        let Some(rest) = line.strip_prefix("MemTotal:") else {
            continue;
        };
        let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
        return Some(kib.saturating_mul(1024));
    }
    None
}

fn format_gib(bytes: u64) -> String {
    let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    format!("{gib:.1} GiB")
}

fn parse_vulkaninfo_summary(output: &str) -> Option<String> {
    let mut devices = Vec::new();
    let mut api: Option<String> = None;
    let mut driver_name: Option<String> = None;
    let mut driver_info: Option<String> = None;

    let flush = |devices: &mut Vec<String>,
                 api: &mut Option<String>,
                 name: &mut Option<String>,
                 info: &mut Option<String>| {
        let mut parts = Vec::new();
        if let Some(n) = name.take() {
            parts.push(n);
        }
        if let Some(i) = info.take() {
            parts.push(i);
        }
        if let Some(a) = api.take() {
            parts.push(format!("Vulkan {a}"));
        }
        if !parts.is_empty() {
            let entry = parts.join(" / ");
            if !devices.contains(&entry) {
                devices.push(entry);
            }
        }
    };

    for raw in output.lines() {
        let line = raw.trim();
        if line.starts_with("GPU") && line.ends_with(':') {
            flush(&mut devices, &mut api, &mut driver_name, &mut driver_info);
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match key {
            "apiVersion" => {
                // Esempio: "1.4.305 (0x00404131)" -> "1.4.305"
                let ver = val.split_whitespace().next().unwrap_or(val);
                api = Some(ver.to_string());
            }
            "driverName" => driver_name = Some(val.to_string()),
            "driverInfo" => driver_info = Some(val.to_string()),
            _ => {}
        }
    }
    flush(&mut devices, &mut api, &mut driver_name, &mut driver_info);

    if devices.is_empty() {
        None
    } else {
        Some(devices.join("; "))
    }
}

fn detect_vulkan_summary() -> String {
    let Ok(mut child) = Command::new("vulkaninfo")
        .arg("--summary")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return "unknown".into();
    };

    let reader = child.stdout.take().map(|mut out| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            buf
        })
    });

    let deadline = Instant::now() + VULKANINFO_TIMEOUT;
    let exited_ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };

    let bytes = reader
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    if !exited_ok {
        return "unknown".into();
    }
    parse_vulkaninfo_summary(&String::from_utf8_lossy(&bytes))
        .unwrap_or_else(|| "unknown".into())
}

fn session_info() -> String {
    let stype = std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|s| !s.trim().is_empty());
    match (stype, desktop) {
        (Some(s), Some(d)) => format!("{s} ({d})"),
        (Some(s), None) => s,
        (None, Some(d)) => format!("unknown ({d})"),
        (None, None) => "unknown".into(),
    }
}

/// Genera un rapporto diagnostico in inglese (`Chiave: valore`), privo di
/// nome utente, hostname o percorsi completi della home (sostituita con `~`).
pub fn report(cfg: &Config) -> String {
    let home: PathBuf = paths::home();

    let distro = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| parse_os_release(&s))
        .unwrap_or_else(|| "unknown".into());

    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into());

    let session = session_info();

    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| parse_cpuinfo(&s))
        .unwrap_or_else(|| "unknown".into());

    let ram = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| parse_meminfo_total_bytes(&s))
        .map(format_gib)
        .unwrap_or_else(|| "unknown".into());

    let gpus = gpu::detect();
    let gpu_text = if gpus.is_empty() {
        "none detected".into()
    } else {
        gpus.iter()
            .map(|g| {
                let drv = if g.driver.is_empty() { "unknown" } else { g.driver.as_str() };
                format!("{} (driver: {drv})", g.label())
            })
            .collect::<Vec<_>>()
            .join("; ")
    };

    let vulkan = detect_vulkan_summary();

    let proton_text = match runner::resolve(cfg.proton.as_deref()) {
        Ok(p) => format!("{} ({})", p.name, redact_path(&p.path, &home)),
        Err(e) => format!("not found ({})", redact_home(&e.to_string(), &home)),
    };

    let umu_text = match runner::umu_run() {
        Ok(p) => {
            let redacted = redact_path(&p, &home);
            if p == umu::managed_path() {
                let ver = umu::installed_version().unwrap_or_else(|| "unknown".into());
                format!("{redacted} (managed, version: {ver})")
            } else {
                format!("{redacted} (external)")
            }
        }
        Err(_) => "not found".into(),
    };

    let intel_installed = intel_fix::is_installed();
    let intel_ver = intel_fix::installed_driver_version()
        .unwrap_or_else(|| if intel_installed { "local/unknown".into() } else { "none".into() });
    let intel_text = format!(
        "mode={:?}, active={}, installed={}, version={}",
        cfg.intel_fix,
        intel_fix::active(cfg),
        intel_installed,
        intel_ver
    );

    let game_installed = cfg.game_dir.join(GAME_EXE).is_file();
    let game_ver = sophon::installed_version(&cfg.game_dir).unwrap_or_else(|| "unknown".into());
    let game_text = format!(
        "installed={game_installed}, version={game_ver}, path={}",
        redact_path(&cfg.game_dir, &home)
    );

    let prefix_init = paths::prefix_initialized(&cfg.prefix_dir);
    let prefix_text = format!(
        "initialized={prefix_init}, path={}",
        redact_path(&cfg.prefix_dir, &home)
    );

    let free_text = free_space(&cfg.game_dir)
        .map(format_gib)
        .unwrap_or_else(|| "unknown".into());

    let fsr_text = if cfg.fsr {
        format!("on (strength={})", cfg.fsr_strength.min(5))
    } else {
        "off".into()
    };
    let options_text = format!(
        "gamemode={}, mangohud={}, gamescope={}, wayland={}, fsr={}",
        cfg.gamemode, cfg.mangohud, cfg.gamescope, cfg.wayland, fsr_text
    );

    let lines = [
        format!("Launcher: {}", env!("CARGO_PKG_VERSION")),
        format!("Distro: {distro}"),
        format!("Kernel: {kernel}"),
        format!("Session: {session}"),
        format!("CPU: {cpu}"),
        format!("RAM: {ram}"),
        format!("GPU: {gpu_text}"),
        format!("Vulkan: {vulkan}"),
        format!("Proton: {proton_text}"),
        format!("umu-run: {umu_text}"),
        format!("Intel fix: {intel_text}"),
        format!("Game: {game_text}"),
        format!("Prefix: {prefix_text}"),
        format!("Free space: {free_text}"),
        format!("Options: {options_text}"),
    ];
    // Applica un passaggio finale di redazione della home su tutto l'output per sicurezza.
    redact_home(&lines.join("\n"), &home)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_handles_existing_and_nonexistent_ancestors() {
        let dir = tempfile::tempdir().unwrap();
        let existing = free_space(dir.path()).unwrap();
        assert!(existing > 0);

        let nested = dir.path().join("does/not/exist/yet");
        let nested_free = free_space(&nested).unwrap();
        assert!(nested_free > 0);
    }

    #[test]
    fn redact_home_replaces_user_home_without_corrupting_other_paths() {
        let home = Path::new("/home/alice");
        assert_eq!(
            redact_home("/home/alice/.local/share/pp", home),
            "~/.local/share/pp"
        );
        assert_eq!(redact_home("/home/alice", home), "~");
        assert_eq!(
            redact_home("path=(/home/alice/games) and /home/alice2/other", home),
            "path=(~/games) and /home/alice2/other"
        );
        // Home = "/" non deve sostituire la radice.
        assert_eq!(redact_home("/usr/bin/umu-run", Path::new("/")), "/usr/bin/umu-run");
    }

    #[test]
    fn parses_os_release_cpuinfo_meminfo_and_vulkaninfo() {
        let os = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nID=arch\n";
        assert_eq!(parse_os_release(os), Some("Arch Linux".into()));

        let cpu = "processor\t: 0\nmodel name\t: Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz\n";
        assert_eq!(
            parse_cpuinfo(cpu),
            Some("Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz".into())
        );

        let mem = "MemTotal:       16384000 kB\nMemFree:         2000000 kB\n";
        assert_eq!(parse_meminfo_total_bytes(mem), Some(16384000 * 1024));

        let vk = r#"
Devices:
========
GPU0:
        apiVersion         = 1.4.305 (0x00404131)
        driverVersion      = 26.3.2 (0x06803002)
        vendorID           = 0x8086
        deviceID           = 0x9bc8
        deviceName         = Intel(R) UHD Graphics 630 (CML GT2)
        driverName         = Intel open-source Mesa driver
        driverInfo         = Mesa 26.3.2
"#;
        assert_eq!(
            parse_vulkaninfo_summary(vk),
            Some("Intel open-source Mesa driver / Mesa 26.3.2 / Vulkan 1.4.305".into())
        );
    }

    #[test]
    fn report_formats_key_value_lines_and_hides_home_path() {
        let mut cfg = Config::default();
        let home = paths::home();
        cfg.game_dir = home.join("pp-diag-test-game");
        cfg.prefix_dir = home.join("pp-diag-test-prefix");
        cfg.fsr = true;
        cfg.fsr_strength = 3;

        let out = report(&cfg);
        for key in [
            "Launcher:",
            "Distro:",
            "Kernel:",
            "Session:",
            "CPU:",
            "RAM:",
            "GPU:",
            "Vulkan:",
            "Proton:",
            "umu-run:",
            "Intel fix:",
            "Game:",
            "Prefix:",
            "Free space:",
            "Options:",
        ] {
            assert!(
                out.lines().any(|l| l.starts_with(key)),
                "missing line starting with {key}\n{out}"
            );
        }
        assert!(out.contains("fsr=on (strength=3)"));
        let home_str = home.to_string_lossy();
        if home_str.len() > 1 {
            assert!(
                !out.contains(home_str.as_ref()),
                "home path leaked in diagnostics report:\n{out}"
            );
        }
    }
}
