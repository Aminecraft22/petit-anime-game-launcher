//! Gestione dei componenti (runner Proton: dwproton e GE-Proton).

use std::fmt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use reqwest::header::{ACCEPT, USER_AGENT};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

use crate::sophon::{Progress, ProgressTx};
use crate::{paths, runner};

const APP_USER_AGENT: &str = "petit-anime-game-launcher";
const DWPROTON_API_URL: &str = "https://git.dawn.wine/api/v1/repos/dawn-winery/dwproton/releases";
const GE_PROTON_API_URL: &str = "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerFamily {
    DwProton,
    GeProton,
}

impl RunnerFamily {
    pub const ALL: [RunnerFamily; 2] = [Self::DwProton, Self::GeProton];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::DwProton => "dwproton",
            Self::GeProton => "GE-Proton",
        }
    }
}

impl fmt::Display for RunnerFamily {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRunner {
    pub name: String,
    pub family: RunnerFamily,
    pub url: String,
    pub size: u64,
    pub published: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledRunner {
    pub name: String,
    pub path: PathBuf,
    pub managed: bool,
}

#[derive(Debug, Deserialize)]
struct ReleaseDto {
    tag_name: String,
    #[serde(default)]
    published_at: String,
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

fn send(tx: &Option<ProgressTx>, p: Progress) {
    if let Some(tx) = tx {
        let _ = tx.send(p);
    }
}

fn validate_runner_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', '\0', '\n', '\r'])
    {
        bail!("nome runner non valido: {name}");
    }
    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => bail!("nome runner non valido: {name}"),
    }
}

fn is_arm_asset(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("aarch64") || lower.contains("arm64")
}

fn pick_asset(family: RunnerFamily, assets: Vec<AssetDto>) -> Option<AssetDto> {
    match family {
        RunnerFamily::DwProton => {
            assets.into_iter().find(|a| a.name.ends_with("-x86_64.tar.xz"))
        }
        RunnerFamily::GeProton => {
            if let Some(a) = assets
                .iter()
                .find(|a| a.name.ends_with("-x86_64.tar.gz") && !is_arm_asset(&a.name))
                .cloned()
            {
                return Some(a);
            }
            assets
                .into_iter()
                .find(|a| a.name.ends_with(".tar.gz") && !is_arm_asset(&a.name))
        }
    }
}

fn parse_releases(body: &str, family: RunnerFamily) -> Result<Vec<RemoteRunner>> {
    let releases: Vec<ReleaseDto> = serde_json::from_str(body)
        .with_context(|| format!("risposta API non valida per {family}"))?;
    let mut out = Vec::new();
    for r in releases {
        if r.draft || validate_runner_name(&r.tag_name).is_err() {
            continue;
        }
        let Some(asset) = pick_asset(family, r.assets) else {
            continue;
        };
        if asset.browser_download_url.is_empty() {
            continue;
        }
        out.push(RemoteRunner {
            name: r.tag_name,
            family,
            url: asset.browser_download_url,
            size: asset.size,
            published: r.published_at,
        });
    }
    Ok(out)
}

/// Elenca le release remote disponibili per una famiglia di runner.
pub async fn list_remote(
    client: &reqwest::Client,
    family: RunnerFamily,
    limit: usize,
) -> Result<Vec<RemoteRunner>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let limit_str = limit.to_string();
    let req = match family {
        RunnerFamily::DwProton => client
            .get(DWPROTON_API_URL)
            .query(&[("limit", limit_str.as_str())])
            .header(USER_AGENT, APP_USER_AGENT),
        RunnerFamily::GeProton => client
            .get(GE_PROTON_API_URL)
            .query(&[("per_page", limit_str.as_str())])
            .header(USER_AGENT, APP_USER_AGENT)
            .header(ACCEPT, "application/vnd.github+json"),
    };
    let body = req
        .send()
        .await
        .with_context(|| format!("richiesta release {family}"))?
        .error_for_status()
        .with_context(|| format!("errore HTTP per release {family}"))?
        .text()
        .await
        .with_context(|| format!("lettura risposta {family}"))?;
    parse_releases(&body, family)
}

fn archive_file_name(runner: &RemoteRunner) -> String {
    let stripped = runner
        .url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('/')
        .next()
        .unwrap_or_default();
    if validate_runner_name(stripped).is_ok() {
        stripped.to_string()
    } else {
        let ext = match runner.family {
            RunnerFamily::DwProton => "tar.xz",
            RunnerFamily::GeProton => "tar.gz",
        };
        format!("{}.{ext}", runner.name)
    }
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

fn cleanup_stale_extract_dirs(runners_dir: &Path, runner_name: &str) {
    let prefix = format!(".extract-{runner_name}-");
    let Ok(entries) = std::fs::read_dir(runners_dir) else {
        return;
    };
    for e in entries.flatten() {
        let fname = e.file_name();
        let Some(s) = fname.to_str() else { continue };
        let Some(rest) = s.strip_prefix(&prefix) else { continue };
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

fn finalize_extracted(temp_dir: &Path, runners_dir: &Path, runner_name: &str) -> Result<PathBuf> {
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
            bail!("archivio non valido: symlink al livello radice ({})", p.display());
        }
        if meta.is_dir() {
            top_dirs.push(p);
        } else {
            other_entries += 1;
        }
    }

    if top_dirs.len() != 1 || other_entries != 0 {
        bail!(
            "archivio runner non valido: attesa una singola cartella radice (trovate {} cartelle, {} altri elementi)",
            top_dirs.len(),
            other_entries
        );
    }

    let top_dir = top_dirs.pop().unwrap();
    let canon_top = top_dir
        .canonicalize()
        .with_context(|| format!("canonicalizzazione di {}", top_dir.display()))?;
    if !canon_top.starts_with(&canon_temp) || canon_top == canon_temp {
        bail!("archivio non valido: percorso estratto fuori dalla cartella temporanea");
    }

    let proton = top_dir.join("proton");
    if std::fs::symlink_metadata(&proton).is_err() {
        bail!("archivio runner non valido: manca il file 'proton' in {}", top_dir.display());
    }
    let canon_proton = proton
        .canonicalize()
        .with_context(|| format!("file 'proton' non valido in {}", top_dir.display()))?;
    if !canon_proton.starts_with(&canon_top) {
        bail!("archivio non valido: 'proton' punta fuori dalla cartella estratta");
    }
    let proton_meta = std::fs::metadata(&canon_proton)?;
    if !proton_meta.is_file() {
        bail!("archivio runner non valido: 'proton' non è un file regolare");
    }
    if (proton_meta.permissions().mode() & 0o111) == 0 {
        bail!("archivio runner non valido: 'proton' non è eseguibile");
    }

    let dest = runners_dir.join(runner_name);
    let old_backup = temp_dir.join(".old-runner");
    let had_existing = std::fs::symlink_metadata(&dest).is_ok();
    if had_existing {
        std::fs::rename(&dest, &old_backup)
            .with_context(|| format!("spostamento del runner precedente {}", dest.display()))?;
    }
    if let Err(e) = std::fs::rename(&top_dir, &dest) {
        if had_existing {
            let _ = std::fs::rename(&old_backup, &dest);
        }
        return Err(e).with_context(|| format!("installazione runner in {}", dest.display()));
    }
    Ok(dest)
}

async fn extract_and_install(
    archive_path: &Path,
    runners_dir: &Path,
    runner_name: &str,
    tx: &Option<ProgressTx>,
) -> Result<PathBuf> {
    validate_runner_name(runner_name)?;
    tokio::fs::create_dir_all(runners_dir).await?;
    cleanup_stale_extract_dirs(runners_dir, runner_name);

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp_dir = runners_dir.join(format!(
        ".extract-{runner_name}-{}-{ts}",
        std::process::id()
    ));
    tokio::fs::create_dir_all(&temp_dir).await?;
    let _guard = DirGuard { path: temp_dir.clone() };

    send(tx, Progress::Stage(format!("Estrazione di {runner_name}")));

    let output = tokio::process::Command::new("tar")
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(&temp_dir)
        .kill_on_drop(true)
        .output()
        .await
        .context("avvio di tar per estrazione runner")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "estrazione archivio fallita (tar {}): {}",
            output.status,
            stderr.trim()
        );
    }

    let temp_for_finalize = temp_dir.clone();
    let runners_for_finalize = runners_dir.to_path_buf();
    let name_owned = runner_name.to_string();
    let dest = tokio::task::spawn_blocking(move || {
        finalize_extracted(&temp_for_finalize, &runners_for_finalize, &name_owned)
    })
    .await??;

    Ok(dest)
}

/// Scarica ed estrae un runner remoto in `paths::runners_dir()`.
pub async fn install(
    client: &reqwest::Client,
    runner: &RemoteRunner,
    tx: Option<ProgressTx>,
) -> Result<PathBuf> {
    validate_runner_name(&runner.name)?;

    let downloads_dir = paths::cache_dir().join("downloads");
    tokio::fs::create_dir_all(&downloads_dir).await?;

    let filename = archive_file_name(runner);
    let archive_path = downloads_dir.join(&filename);
    let part_path = downloads_dir.join(format!("{filename}.part"));

    let reuse_cached = runner.size > 0
        && tokio::fs::metadata(&archive_path)
            .await
            .is_ok_and(|m| m.is_file() && m.len() == runner.size);

    if reuse_cached {
        tracing::info!(runner = %runner.name, family = %runner.family, "riuso archivio runner in cache");
        send(&tx, Progress::Stage(format!("Archivio in cache per {}", runner.name)));
        send(&tx, Progress::Download { done: runner.size, total: runner.size });
    } else {
        tracing::info!(runner = %runner.name, family = %runner.family, size = runner.size, "avvio download runner");
        send(&tx, Progress::Stage(format!("Download di {}", runner.name)));
        let mut resp = client
            .get(&runner.url)
            .header(USER_AGENT, APP_USER_AGENT)
            .send()
            .await
            .with_context(|| format!("download di {}", runner.url))?
            .error_for_status()
            .with_context(|| format!("errore HTTP durante il download di {}", runner.name))?;

        let content_len = resp.content_length();
        let total = content_len.unwrap_or(runner.size);
        send(&tx, Progress::Download { done: 0, total });

        let mut part_guard = FileGuard::new(part_path.clone());
        let mut file = tokio::fs::File::create(&part_path)
            .await
            .with_context(|| format!("creazione di {}", part_path.display()))?;

        let mut done = 0u64;
        while let Some(chunk) = resp
            .chunk()
            .await
            .with_context(|| format!("lettura flusso download per {}", runner.name))?
        {
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            send(&tx, Progress::Download { done, total });
        }
        file.flush().await?;
        drop(file);

        if let Some(expected) = content_len {
            if done != expected {
                bail!("download incompleto per {}: {done}/{expected} byte", runner.name);
            }
        }

        tokio::fs::rename(&part_path, &archive_path)
            .await
            .with_context(|| format!("rinomina di {}", part_path.display()))?;
        part_guard.disarm();
    }

    let runners_dir = paths::runners_dir();
    match extract_and_install(&archive_path, &runners_dir, &runner.name, &tx).await {
        Ok(dest) => {
            let _ = tokio::fs::remove_file(&archive_path).await;
            tracing::info!(runner = %runner.name, path = %dest.display(), "runner installato");
            send(&tx, Progress::Stage(format!("{} installato", runner.name)));
            Ok(dest)
        }
        Err(e) => {
            // Rimuove l'archivio potenzialmente corrotto così un nuovo tentativo riscarica pulito.
            let _ = tokio::fs::remove_file(&archive_path).await;
            tracing::warn!(runner = %runner.name, error = %e, "installazione runner fallita");
            Err(e)
        }
    }
}

fn installed_from(runners: Vec<runner::Proton>, managed_dir: &Path) -> Vec<InstalledRunner> {
    let canon_managed = managed_dir
        .canonicalize()
        .unwrap_or_else(|_| managed_dir.to_path_buf());
    runners
        .into_iter()
        .map(|p| {
            let canon_path = p.path.canonicalize().unwrap_or_else(|_| p.path.clone());
            let managed = canon_path.parent() == Some(canon_managed.as_path())
                || p.path.parent() == Some(managed_dir);
            InstalledRunner {
                name: p.name,
                path: p.path,
                managed,
            }
        })
        .collect()
}

/// Elenca tutti i runner installati (sia gestiti da noi che esterni, es. Steam).
pub fn installed() -> Vec<InstalledRunner> {
    installed_from(runner::list(), &paths::runners_dir())
}

fn uninstall_in(runners_dir: &Path, name: &str) -> Result<()> {
    validate_runner_name(name)?;
    let target = runners_dir.join(name);
    let meta = std::fs::symlink_metadata(&target)
        .with_context(|| format!("runner gestito non trovato: {name}"))?;
    if meta.file_type().is_symlink() {
        bail!("rifiuto di rimuovere symlink: {}", target.display());
    }
    if !meta.is_dir() {
        bail!("percorso runner non valido: {}", target.display());
    }
    let canon_root = runners_dir
        .canonicalize()
        .with_context(|| format!("cartella runner non valida: {}", runners_dir.display()))?;
    let canon_target = target
        .canonicalize()
        .with_context(|| format!("percorso runner non valido: {}", target.display()))?;
    if canon_target.parent() != Some(canon_root.as_path()) {
        bail!("rifiuto di rimuovere runner fuori da {}", runners_dir.display());
    }
    std::fs::remove_dir_all(&canon_target)
        .with_context(|| format!("rimozione di {}", canon_target.display()))?;
    Ok(())
}

/// Restituisce i nomi dei runner consigliati dalla lista: le ultime 3 versioni
/// di `dwproton` e l'ultima di `GE-Proton` (ordinate per data di pubblicazione
/// decrescente, preservando l'ordine dell'API a parità di data).
pub fn recommended(list: &[RemoteRunner]) -> Vec<String> {
    let pick = |family: RunnerFamily, max: usize| -> Vec<String> {
        let mut items: Vec<(usize, &RemoteRunner)> = list
            .iter()
            .enumerate()
            .filter(|(_, r)| r.family == family)
            .collect();
        items.sort_by(|(ia, a), (ib, b)| {
            b.published.cmp(&a.published).then_with(|| ia.cmp(ib))
        });
        let mut out = Vec::new();
        for (_, r) in items {
            if !out.contains(&r.name) {
                out.push(r.name.clone());
                if out.len() >= max {
                    break;
                }
            }
        }
        out
    };

    let mut out = pick(RunnerFamily::DwProton, 3);
    for name in pick(RunnerFamily::GeProton, 1) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Rimuove un runner gestito all'interno di `paths::runners_dir()`.
pub fn uninstall(name: &str) -> Result<()> {
    uninstall_in(&paths::runners_dir(), name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const SAMPLE_DWPROTON_JSON: &str = r#"[
        {
            "tag_name": "dwproton-10.0-18",
            "published_at": "2026-11-10T12:00:00Z",
            "draft": false,
            "assets": [
                {
                    "name": "dwproton-10.0-18-x86_64.tar.xz.sha256sum",
                    "size": 98,
                    "browser_download_url": "https://git.dawn.wine/dawn-winery/dwproton/releases/download/dwproton-10.0-18/dwproton-10.0-18-x86_64.tar.xz.sha256sum"
                },
                {
                    "name": "dwproton-10.0-18-x86_64.tar.xz",
                    "size": 412345678,
                    "browser_download_url": "https://git.dawn.wine/dawn-winery/dwproton/releases/download/dwproton-10.0-18/dwproton-10.0-18-x86_64.tar.xz"
                }
            ]
        },
        {
            "tag_name": "dwproton-draft",
            "published_at": "2026-11-11T00:00:00Z",
            "draft": true,
            "assets": [
                {
                    "name": "dwproton-draft-x86_64.tar.xz",
                    "size": 100,
                    "browser_download_url": "https://example.invalid/draft.tar.xz"
                }
            ]
        },
        {
            "tag_name": "dwproton-no-asset",
            "published_at": "2026-10-01T00:00:00Z",
            "assets": [
                {
                    "name": "source.tar.gz",
                    "size": 500,
                    "browser_download_url": "https://example.invalid/source.tar.gz"
                }
            ]
        }
    ]"#;

    const SAMPLE_GE_PROTON_JSON: &str = r#"[
        {
            "tag_name": "GE-Proton10-4",
            "published_at": "2026-11-05T18:30:00Z",
            "draft": false,
            "assets": [
                {
                    "name": "GE-Proton10-4-aarch64.tar.gz",
                    "size": 300000000,
                    "browser_download_url": "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton10-4/GE-Proton10-4-aarch64.tar.gz"
                },
                {
                    "name": "GE-Proton10-4-x86_64.tar.gz",
                    "size": 512000000,
                    "browser_download_url": "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton10-4/GE-Proton10-4-x86_64.tar.gz"
                },
                {
                    "name": "GE-Proton10-4.sha512sum",
                    "size": 150,
                    "browser_download_url": "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton10-4/GE-Proton10-4.sha512sum"
                }
            ]
        },
        {
            "tag_name": "GE-Proton9-27",
            "published_at": "2026-04-01T10:00:00Z",
            "draft": false,
            "assets": [
                {
                    "name": "GE-Proton9-27-aarch64.tar.gz",
                    "size": 250000000,
                    "browser_download_url": "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27-aarch64.tar.gz"
                },
                {
                    "name": "GE-Proton9-27.tar.gz",
                    "size": 480000000,
                    "browser_download_url": "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz"
                }
            ]
        },
        {
            "tag_name": "GE-Proton-arm-only",
            "published_at": "2026-03-01T10:00:00Z",
            "assets": [
                {
                    "name": "GE-Proton-arm-only-aarch64.tar.gz",
                    "size": 250000000,
                    "browser_download_url": "https://example.invalid/arm.tar.gz"
                }
            ]
        }
    ]"#;

    #[test]
    fn parses_dwproton_forgejo_json() {
        let items = parse_releases(SAMPLE_DWPROTON_JSON, RunnerFamily::DwProton).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "dwproton-10.0-18");
        assert_eq!(items[0].family, RunnerFamily::DwProton);
        assert_eq!(items[0].size, 412345678);
        assert_eq!(items[0].published, "2026-11-10T12:00:00Z");
        assert!(items[0].url.ends_with("dwproton-10.0-18-x86_64.tar.xz"));
    }

    #[test]
    fn parses_ge_proton_github_json_and_skips_aarch64() {
        let items = parse_releases(SAMPLE_GE_PROTON_JSON, RunnerFamily::GeProton).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "GE-Proton10-4");
        assert_eq!(items[0].family, RunnerFamily::GeProton);
        assert_eq!(items[0].size, 512000000);
        assert!(items[0].url.ends_with("GE-Proton10-4-x86_64.tar.gz"));

        assert_eq!(items[1].name, "GE-Proton9-27");
        assert!(items[1].url.ends_with("GE-Proton9-27.tar.gz"));
        assert!(!items[1].url.contains("aarch64"));
    }

    #[test]
    fn runner_family_display_names() {
        assert_eq!(RunnerFamily::DwProton.to_string(), "dwproton");
        assert_eq!(RunnerFamily::GeProton.to_string(), "GE-Proton");
    }

    #[test]
    fn installed_classifies_managed_and_external() {
        let dir = tempfile::tempdir().unwrap();
        let managed = dir.path().join("runners");
        let steam = dir.path().join("steam");
        std::fs::create_dir_all(managed.join("dwproton-10")).unwrap();
        std::fs::create_dir_all(steam.join("GE-Proton9-27")).unwrap();

        let list = installed_from(
            vec![
                runner::Proton {
                    name: "dwproton-10".into(),
                    path: managed.join("dwproton-10"),
                },
                runner::Proton {
                    name: "GE-Proton9-27".into(),
                    path: steam.join("GE-Proton9-27"),
                },
            ],
            &managed,
        );
        assert_eq!(list.len(), 2);
        assert!(list[0].managed);
        assert!(!list[1].managed);
    }

    #[test]
    fn uninstall_removes_only_managed_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let runners_dir = dir.path().join("runners");
        let external_dir = dir.path().join("external");
        std::fs::create_dir_all(runners_dir.join("dwproton-10")).unwrap();
        std::fs::write(runners_dir.join("dwproton-10/proton"), b"#!/bin/sh\n").unwrap();
        std::fs::create_dir_all(external_dir.join("GE-Proton9-27")).unwrap();
        std::os::unix::fs::symlink(
            external_dir.join("GE-Proton9-27"),
            runners_dir.join("symlinked-runner"),
        )
        .unwrap();

        // Refuses traversal and invalid names.
        for bad in ["", ".", "..", "../external", "../external/GE-Proton9-27", "a/b", "/tmp", ".hidden", "a\\b", "x\0y"] {
            assert!(uninstall_in(&runners_dir, bad).is_err(), "expected error for {bad:?}");
        }

        // Refuses unmanaged runner (not present in runners_dir).
        assert!(uninstall_in(&runners_dir, "GE-Proton9-27").is_err());

        // Refuses symlink inside runners_dir pointing outside.
        assert!(uninstall_in(&runners_dir, "symlinked-runner").is_err());
        assert!(external_dir.join("GE-Proton9-27").is_dir());

        // Removes genuine managed runner.
        uninstall_in(&runners_dir, "dwproton-10").unwrap();
        assert!(!runners_dir.join("dwproton-10").exists());
    }

    fn make_raw_tar_with_entry(entry_name: &str, content: &[u8]) -> Vec<u8> {
        let mut header = [0u8; 512];
        let name_bytes = entry_name.as_bytes();
        header[..name_bytes.len()].copy_from_slice(name_bytes);
        header[100..108].copy_from_slice(b"0000755\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        let size_oct = format!("{:011o}\0", content.len());
        header[124..136].copy_from_slice(size_oct.as_bytes());
        header[136..148].copy_from_slice(b"00000000000\0");
        header[148..156].copy_from_slice(b"        ");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let checksum: u32 = header.iter().map(|&b| b as u32).sum();
        let chk = format!("{checksum:06o}\0 ");
        header[148..156].copy_from_slice(chk.as_bytes());

        let mut out = Vec::new();
        out.extend_from_slice(&header);
        out.extend_from_slice(content);
        let rem = content.len() % 512;
        if rem != 0 {
            out.resize(out.len() + (512 - rem), 0);
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    #[tokio::test]
    async fn extract_and_install_valid_and_replaces_existing() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let top = src.join("dwproton-10.0-18");
        std::fs::create_dir_all(&top).unwrap();
        let proton = top.join("proton");
        std::fs::write(&proton, b"#!/bin/sh\necho ok\n").unwrap();
        std::fs::set_permissions(&proton, std::fs::Permissions::from_mode(0o755)).unwrap();

        let archive = dir.path().join("dwproton.tar.gz");
        let status = Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(&src)
            .arg("dwproton-10.0-18")
            .status()
            .unwrap();
        assert!(status.success());

        let runners_dir = dir.path().join("runners");
        let installed = extract_and_install(&archive, &runners_dir, "dwproton-10.0-18", &None)
            .await
            .unwrap();
        assert_eq!(installed, runners_dir.join("dwproton-10.0-18"));
        assert!(installed.join("proton").is_file());

        // Re-installing over an existing runner succeeds cleanly without leaving temp dirs.
        let reinstalled = extract_and_install(&archive, &runners_dir, "dwproton-10.0-18", &None)
            .await
            .unwrap();
        assert_eq!(reinstalled, installed);
        let leftovers: Vec<_> = std::fs::read_dir(&runners_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".extract-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[tokio::test]
    async fn extract_and_install_rejects_non_executable_proton_and_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let runners_dir = dir.path().join("runners");

        // 1) Non-executable proton file must be rejected.
        let src = dir.path().join("src_nonexec");
        let top = src.join("bad-runner");
        std::fs::create_dir_all(&top).unwrap();
        let proton = top.join("proton");
        std::fs::write(&proton, b"not executable").unwrap();
        std::fs::set_permissions(&proton, std::fs::Permissions::from_mode(0o644)).unwrap();

        let nonexec_archive = dir.path().join("nonexec.tar.gz");
        let status = Command::new("tar")
            .args(["-czf"])
            .arg(&nonexec_archive)
            .arg("-C")
            .arg(&src)
            .arg("bad-runner")
            .status()
            .unwrap();
        assert!(status.success());
        assert!(extract_and_install(&nonexec_archive, &runners_dir, "bad-runner", &None)
            .await
            .is_err());
        assert!(!runners_dir.join("bad-runner").exists());

        // 2) Archive with '..' path traversal must be rejected.
        let evil_tar = dir.path().join("evil.tar");
        std::fs::write(&evil_tar, make_raw_tar_with_entry("../escaped.txt", b"pwn")).unwrap();
        assert!(extract_and_install(&evil_tar, &runners_dir, "evil-runner", &None)
            .await
            .is_err());
        assert!(!dir.path().join("escaped.txt").exists());
        assert!(!runners_dir.join("escaped.txt").exists());
    }

    #[test]
    fn recommended_picks_latest_three_dwproton_and_latest_ge_proton() {
        let mk = |name: &str, family: RunnerFamily, published: &str| RemoteRunner {
            name: name.into(),
            family,
            url: format!("https://example.invalid/{name}.tar.xz"),
            size: 100,
            published: published.into(),
        };

        let list = vec![
            mk("dwproton-10.0-15", RunnerFamily::DwProton, "2026-09-01T00:00:00Z"),
            mk("dwproton-10.0-18", RunnerFamily::DwProton, "2026-12-01T00:00:00Z"),
            mk("dwproton-10.0-16", RunnerFamily::DwProton, "2026-10-01T00:00:00Z"),
            mk("dwproton-10.0-17", RunnerFamily::DwProton, "2026-11-01T00:00:00Z"),
            mk("GE-Proton9-27", RunnerFamily::GeProton, "2026-04-01T00:00:00Z"),
            mk("GE-Proton10-4", RunnerFamily::GeProton, "2026-11-05T00:00:00Z"),
        ];

        assert_eq!(
            recommended(&list),
            vec![
                "dwproton-10.0-18",
                "dwproton-10.0-17",
                "dwproton-10.0-16",
                "GE-Proton10-4",
            ]
        );
        assert!(recommended(&[]).is_empty());
    }
}
