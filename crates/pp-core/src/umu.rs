//! Download e gestione di `umu-run` (zipapp ufficiale di umu-launcher).

use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use reqwest::header::{ACCEPT, USER_AGENT};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

use crate::paths;
use crate::sophon::{Progress, ProgressTx};

const APP_USER_AGENT: &str = "petit-anime-game-launcher";
const UMU_LATEST_API_URL: &str =
    "https://api.github.com/repos/Open-Wine-Components/umu-launcher/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteUmu {
    pub version: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Deserialize)]
struct ReleaseDto {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<AssetDto>,
}

#[derive(Debug, Deserialize)]
struct AssetDto {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

fn send(tx: &Option<ProgressTx>, p: Progress) {
    if let Some(tx) = tx {
        let _ = tx.send(p);
    }
}

/// Cartella gestita dal launcher per `umu-run`: `<data_dir>/umu`.
pub fn managed_dir() -> PathBuf {
    paths::data_dir().join("umu")
}

/// Percorso del binario `umu-run` gestito dal launcher: `<data_dir>/umu/umu-run`.
pub fn managed_path() -> PathBuf {
    managed_dir().join("umu-run")
}

fn installed_version_in(umu_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(umu_dir.join("VERSION")).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Versione di `umu-run` installata dal launcher (dal file `VERSION`).
pub fn installed_version() -> Option<String> {
    installed_version_in(&managed_dir())
}

fn parse_latest(body: &str) -> Result<RemoteUmu> {
    let release: ReleaseDto = serde_json::from_str(body)
        .context("risposta API GitHub non valida per umu-launcher")?;
    if release.draft {
        bail!("ultima release di umu-launcher è una bozza");
    }
    let version = release.tag_name.trim().to_string();
    if version.is_empty() || version.contains(['/', '\\', '\0', '\n', '\r']) {
        bail!("versione umu-launcher non valida: {version}");
    }
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name.ends_with("-zipapp.tar") && !a.browser_download_url.is_empty())
        .context("archivio zipapp (-zipapp.tar) non trovato nell'ultima release di umu-launcher")?;
    Ok(RemoteUmu {
        version,
        url: asset.browser_download_url,
        size: asset.size,
    })
}

/// Interroga le GitHub API per l'ultima release di `Open-Wine-Components/umu-launcher`.
pub async fn latest(client: &reqwest::Client) -> Result<RemoteUmu> {
    let body = client
        .get(UMU_LATEST_API_URL)
        .header(USER_AGENT, APP_USER_AGENT)
        .header(ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .context("richiesta release umu-launcher")?
        .error_for_status()
        .context("errore HTTP durante la ricerca di umu-launcher")?
        .text()
        .await
        .context("lettura risposta API umu-launcher")?;
    parse_latest(&body)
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

fn cleanup_stale_extract_dirs(data_dir: &Path) {
    let prefix = ".extract-umu-";
    let Ok(entries) = std::fs::read_dir(data_dir) else {
        return;
    };
    for e in entries.flatten() {
        let fname = e.file_name();
        let Some(s) = fname.to_str() else { continue };
        let Some(rest) = s.strip_prefix(prefix) else { continue };
        let pid_alive = rest
            .split('-')
            .next()
            .and_then(|p| p.parse::<u32>().ok())
            .is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists());
        if !pid_alive {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn validate_tar_listing(listing: &str) -> Result<()> {
    let mut saw_entry = false;
    for raw in listing.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        saw_entry = true;
        if line.starts_with('/') || line.contains('\0') {
            bail!("archivio umu non valido: percorso assoluto o non sicuro ({line})");
        }
        for comp in Path::new(line).components() {
            match comp {
                Component::Normal(_) | Component::CurDir => {}
                _ => bail!("archivio umu non valido: percorso non sicuro ({line})"),
            }
        }
    }
    if !saw_entry {
        bail!("archivio umu vuoto");
    }
    Ok(())
}

fn validate_tree_inside(root: &Path, canon_root: &Path) -> Result<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("lettura di {}", dir.display()))?
        {
            let entry = entry?;
            let p = entry.path();
            let meta = std::fs::symlink_metadata(&p)?;
            if meta.file_type().is_symlink() {
                let canon = p.canonicalize().with_context(|| {
                    format!("archivio umu non valido: symlink non risolvibile ({})", p.display())
                })?;
                if !canon.starts_with(canon_root) {
                    bail!(
                        "archivio umu non valido: symlink punta fuori dalla cartella estratta ({})",
                        p.display()
                    );
                }
            } else if meta.is_dir() {
                let canon = p.canonicalize()?;
                if !canon.starts_with(canon_root) {
                    bail!("archivio umu non valido: cartella fuori dalla radice");
                }
                stack.push(p);
            }
        }
    }
    Ok(())
}

fn finalize_extracted(temp_dir: &Path, data_dir: &Path, version: &str) -> Result<PathBuf> {
    let canon_temp = temp_dir
        .canonicalize()
        .with_context(|| format!("canonicalizzazione di {}", temp_dir.display()))?;

    let mut top_dirs = Vec::new();
    let mut other_entries = 0usize;
    for entry in std::fs::read_dir(temp_dir)
        .with_context(|| format!("lettura di {}", temp_dir.display()))?
    {
        let entry = entry?;
        let p = entry.path();
        let meta = std::fs::symlink_metadata(&p)?;
        if meta.file_type().is_symlink() {
            bail!(
                "archivio umu non valido: symlink al livello radice ({})",
                p.display()
            );
        }
        if meta.is_dir() {
            top_dirs.push(p);
        } else {
            other_entries += 1;
        }
    }

    if top_dirs.len() != 1 || other_entries != 0 {
        bail!(
            "archivio umu non valido: attesa una singola cartella radice (trovate {} cartelle, {} altri elementi)",
            top_dirs.len(),
            other_entries
        );
    }

    let top_dir = top_dirs.pop().unwrap();
    let canon_top = top_dir
        .canonicalize()
        .with_context(|| format!("canonicalizzazione di {}", top_dir.display()))?;
    if !canon_top.starts_with(&canon_temp) || canon_top == canon_temp {
        bail!("archivio umu non valido: percorso estratto fuori dalla cartella temporanea");
    }

    validate_tree_inside(&top_dir, &canon_top)?;

    let bin = top_dir.join("umu-run");
    let bin_meta = std::fs::symlink_metadata(&bin).with_context(|| {
        format!(
            "archivio umu non valido: manca 'umu-run' in {}",
            top_dir.display()
        )
    })?;
    if bin_meta.file_type().is_symlink() || !bin_meta.is_file() {
        bail!("archivio umu non valido: 'umu-run' non è un file regolare");
    }
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("chmod 755 su {}", bin.display()))?;

    std::fs::write(top_dir.join("VERSION"), format!("{version}\n"))
        .context("scrittura file VERSION per umu-run")?;

    let dest_dir = data_dir.join("umu");
    let old_backup = temp_dir.join(".old-umu");
    let had_existing = std::fs::symlink_metadata(&dest_dir).is_ok();
    if had_existing {
        std::fs::rename(&dest_dir, &old_backup)
            .with_context(|| format!("spostamento di {}", dest_dir.display()))?;
    }
    if let Err(e) = std::fs::rename(&top_dir, &dest_dir) {
        if had_existing {
            let _ = std::fs::rename(&old_backup, &dest_dir);
        }
        return Err(e).with_context(|| format!("installazione di umu in {}", dest_dir.display()));
    }

    Ok(dest_dir.join("umu-run"))
}

async fn extract_and_install(
    archive_path: &Path,
    data_dir: &Path,
    version: &str,
    tx: &Option<ProgressTx>,
) -> Result<PathBuf> {
    tokio::fs::create_dir_all(data_dir).await?;
    cleanup_stale_extract_dirs(data_dir);

    let list_out = tokio::process::Command::new("tar")
        .arg("-tf")
        .arg(archive_path)
        .kill_on_drop(true)
        .output()
        .await
        .context("avvio di tar per ispezione archivio umu")?;
    if !list_out.status.success() {
        let stderr = String::from_utf8_lossy(&list_out.stderr);
        bail!(
            "ispezione archivio umu fallita (tar {}): {}",
            list_out.status,
            stderr.trim()
        );
    }
    validate_tar_listing(&String::from_utf8_lossy(&list_out.stdout))?;

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp_dir = data_dir.join(format!(".extract-umu-{}-{ts}", std::process::id()));
    tokio::fs::create_dir_all(&temp_dir).await?;
    let _guard = DirGuard { path: temp_dir.clone() };

    send(tx, Progress::Stage(format!("Estrazione di umu-run {version}")));

    let output = tokio::process::Command::new("tar")
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(&temp_dir)
        .kill_on_drop(true)
        .output()
        .await
        .context("avvio di tar per estrazione umu")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "estrazione archivio umu fallita (tar {}): {}",
            output.status,
            stderr.trim()
        );
    }

    let temp_owned = temp_dir.clone();
    let data_owned = data_dir.to_path_buf();
    let version_owned = version.to_string();
    tokio::task::spawn_blocking(move || finalize_extracted(&temp_owned, &data_owned, &version_owned))
        .await?
}

/// Scarica l'ultima release di `umu-run` (zipapp) e la installa in `<data_dir>/umu/`.
pub async fn install(client: &reqwest::Client, tx: Option<ProgressTx>) -> Result<PathBuf> {
    tracing::info!("ricerca dell'ultima versione di umu-run");
    send(&tx, Progress::Stage("Ricerca dell'ultima versione di umu-run".into()));
    let remote = latest(client).await.map_err(|e| {
        tracing::warn!(error = %e, "errore nella ricerca di umu-run");
        e
    })?;

    tracing::info!(version = %remote.version, size = remote.size, "avvio download umu-run");

    let downloads_dir = paths::cache_dir().join("downloads");
    tokio::fs::create_dir_all(&downloads_dir).await?;

    let filename = format!("umu-launcher-{}-zipapp.tar", remote.version);
    let archive_path = downloads_dir.join(&filename);
    let part_path = downloads_dir.join(format!("{filename}.part"));

    send(&tx, Progress::Stage(format!("Download di umu-run {}", remote.version)));
    let mut resp = client
        .get(&remote.url)
        .header(USER_AGENT, APP_USER_AGENT)
        .send()
        .await
        .with_context(|| format!("download di {}", remote.url))?
        .error_for_status()
        .with_context(|| format!("errore HTTP durante il download di umu-run {}", remote.version))?;

    let content_len = resp.content_length();
    let total = content_len.unwrap_or(remote.size);
    send(&tx, Progress::Download { done: 0, total });

    let mut part_guard = FileGuard::new(part_path.clone());
    let mut file = tokio::fs::File::create(&part_path)
        .await
        .with_context(|| format!("creazione di {}", part_path.display()))?;

    let mut done = 0u64;
    while let Some(chunk) = resp
        .chunk()
        .await
        .context("lettura flusso download di umu-run")?
    {
        file.write_all(&chunk).await?;
        done += chunk.len() as u64;
        send(&tx, Progress::Download { done, total });
    }
    file.flush().await?;
    drop(file);

    if let Some(expected) = content_len {
        if done != expected {
            bail!("download incompleto di umu-run: {done}/{expected} byte");
        }
    }

    tokio::fs::rename(&part_path, &archive_path)
        .await
        .with_context(|| format!("rinomina di {}", part_path.display()))?;
    part_guard.disarm();

    let data_dir = paths::data_dir();
    let res = extract_and_install(&archive_path, &data_dir, &remote.version, &tx).await;
    let _ = tokio::fs::remove_file(&archive_path).await;
    match res {
        Ok(dest) => {
            tracing::info!(version = %remote.version, path = %dest.display(), "umu-run installato");
            send(&tx, Progress::Stage(format!("umu-run {} installato", remote.version)));
            Ok(dest)
        }
        Err(e) => {
            tracing::warn!(version = %remote.version, error = %e, "installazione umu-run fallita");
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const SAMPLE_UMU_RELEASE_JSON: &str = r#"{
        "tag_name": "1.4.4",
        "draft": false,
        "assets": [
            {
                "name": "python3-umu-launcher_1.4.4-1_amd64_debian-13.deb",
                "size": 360664,
                "browser_download_url": "https://github.com/Open-Wine-Components/umu-launcher/releases/download/1.4.4/python3-umu-launcher_1.4.4-1_amd64_debian-13.deb"
            },
            {
                "name": "umu-launcher-1.4.4-zipapp.tar",
                "size": 430080,
                "browser_download_url": "https://github.com/Open-Wine-Components/umu-launcher/releases/download/1.4.4/umu-launcher-1.4.4-zipapp.tar"
            }
        ]
    }"#;

    #[test]
    fn parses_latest_release_json() {
        let r = parse_latest(SAMPLE_UMU_RELEASE_JSON).unwrap();
        assert_eq!(r.version, "1.4.4");
        assert_eq!(r.size, 430080);
        assert!(r.url.ends_with("umu-launcher-1.4.4-zipapp.tar"));
    }

    #[test]
    fn rejects_draft_or_missing_zipapp() {
        let draft = r#"{"tag_name": "1.5.0", "draft": true, "assets": [{"name": "umu-1.5.0-zipapp.tar", "size": 10, "browser_download_url": "https://example.invalid/a.tar"}]}"#;
        assert!(parse_latest(draft).is_err());

        let no_zipapp = r#"{"tag_name": "1.4.4", "draft": false, "assets": [{"name": "umu.deb", "size": 10, "browser_download_url": "https://example.invalid/umu.deb"}]}"#;
        assert!(parse_latest(no_zipapp).is_err());
    }

    #[test]
    fn validates_tar_listing_rejects_traversal() {
        assert!(validate_tar_listing("umu/\numu/umu-run\numu/umu_run.py\n").is_ok());
        assert!(validate_tar_listing("").is_err());
        assert!(validate_tar_listing("/etc/passwd\n").is_err());
        assert!(validate_tar_listing("../evil\n").is_err());
        assert!(validate_tar_listing("umu/../../evil\n").is_err());
    }

    #[tokio::test]
    async fn extract_and_install_zipapp_sets_mode_version_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let umu_src = src.join("umu");
        std::fs::create_dir_all(&umu_src).unwrap();
        let bin = umu_src.join("umu-run");
        std::fs::write(&bin, b"#!/bin/sh\necho umu-ok\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o744)).unwrap();
        std::os::unix::fs::symlink("umu-run", umu_src.join("umu_run.py")).unwrap();

        let archive = dir.path().join("umu-1.4.4-zipapp.tar");
        let st = Command::new("tar")
            .args(["-cf"])
            .arg(&archive)
            .arg("-C")
            .arg(&src)
            .arg("umu")
            .status()
            .unwrap();
        assert!(st.success());

        let data_dir = dir.path().join("data");
        let installed = extract_and_install(&archive, &data_dir, "1.4.4", &None)
            .await
            .unwrap();
        assert_eq!(installed, data_dir.join("umu/umu-run"));
        let mode = std::fs::metadata(&installed).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
        assert_eq!(installed_version_in(&data_dir.join("umu")), Some("1.4.4".into()));

        // Reinstall with newer version atomically replaces old directory without leftovers.
        let installed2 = extract_and_install(&archive, &data_dir, "1.4.5", &None)
            .await
            .unwrap();
        assert_eq!(installed2, installed);
        assert_eq!(installed_version_in(&data_dir.join("umu")), Some("1.4.5".into()));
        let leftovers: Vec<_> = std::fs::read_dir(&data_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".extract-umu-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[tokio::test]
    async fn extract_and_install_rejects_escaping_symlink_and_missing_binary() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");

        // Missing umu-run
        let src1 = dir.path().join("src1");
        std::fs::create_dir_all(src1.join("umu")).unwrap();
        std::fs::write(src1.join("umu/other"), b"x").unwrap();
        let arch1 = dir.path().join("missing.tar");
        assert!(Command::new("tar")
            .args(["-cf"])
            .arg(&arch1)
            .arg("-C")
            .arg(&src1)
            .arg("umu")
            .status()
            .unwrap()
            .success());
        assert!(extract_and_install(&arch1, &data_dir, "1.0", &None).await.is_err());

        // Symlink escaping extracted directory
        let src2 = dir.path().join("src2");
        std::fs::create_dir_all(src2.join("umu")).unwrap();
        std::fs::write(src2.join("umu/umu-run"), b"ok").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", src2.join("umu/escape")).unwrap();
        let arch2 = dir.path().join("escape.tar");
        assert!(Command::new("tar")
            .args(["-cf"])
            .arg(&arch2)
            .arg("-C")
            .arg(&src2)
            .arg("umu")
            .status()
            .unwrap()
            .success());
        assert!(extract_and_install(&arch2, &data_dir, "1.0", &None).await.is_err());
    }
}
