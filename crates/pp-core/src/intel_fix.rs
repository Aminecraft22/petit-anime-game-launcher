//! "Fix OLD Intel Integrated Graphics": driver ANV di Mesa patchato per le GPU
//! Intel Gen9, che altrimenti vanno in GPU hang (unità HiZ/stencil bloccate)
//! a fine caricamento di Petit Planet.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::StatusCode;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::config::{Config, IntelFixMode};
use crate::sophon::{Progress, ProgressTx};
use crate::{gpu, paths};

/// Repository GitHub da cui scaricare il driver ANV precompilato.
pub const DRIVER_REPO: &str = "Aminecraft22/petit-anime-game-launcher";

const APP_USER_AGENT: &str = "petit-anime-game-launcher";
const DRIVER_NAME: &str = "anv-gen9-fix";
const LIB: &str = "libvulkan_intel.so";
const VERSION_FILE: &str = "VERSION";
const ASSET_ARCHIVE: &str = "anv-gen9-fix-x86_64.tar.zst";
const ASSET_SHA256: &str = "anv-gen9-fix-x86_64.tar.zst.sha256";

pub fn driver_dir() -> PathBuf {
    paths::drivers_dir().join(DRIVER_NAME)
}

pub fn icd_path() -> PathBuf {
    driver_dir().join("intel_icd.json")
}

pub fn dxvk_conf_path() -> PathBuf {
    driver_dir().join("dxvk.conf")
}

/// Build locale di mesa-pp, sorgente predefinita del driver.
pub fn default_build_lib() -> PathBuf {
    paths::home().join("Progetti/mesa-pp/build/src/intel/vulkan").join(LIB)
}

fn is_installed_in(dir: &Path) -> bool {
    dir.join(LIB).is_file() && dir.join("intel_icd.json").is_file()
}

pub fn is_installed() -> bool {
    is_installed_in(&driver_dir())
}

fn install_into(dir: &Path, lib: &Path) -> Result<()> {
    if !lib.is_file() {
        bail!("driver non trovato: {}", lib.display());
    }
    std::fs::create_dir_all(dir)?;
    let dest = dir.join(LIB);
    let tmp = dir.join(format!("{LIB}.tmp"));
    if let Err(e) = std::fs::copy(lib, &tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("copia di {}", lib.display()));
    }
    std::fs::rename(&tmp, &dest)?;
    let icd = serde_json::json!({
        "file_format_version": "1.0.1",
        "ICD": {
            "library_path": dest,
            "library_arch": "64",
            "api_version": "1.4.0"
        }
    });
    let icd_dest = dir.join("intel_icd.json");
    let icd_tmp = dir.join("intel_icd.json.tmp");
    std::fs::write(&icd_tmp, serde_json::to_string_pretty(&icd)?)?;
    std::fs::rename(&icd_tmp, &icd_dest)?;
    Ok(())
}

/// Copia il driver compilato nella cartella del launcher e ne scrive l'ICD.
pub fn install_from(lib: &Path) -> Result<()> {
    let dir = driver_dir();
    install_into(&dir, lib)?;
    let _ = std::fs::remove_file(dir.join(VERSION_FILE));
    Ok(())
}

fn uninstall_in(dir: &Path) -> Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

pub fn uninstall() -> Result<()> {
    uninstall_in(&driver_dir())
}

/// Va applicata la correzione con questa configurazione?
pub fn active(cfg: &Config) -> bool {
    match cfg.intel_fix {
        IntelFixMode::On => true,
        IntelFixMode::Off => false,
        IntelFixMode::Auto => gpu::has_intel_gen9().is_some(),
    }
}

fn env_in(dir: &Path, cfg: &Config) -> Result<Vec<(String, String)>> {
    if !is_installed_in(dir) {
        bail!(
            "la correzione per GPU Intel è attiva ma il driver non è installato \
             (usa \"ppl intel-fix install\" o il pulsante nelle impostazioni)"
        );
    }
    let o = &cfg.intel_fix_options;
    let flag = |b: bool| if b { "1" } else { "0" }.to_string();
    let mut v = vec![
        ("VK_DRIVER_FILES".into(), dir.join("intel_icd.json").display().to_string()),
        ("PP_NO_STENCIL_PMA".into(), flag(o.no_stencil_pma)),
        ("PP_STENCIL_STALL".into(), flag(o.stencil_stall)),
        ("PP_DRAW_STALL".into(), flag(o.draw_stall)),
    ];
    if o.dxvk_disable_gpl {
        let dxvk = dir.join("dxvk.conf");
        let tmp = dir.join("dxvk.conf.tmp");
        std::fs::write(&tmp, "dxvk.enableGraphicsPipelineLibrary = False\n")?;
        std::fs::rename(&tmp, &dxvk)?;
        v.push(("DXVK_CONFIG_FILE".into(), dxvk.display().to_string()));
    }
    Ok(v)
}

/// Versione del driver installato (dal file `VERSION`, se presente).
pub fn installed_driver_version() -> Option<String> {
    installed_driver_version_in(&driver_dir())
}

fn installed_driver_version_in(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(VERSION_FILE)).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn send(tx: &Option<ProgressTx>, p: Progress) {
    if let Some(tx) = tx {
        let _ = tx.send(p);
    }
}

#[derive(Debug, Deserialize)]
struct ReleaseDto {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<AssetDto>,
}

#[derive(Debug, Clone, Deserialize)]
struct AssetDto {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RemoteDriver {
    tag: String,
    archive_url: String,
    archive_size: u64,
    sha256_url: String,
}

fn parse_driver_release(body: &str) -> Result<RemoteDriver> {
    let releases: Vec<ReleaseDto> = serde_json::from_str(body)
        .context("risposta API GitHub non valida per il driver Intel")?;
    for r in releases {
        if r.draft {
            continue;
        }
        let archive = r
            .assets
            .iter()
            .find(|a| a.name == ASSET_ARCHIVE && !a.browser_download_url.is_empty());
        let sha = r
            .assets
            .iter()
            .find(|a| a.name == ASSET_SHA256 && !a.browser_download_url.is_empty());
        if let (Some(archive), Some(sha)) = (archive, sha) {
            return Ok(RemoteDriver {
                tag: r.tag_name,
                archive_url: archive.browser_download_url.clone(),
                archive_size: archive.size,
                sha256_url: sha.browser_download_url.clone(),
            });
        }
    }
    bail!("driver precompilato non ancora disponibile su {DRIVER_REPO}")
}

fn parse_sha256(text: &str) -> Result<String> {
    let token = text
        .split_whitespace()
        .next()
        .context("file SHA-256 vuoto")?;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("checksum SHA-256 non valido: {token}");
    }
    Ok(token.to_ascii_lowercase())
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)
        .with_context(|| format!("apertura di {} per verifica SHA-256", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

struct FileGuard {
    path: PathBuf,
    active: bool,
}

impl FileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for FileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct DirGuard {
    path: PathBuf,
}

impl Drop for DirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn validate_archive_listing(listing: &str) -> Result<()> {
    let mut saw_entry = false;
    for raw in listing.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        saw_entry = true;
        if line.starts_with('/') || line.contains(['\\', '\0']) {
            bail!("archivio driver non valido: percorso non sicuro ({line})");
        }
        let mut normal_count = 0usize;
        for comp in Path::new(line).components() {
            match comp {
                Component::Normal(_) => normal_count += 1,
                Component::CurDir => {}
                _ => bail!("archivio driver non valido: percorso non sicuro ({line})"),
            }
        }
        if normal_count == 0 && line != "." && line != "./" {
            bail!("archivio driver non valido: percorso non valido ({line})");
        }
        if normal_count > 2 {
            bail!("archivio driver non valido: struttura cartelle imprevista ({line})");
        }
    }
    if !saw_entry {
        bail!("archivio driver vuoto");
    }
    Ok(())
}

fn find_extracted_files(temp_dir: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    let canon_temp = temp_dir
        .canonicalize()
        .with_context(|| format!("canonicalizzazione di {}", temp_dir.display()))?;

    let mut stack = vec![temp_dir.to_path_buf()];
    let mut libs = Vec::new();
    let mut versions = Vec::new();

    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("lettura di {}", dir.display()))?
        {
            let entry = entry?;
            let p = entry.path();
            let meta = std::fs::symlink_metadata(&p)?;
            if meta.file_type().is_symlink() {
                bail!("archivio driver non valido: symlink non consentito ({})", p.display());
            }
            let canon = p.canonicalize()?;
            if !canon.starts_with(&canon_temp) {
                bail!("archivio driver non valido: percorso fuori dalla cartella temporanea");
            }
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                let name = entry.file_name();
                if name == LIB {
                    libs.push(p);
                } else if name == VERSION_FILE {
                    versions.push(p);
                } else if name != "LICENSE" {
                    bail!(
                        "archivio driver non valido: file imprevisto ({})",
                        name.to_string_lossy()
                    );
                }
            } else {
                bail!("archivio driver non valido: elemento speciale non consentito");
            }
        }
    }

    if libs.len() != 1 {
        bail!(
            "archivio driver non valido: atteso un solo file '{LIB}', trovati {}",
            libs.len()
        );
    }
    let lib = libs.pop().unwrap();
    let version = versions
        .into_iter()
        .find(|v| v.parent() == lib.parent());
    Ok((lib, version))
}

async fn extract_and_install_archive(
    archive_path: &Path,
    expected_sha256: &str,
    dest_dir: &Path,
    tx: &Option<ProgressTx>,
) -> Result<()> {
    let expected = parse_sha256(expected_sha256)?;
    let archive_for_hash = archive_path.to_path_buf();
    let got = tokio::task::spawn_blocking(move || sha256_file(&archive_for_hash)).await??;
    if got != expected {
        bail!("verifica SHA-256 fallita per il driver Intel: atteso {expected}, ottenuto {got}");
    }

    let list_out = tokio::process::Command::new("tar")
        .args(["--zstd", "-tf"])
        .arg(archive_path)
        .kill_on_drop(true)
        .output()
        .await
        .context("avvio di tar per ispezione archivio driver Intel")?;
    if !list_out.status.success() {
        let stderr = String::from_utf8_lossy(&list_out.stderr);
        bail!(
            "ispezione archivio driver fallita (tar {}): {}",
            list_out.status,
            stderr.trim()
        );
    }
    validate_archive_listing(&String::from_utf8_lossy(&list_out.stdout))?;

    let parent = dest_dir.parent().unwrap_or_else(|| Path::new("."));
    tokio::fs::create_dir_all(parent).await?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp_dir = parent.join(format!(".extract-driver-{}-{ts}", std::process::id()));
    tokio::fs::create_dir_all(&temp_dir).await?;
    let _guard = DirGuard { path: temp_dir.clone() };

    send(tx, Progress::Stage("Estrazione del driver Intel".into()));
    let extract_out = tokio::process::Command::new("tar")
        .args(["--zstd", "-xf"])
        .arg(archive_path)
        .arg("-C")
        .arg(&temp_dir)
        .kill_on_drop(true)
        .output()
        .await
        .context("avvio di tar per estrazione driver Intel")?;
    if !extract_out.status.success() {
        let stderr = String::from_utf8_lossy(&extract_out.stderr);
        bail!(
            "estrazione archivio driver fallita (tar {}): {}",
            extract_out.status,
            stderr.trim()
        );
    }

    let temp_owned = temp_dir.clone();
    let dest_owned = dest_dir.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let (lib, version_file) = find_extracted_files(&temp_owned)?;
        install_into(&dest_owned, &lib)?;
        let version_dest = dest_owned.join(VERSION_FILE);
        if let Some(vpath) = version_file {
            let text = std::fs::read_to_string(&vpath)
                .with_context(|| format!("lettura di {}", vpath.display()))?;
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let tmp = dest_owned.join(format!("{VERSION_FILE}.tmp"));
                std::fs::write(&tmp, format!("{trimmed}\n"))?;
                std::fs::rename(&tmp, &version_dest)?;
            } else {
                let _ = std::fs::remove_file(&version_dest);
            }
        } else {
            let _ = std::fs::remove_file(&version_dest);
        }
        Ok(())
    })
    .await??;

    Ok(())
}

/// Scarica dall'ultima release GitHub di `DRIVER_REPO`, verifica SHA-256 e installa il driver Intel.
pub async fn download_and_install(
    client: &reqwest::Client,
    tx: Option<ProgressTx>,
) -> Result<()> {
    tracing::info!(repo = DRIVER_REPO, "ricerca driver Intel precompilato");
    send(&tx, Progress::Stage("Ricerca del driver Intel precompilato".into()));

    let api_url = format!("https://api.github.com/repos/{DRIVER_REPO}/releases");
    let resp = client
        .get(&api_url)
        .header(USER_AGENT, APP_USER_AGENT)
        .header(ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .with_context(|| format!("richiesta release driver Intel su {DRIVER_REPO}"))?;

    if matches!(
        resp.status(),
        StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        tracing::warn!(status = %resp.status(), repo = DRIVER_REPO, "driver precompilato non disponibile");
        bail!("driver precompilato non ancora disponibile (repository {DRIVER_REPO}: HTTP {})", resp.status().as_u16());
    }

    let body = resp
        .error_for_status()
        .context("errore HTTP durante la ricerca del driver Intel")?
        .text()
        .await
        .context("lettura risposta API driver Intel")?;

    let remote = parse_driver_release(&body)?;
    tracing::info!(tag = %remote.tag, size = remote.archive_size, "trovato driver Intel precompilato");

    send(&tx, Progress::Stage("Download checksum SHA-256 del driver".into()));
    let sha_text = client
        .get(&remote.sha256_url)
        .header(USER_AGENT, APP_USER_AGENT)
        .send()
        .await
        .with_context(|| format!("download checksum {}", remote.sha256_url))?
        .error_for_status()
        .context("errore HTTP durante il download del checksum SHA-256")?
        .text()
        .await
        .context("lettura file checksum SHA-256")?;
    let expected_sha = parse_sha256(&sha_text)?;

    let downloads_dir = paths::cache_dir().join("downloads");
    tokio::fs::create_dir_all(&downloads_dir).await?;
    let archive_path = downloads_dir.join(ASSET_ARCHIVE);
    let part_path = downloads_dir.join(format!("{ASSET_ARCHIVE}.part"));

    send(&tx, Progress::Stage("Download del driver Intel precompilato".into()));
    let mut dl_resp = client
        .get(&remote.archive_url)
        .header(USER_AGENT, APP_USER_AGENT)
        .send()
        .await
        .with_context(|| format!("download di {}", remote.archive_url))?
        .error_for_status()
        .context("errore HTTP durante il download del driver Intel")?;

    let content_len = dl_resp.content_length();
    let total = content_len.unwrap_or(remote.archive_size);
    send(&tx, Progress::Download { done: 0, total });

    let mut part_guard = FileGuard::new(part_path.clone());
    let mut file = tokio::fs::File::create(&part_path)
        .await
        .with_context(|| format!("creazione di {}", part_path.display()))?;

    let mut done = 0u64;
    while let Some(chunk) = dl_resp
        .chunk()
        .await
        .context("lettura flusso download driver Intel")?
    {
        file.write_all(&chunk).await?;
        done += chunk.len() as u64;
        send(&tx, Progress::Download { done, total });
    }
    file.flush().await?;
    drop(file);

    if let Some(expected) = content_len {
        if done != expected {
            bail!("download incompleto del driver Intel: {done}/{expected} byte");
        }
    }

    tokio::fs::rename(&part_path, &archive_path)
        .await
        .with_context(|| format!("rinomina di {}", part_path.display()))?;
    part_guard.disarm();

    let res = extract_and_install_archive(&archive_path, &expected_sha, &driver_dir(), &tx).await;
    let _ = tokio::fs::remove_file(&archive_path).await;
    match res {
        Ok(()) => {
            tracing::info!(
                tag = %remote.tag,
                version = ?installed_driver_version(),
                "driver Intel precompilato installato"
            );
            send(&tx, Progress::Stage("Driver Intel installato".into()));
            Ok(())
        }
        Err(e) => {
            tracing::warn!(error = %e, "installazione driver Intel precompilato fallita");
            Err(e)
        }
    }
}

/// Variabili d'ambiente per il gioco quando la correzione è attiva.
pub fn env(cfg: &Config) -> Result<Vec<(String, String)>> {
    env_in(&driver_dir(), cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn install_env_and_uninstall_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src_lib.so");
        std::fs::write(&src, b"fake-elf").unwrap();
        let dir = tmp.path().join("anv-gen9-fix");

        assert!(!is_installed_in(&dir));
        assert!(install_into(&dir, &tmp.path().join("missing.so")).is_err());

        let mut cfg = Config::default();
        assert!(env_in(&dir, &cfg).is_err());

        install_into(&dir, &src).unwrap();
        assert!(is_installed_in(&dir));

        let icd_raw = std::fs::read_to_string(dir.join("intel_icd.json")).unwrap();
        let icd: serde_json::Value = serde_json::from_str(&icd_raw).unwrap();
        assert_eq!(icd["ICD"]["library_path"], dir.join(LIB).display().to_string());

        // Default options: no_stencil_pma=1, others=0, no DXVK_CONFIG_FILE.
        let env_default = env_in(&dir, &cfg).unwrap();
        assert!(env_default.iter().any(|(k, v)| k == "PP_NO_STENCIL_PMA" && v == "1"));
        assert!(env_default.iter().any(|(k, v)| k == "PP_STENCIL_STALL" && v == "0"));
        assert!(env_default.iter().any(|(k, v)| k == "PP_DRAW_STALL" && v == "0"));
        assert!(!env_default.iter().any(|(k, _)| k == "DXVK_CONFIG_FILE"));

        // With dxvk_disable_gpl enabled, writes dxvk.conf and sets DXVK_CONFIG_FILE.
        cfg.intel_fix_options.dxvk_disable_gpl = true;
        cfg.intel_fix_options.no_stencil_pma = false;
        cfg.intel_fix_options.stencil_stall = true;
        let env_gpl = env_in(&dir, &cfg).unwrap();
        assert!(env_gpl.iter().any(|(k, v)| k == "PP_NO_STENCIL_PMA" && v == "0"));
        assert!(env_gpl.iter().any(|(k, v)| k == "PP_STENCIL_STALL" && v == "1"));
        assert!(env_gpl.iter().any(|(k, v)| k == "DXVK_CONFIG_FILE" && v == &dir.join("dxvk.conf").display().to_string()));
        assert!(dir.join("dxvk.conf").is_file());

        // Self-reinstall works without error.
        install_into(&dir, &dir.join(LIB)).unwrap();
        assert_eq!(std::fs::read(dir.join(LIB)).unwrap(), b"fake-elf");

        uninstall_in(&dir).unwrap();
        assert!(!is_installed_in(&dir));
        // Second uninstall is a no-op.
        uninstall_in(&dir).unwrap();
    }

    #[test]
    fn active_respects_on_and_off() {
        let mut cfg = Config::default();
        cfg.intel_fix = IntelFixMode::On;
        assert!(active(&cfg));
        cfg.intel_fix = IntelFixMode::Off;
        assert!(!active(&cfg));
    }

    const SAMPLE_DRIVER_RELEASES_JSON: &str = r#"[
        {
            "tag_name": "v0.2.0",
            "draft": false,
            "assets": [
                {
                    "name": "petit-anime-game-launcher-x86_64.tar.gz",
                    "size": 1000,
                    "browser_download_url": "https://example.invalid/launcher.tar.gz"
                }
            ]
        },
        {
            "tag_name": "driver-draft",
            "draft": true,
            "assets": [
                {
                    "name": "anv-gen9-fix-x86_64.tar.zst",
                    "size": 100,
                    "browser_download_url": "https://example.invalid/draft.tar.zst"
                },
                {
                    "name": "anv-gen9-fix-x86_64.tar.zst.sha256",
                    "size": 90,
                    "browser_download_url": "https://example.invalid/draft.sha256"
                }
            ]
        },
        {
            "tag_name": "driver-2026.12",
            "draft": false,
            "assets": [
                {
                    "name": "anv-gen9-fix-x86_64.tar.zst",
                    "size": 12345678,
                    "browser_download_url": "https://github.com/Aminecraft22/petit-anime-game-launcher/releases/download/driver-2026.12/anv-gen9-fix-x86_64.tar.zst"
                },
                {
                    "name": "anv-gen9-fix-x86_64.tar.zst.sha256",
                    "size": 96,
                    "browser_download_url": "https://github.com/Aminecraft22/petit-anime-game-launcher/releases/download/driver-2026.12/anv-gen9-fix-x86_64.tar.zst.sha256"
                }
            ]
        }
    ]"#;

    #[test]
    fn parses_driver_release_and_skips_releases_without_assets() {
        let drv = parse_driver_release(SAMPLE_DRIVER_RELEASES_JSON).unwrap();
        assert_eq!(drv.tag, "driver-2026.12");
        assert_eq!(drv.archive_size, 12345678);
        assert!(drv.archive_url.ends_with(ASSET_ARCHIVE));
        assert!(drv.sha256_url.ends_with(ASSET_SHA256));

        let err = parse_driver_release("[]").unwrap_err().to_string();
        assert!(err.contains("non ancora disponibile"), "unexpected error: {err}");
    }

    #[test]
    fn parses_sha256_formats_and_rejects_invalid() {
        let hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(parse_sha256(&format!("{hex}  anv-gen9-fix-x86_64.tar.zst\n")).unwrap(), hex);
        assert_eq!(parse_sha256(&hex.to_uppercase()).unwrap(), hex);
        assert!(parse_sha256("").is_err());
        assert!(parse_sha256("abcd").is_err());
        assert!(parse_sha256(&"g".repeat(64)).is_err());
    }

    #[test]
    fn validates_driver_archive_listing() {
        assert!(validate_archive_listing("libvulkan_intel.so\nVERSION\n").is_ok());
        assert!(validate_archive_listing("./libvulkan_intel.so\n./VERSION\n").is_ok());
        assert!(validate_archive_listing("").is_err());
        assert!(validate_archive_listing("/etc/passwd\n").is_err());
        assert!(validate_archive_listing("../libvulkan_intel.so\n").is_err());
        assert!(validate_archive_listing("a/b/libvulkan_intel.so\n").is_err());
    }

    #[tokio::test]
    async fn extract_and_install_archive_verifies_sha256_writes_version_and_rejects_bad() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join(LIB), b"fake-intel-driver-elf").unwrap();
        std::fs::write(src.join(VERSION_FILE), "mesa-26.3.2 (2026-12-16)\n").unwrap();

        let archive = dir.path().join(ASSET_ARCHIVE);
        let st = Command::new("tar")
            .args(["--zstd", "-cf"])
            .arg(&archive)
            .arg("-C")
            .arg(&src)
            .args([LIB, VERSION_FILE])
            .status()
            .unwrap();
        assert!(st.success());

        let good_sha = sha256_file(&archive).unwrap();
        let dest = dir.path().join("drivers").join(DRIVER_NAME);

        // Wrong SHA-256 must be rejected.
        let bad_sha = "0".repeat(64);
        assert!(extract_and_install_archive(&archive, &bad_sha, &dest, &None).await.is_err());
        assert!(!is_installed_in(&dest));

        // Good SHA-256 installs lib, ICD, and VERSION.
        extract_and_install_archive(&archive, &format!("{good_sha}  {ASSET_ARCHIVE}\n"), &dest, &None)
            .await
            .unwrap();
        assert!(is_installed_in(&dest));
        assert_eq!(std::fs::read(dest.join(LIB)).unwrap(), b"fake-intel-driver-elf");
        assert_eq!(
            installed_driver_version_in(&dest),
            Some("mesa-26.3.2 (2026-12-16)".into())
        );

        // Archive with symlink must be rejected.
        let src_bad = dir.path().join("src_bad");
        std::fs::create_dir_all(&src_bad).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", src_bad.join(LIB)).unwrap();
        let bad_archive = dir.path().join("bad.tar.zst");
        assert!(Command::new("tar")
            .args(["--zstd", "-cf"])
            .arg(&bad_archive)
            .arg("-C")
            .arg(&src_bad)
            .arg(LIB)
            .status()
            .unwrap()
            .success());
        let bad_arch_sha = sha256_file(&bad_archive).unwrap();
        assert!(extract_and_install_archive(&bad_archive, &bad_arch_sha, &dest, &None)
            .await
            .is_err());
    }
}
