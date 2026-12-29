//! Rilevamento della GPU e diagnosi dei GPU hang.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::gen9_ids::GEN9_PCI_IDS;

#[derive(Debug, Clone)]
pub struct GpuInfo {
    pub card: PathBuf,
    pub vendor: u16,
    pub device: u16,
    pub driver: String,
    /// Nome dalla tabella Gen9 di Mesa, se presente.
    pub gen9_name: Option<&'static str>,
}

impl GpuInfo {
    pub fn is_intel(&self) -> bool {
        self.vendor == 0x8086
    }

    pub fn is_intel_gen9(&self) -> bool {
        self.is_intel() && self.gen9_name.is_some()
    }

    pub fn label(&self) -> String {
        match self.gen9_name {
            Some(n) => format!("{n} [{:04x}:{:04x}]", self.vendor, self.device),
            None => format!("GPU {:04x}:{:04x} ({})", self.vendor, self.device, self.driver),
        }
    }
}

fn read_hex(p: &Path) -> Option<u16> {
    let s = std::fs::read_to_string(p).ok()?;
    let trimmed = s.trim();
    let hex = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")).unwrap_or(trimmed);
    u16::from_str_radix(hex, 16).ok()
}

pub fn gen9_name(device: u16) -> Option<&'static str> {
    GEN9_PCI_IDS.iter().find(|(id, _)| *id == device).map(|(_, n)| *n)
}

fn detect_in(drm_dir: &Path) -> Vec<GpuInfo> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(drm_dir) else {
        return out;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name
            .strip_prefix("card")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let dev = e.path().join("device");
        let (Some(vendor), Some(device)) = (read_hex(&dev.join("vendor")), read_hex(&dev.join("device"))) else {
            continue;
        };
        let driver = std::fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_string()))
            .unwrap_or_default();
        let gen9 = if vendor == 0x8086 { gen9_name(device) } else { None };
        out.push(GpuInfo { card: e.path(), vendor, device, driver, gen9_name: gen9 });
    }
    out.sort_by(|a, b| a.card.cmp(&b.card));
    out
}

/// Elenca le GPU in `/sys/class/drm/cardN`.
pub fn detect() -> Vec<GpuInfo> {
    detect_in(Path::new("/sys/class/drm"))
}

/// C'è almeno una GPU Intel Gen9 nel sistema?
pub fn has_intel_gen9() -> Option<GpuInfo> {
    detect().into_iter().find(|g| g.is_intel_gen9())
}

#[derive(Debug, Clone)]
pub struct HangReport {
    pub line: String,
}

/// Cerca nel log del kernel i GPU hang di PetitPlanet.exe dall'istante indicato
/// (formato accettato da `journalctl --since`, es. "2026-12-15 20:02:52").
pub fn find_hangs(since: &str) -> Vec<HangReport> {
    let Ok(out) = Command::new("journalctl")
        .args(["-k", "--no-pager", "-o", "short-iso", "--since", since])
        .output()
    else {
        return Vec::new();
    };
    parse_hangs(&String::from_utf8_lossy(&out.stdout))
}

fn parse_hangs(log: &str) -> Vec<HangReport> {
    log.lines()
        .filter(|l| l.contains("GPU HANG") && l.contains("PetitPlanet"))
        .map(|l| HangReport { line: l.trim().to_string() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uhd630_is_gen9() {
        assert!(gen9_name(0x9bc8).is_some());
        assert!(gen9_name(0x9a49).is_none());
    }

    #[test]
    fn parses_hang_line() {
        let log = "dic 15 19:54:19 host kernel: i915 0000:00:02.0: [drm] GPU HANG: ecode 9:1:85dffffb, in PetitPlanet.exe [63748]\nother line\n";
        assert_eq!(parse_hangs(log).len(), 1);
    }

    #[test]
    fn read_hex_handles_prefixes_and_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("v");
        std::fs::write(&p, "0x8086\n").unwrap();
        assert_eq!(read_hex(&p), Some(0x8086));
        std::fs::write(&p, "0X9BC8\n").unwrap();
        assert_eq!(read_hex(&p), Some(0x9bc8));
        std::fs::write(&p, "0x0x1234\n").unwrap();
        assert_eq!(read_hex(&p), None);
        std::fs::write(&p, "zzzz\n").unwrap();
        assert_eq!(read_hex(&p), None);
    }

    #[test]
    fn detect_in_fake_sysfs_filters_and_classifies() {
        let dir = tempfile::tempdir().unwrap();
        // card0: Intel Gen9 (UHD 630)
        let c0 = dir.path().join("card0/device");
        std::fs::create_dir_all(&c0).unwrap();
        std::fs::write(c0.join("vendor"), "0x8086\n").unwrap();
        std::fs::write(c0.join("device"), "0x9bc8\n").unwrap();
        std::os::unix::fs::symlink("/sys/bus/pci/drivers/i915", c0.join("driver")).unwrap();

        // card1: AMD GPU with a device ID that happens to collide with Intel Gen9 ID must NOT be gen9.
        let c1 = dir.path().join("card1/device");
        std::fs::create_dir_all(&c1).unwrap();
        std::fs::write(c1.join("vendor"), "0x1002\n").unwrap();
        std::fs::write(c1.join("device"), "0x9bc8\n").unwrap();

        // Entries that must be ignored.
        std::fs::create_dir_all(dir.path().join("card0-DP-1/device")).unwrap();
        std::fs::create_dir_all(dir.path().join("card_extra/device")).unwrap();
        std::fs::create_dir_all(dir.path().join("renderD128/device")).unwrap();

        let gpus = detect_in(dir.path());
        assert_eq!(gpus.len(), 2);
        assert!(gpus[0].is_intel_gen9());
        assert_eq!(gpus[0].driver, "i915");
        assert!(gpus[0].label().contains("[8086:9bc8]"));

        assert!(!gpus[1].is_intel());
        assert!(!gpus[1].is_intel_gen9());
        assert!(gpus[1].label().contains("1002:9bc8"));
    }
}
