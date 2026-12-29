//! Downloader Sophon: verifica, installazione, riparazione e aggiornamento.

pub mod manifest;

use std::collections::{BTreeSet, HashMap};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use futures::{stream, StreamExt, TryStreamExt};
use md5::{Digest, Md5};
use tokio::sync::mpsc::UnboundedSender;

use crate::api::Download;
pub use manifest::{Asset, Chunk, LoadedManifest, Manifest};

const VERSION_FILE: &str = ".pp-version";
const FILES_FILE: &str = ".pp-files";
const TMP_SUFFIX: &str = ".pp-tmp";

#[derive(Debug, Clone)]
pub enum Progress {
    Stage(String),
    /// File controllati su totale.
    Verify { done: u64, total: u64 },
    /// Byte (decompressi) pronti su totale.
    Download { done: u64, total: u64 },
    Warning(String),
}

pub type ProgressTx = UnboundedSender<Progress>;

fn send(tx: &Option<ProgressTx>, p: Progress) {
    if let Some(tx) = tx {
        let _ = tx.send(p);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMode {
    /// Solo esistenza e dimensione.
    Fast,
    /// Dimensione e MD5 dell'intero file.
    Full,
}

/// Un file da scaricare o riparare.
#[derive(Debug, Clone)]
pub struct Job {
    pub asset: Asset,
    pub download: Download,
}

/// Percorso sicuro e normalizzato dentro la cartella del gioco.
fn target_path(game_dir: &Path, name: &str) -> Result<PathBuf> {
    if name.is_empty() || name.contains(['\0', '\n', '\r']) {
        bail!("nome di file non valido nel manifest: {name}");
    }
    let mut out = game_dir.to_path_buf();
    let mut count = 0usize;
    for c in Path::new(name).components() {
        match c {
            Component::Normal(part) => {
                out.push(part);
                count += 1;
            }
            _ => bail!("nome di file non valido nel manifest: {name}"),
        }
    }
    if count == 0 {
        bail!("nome di file non valido nel manifest: {name}");
    }
    Ok(out)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(TMP_SUFFIX);
    PathBuf::from(os)
}

/// Deduplica i job che puntano allo stesso percorso (vince l'ultimo, mantenendo l'ordine).
fn dedupe_jobs(game_dir: &Path, jobs: Vec<Job>) -> Result<Vec<Job>> {
    let mut out: Vec<Job> = Vec::with_capacity(jobs.len());
    let mut seen: HashMap<PathBuf, usize> = HashMap::with_capacity(jobs.len());
    for job in jobs {
        let key = target_path(game_dir, &job.asset.name)?;
        if let Some(&idx) = seen.get(&key) {
            out[idx] = job;
        } else {
            seen.insert(key, out.len());
            out.push(job);
        }
    }
    Ok(out)
}

fn write_atomic(path: &Path, content: &[u8]) -> Result<()> {
    let tmp = tmp_path(path);
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn md5_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut h = Md5::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

fn asset_ok(game_dir: &Path, asset: &Asset, mode: VerifyMode) -> Result<bool> {
    let path = target_path(game_dir, &asset.name)?;
    if asset.is_dir() {
        return Ok(path.is_dir());
    }
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return Ok(false),
    };
    if !meta.is_file() || meta.len() != asset.size {
        return Ok(false);
    }
    if mode == VerifyMode::Fast {
        return Ok(true);
    }
    if asset.size == 0 && asset.md5.is_empty() {
        return Ok(true);
    }
    Ok(md5_file(&path)?.eq_ignore_ascii_case(&asset.md5))
}

/// Restituisce i file mancanti o danneggiati.
pub async fn verify(
    game_dir: &Path,
    manifests: &[LoadedManifest],
    mode: VerifyMode,
    threads: usize,
    tx: Option<ProgressTx>,
) -> Result<Vec<Job>> {
    let raw_jobs: Vec<Job> = manifests
        .iter()
        .flat_map(|m| {
            m.manifest.assets.iter().map(|a| Job {
                asset: a.clone(),
                download: m.info.chunk_download.clone(),
            })
        })
        .collect();
    let jobs = dedupe_jobs(game_dir, raw_jobs)?;
    let total = jobs.len() as u64;
    let done = Arc::new(Mutex::new(0u64));
    send(&tx, Progress::Stage("Verifica dei file".into()));
    send(&tx, Progress::Verify { done: 0, total });

    let game_dir = game_dir.to_path_buf();
    let bad: Vec<Option<Job>> = stream::iter(jobs)
        .map(|job| {
            let game_dir = game_dir.clone();
            let done = done.clone();
            let tx = tx.clone();
            async move {
                let asset = job.asset.clone();
                let ok = tokio::task::spawn_blocking(move || asset_ok(&game_dir, &asset, mode))
                    .await??;
                {
                    let mut n = done.lock().unwrap_or_else(|e| e.into_inner());
                    *n += 1;
                    send(&tx, Progress::Verify { done: *n, total });
                }
                Ok::<_, anyhow::Error>(if ok { None } else { Some(job) })
            }
        })
        .buffer_unordered(threads.max(1))
        .try_collect()
        .await?;
    Ok(bad.into_iter().flatten().collect())
}

async fn fetch_chunk(client: &reqwest::Client, dl: &Download, chunk: &Chunk) -> Result<Vec<u8>> {
    if dl.encryption != 0 {
        bail!("chunk {}: contenuto cifrato non supportato", chunk.name);
    }
    if !matches!(dl.compression, 0 | 1) {
        bail!("chunk: compressione {} non supportata", dl.compression);
    }
    let url = dl.url(&chunk.name);
    let mut last_err = None;
    for attempt in 0..4 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(2u64.pow(attempt))).await;
        }
        let res = async {
            let raw = client.get(&url).send().await?.error_for_status()?.bytes().await?;
            if !chunk.compressed_md5.is_empty()
                && !manifest::md5_hex(&raw).eq_ignore_ascii_case(&chunk.compressed_md5)
            {
                bail!("chunk {}: MD5 compresso errato", chunk.name);
            }
            let data = match dl.compression {
                0 => raw.to_vec(),
                1 => zstd::stream::decode_all(raw.as_ref())?,
                c => bail!("chunk: compressione {c} non supportata"),
            };
            if data.len() as u64 != chunk.decompressed_size
                || !manifest::md5_hex(&data).eq_ignore_ascii_case(&chunk.decompressed_md5)
            {
                bail!("chunk {}: contenuto decompresso non valido", chunk.name);
            }
            Ok(data)
        }
        .await;
        match res {
            Ok(d) => return Ok(d),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap()).with_context(|| format!("download di {url}"))
}

/// Legge un tratto di file e controlla l'MD5: serve per riusare i chunk già buoni.
fn region_matches(file: &File, chunk: &Chunk) -> bool {
    let mut buf = vec![0u8; chunk.decompressed_size as usize];
    file.read_exact_at(&mut buf, chunk.offset).is_ok()
        && manifest::md5_hex(&buf).eq_ignore_ascii_case(&chunk.decompressed_md5)
}

async fn repair_asset(
    client: reqwest::Client,
    game_dir: PathBuf,
    job: Job,
    chunk_threads: usize,
    done: Arc<Mutex<u64>>,
    total: u64,
    tx: Option<ProgressTx>,
) -> Result<()> {
    let asset = &job.asset;
    let path = target_path(&game_dir, &asset.name)?;
    if asset.is_dir() {
        tokio::fs::create_dir_all(&path).await?;
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let tmp = tmp_path(&path);

    let (tmp_file, old_file) = {
        let tmp = tmp.clone();
        let path = path.clone();
        let size = asset.size;
        tokio::task::spawn_blocking(move || -> Result<(Arc<File>, Option<Arc<File>>)> {
            let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&tmp)?;
            f.set_len(size)?;
            let old = if path.is_file() { File::open(&path).ok().map(Arc::new) } else { None };
            Ok((Arc::new(f), old))
        })
        .await??
    };

    let download = job.download.clone();
    stream::iter(asset.chunks.iter().cloned())
        .map(|chunk| {
            let tmp_file = tmp_file.clone();
            let old_file = old_file.clone();
            let client = client.clone();
            let download = download.clone();
            let done = done.clone();
            let tx = tx.clone();
            async move {
                let (c, t) = (chunk.clone(), tmp_file.clone());
                let reuse = tokio::task::spawn_blocking(move || -> Result<bool> {
                    if region_matches(&t, &c) {
                        return Ok(true);
                    }
                    if let Some(old) = old_file {
                        let mut buf = vec![0u8; c.decompressed_size as usize];
                        if old.read_exact_at(&mut buf, c.offset).is_ok()
                            && manifest::md5_hex(&buf).eq_ignore_ascii_case(&c.decompressed_md5)
                        {
                            t.write_all_at(&buf, c.offset)?;
                            return Ok(true);
                        }
                    }
                    Ok(false)
                })
                .await??;
                if !reuse {
                    let data = fetch_chunk(&client, &download, &chunk).await?;
                    let (t, off) = (tmp_file.clone(), chunk.offset);
                    tokio::task::spawn_blocking(move || t.write_all_at(&data, off)).await??;
                }
                {
                    let mut n = done.lock().unwrap_or_else(|e| e.into_inner());
                    *n += chunk.decompressed_size;
                    send(&tx, Progress::Download { done: *n, total });
                }
                Ok::<_, anyhow::Error>(())
            }
        })
        .buffer_unordered(chunk_threads.max(1))
        .try_collect::<Vec<_>>()
        .await?;

    drop(old_file);
    let (tmp2, path2, want, size) = (tmp.clone(), path.clone(), asset.md5.clone(), asset.size);
    tokio::task::spawn_blocking(move || -> Result<()> {
        tmp_file.sync_all()?;
        drop(tmp_file);
        if !(size == 0 && want.is_empty()) {
            let got = md5_file(&tmp2)?;
            if !got.eq_ignore_ascii_case(&want) {
                let _ = std::fs::remove_file(&tmp2);
                bail!("{}: MD5 finale {} atteso {}", path2.display(), got, want);
            }
        }
        std::fs::rename(&tmp2, &path2)?;
        Ok(())
    })
    .await??;
    Ok(())
}

/// Scarica e ripara i file indicati.
pub async fn repair(
    client: &reqwest::Client,
    game_dir: &Path,
    jobs: &[Job],
    threads: usize,
    tx: Option<ProgressTx>,
) -> Result<()> {
    let jobs = dedupe_jobs(game_dir, jobs.to_vec())?;
    let total: u64 = jobs
        .iter()
        .filter(|j| !j.asset.is_dir())
        .map(|j| j.asset.chunks.iter().map(|c| c.decompressed_size).sum::<u64>())
        .sum();
    let done = Arc::new(Mutex::new(0u64));
    tracing::info!(files = jobs.len(), total_bytes = total, "avvio riparazione/download file di gioco");
    send(&tx, Progress::Stage(format!("Download di {} file", jobs.len())));
    send(&tx, Progress::Download { done: 0, total });
    let threads = threads.max(1);
    let chunk_threads = threads.min(4);
    let res = stream::iter(jobs)
        .map(|job| {
            repair_asset(
                client.clone(),
                game_dir.to_path_buf(),
                job,
                chunk_threads,
                done.clone(),
                total,
                tx.clone(),
            )
        })
        .buffer_unordered(threads)
        .try_collect::<Vec<_>>()
        .await;
    match res {
        Ok(_) => {
            tracing::info!(total_bytes = total, "riparazione/download file completata");
            Ok(())
        }
        Err(e) => {
            tracing::warn!(error = %e, "riparazione/download file fallita");
            Err(e)
        }
    }
}

pub fn installed_version(game_dir: &Path) -> Option<String> {
    if let Ok(v) = std::fs::read_to_string(game_dir.join(VERSION_FILE)) {
        let v = v.trim().to_string();
        if !v.is_empty() {
            return Some(v);
        }
    }
    let ini = std::fs::read_to_string(game_dir.join("config.ini")).ok()?;
    ini.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        if k.trim() == "game_version" {
            let v = v.trim();
            (!v.is_empty()).then(|| v.to_string())
        } else {
            None
        }
    })
}

fn write_state(game_dir: &Path, tag: &str, manifests: &[LoadedManifest]) -> Result<()> {
    let names: BTreeSet<&str> = manifests
        .iter()
        .flat_map(|m| m.manifest.assets.iter().map(|a| a.name.as_str()))
        .collect();
    let list: Vec<&str> = names.into_iter().collect();
    write_atomic(&game_dir.join(FILES_FILE), list.join("\n").as_bytes())?;
    write_atomic(&game_dir.join(VERSION_FILE), format!("{tag}\n").as_bytes())?;
    Ok(())
}

/// Installa, aggiorna o ripara il gioco fino al build indicato.
pub async fn sync(
    client: &reqwest::Client,
    game_dir: &Path,
    tag: &str,
    manifests: &[LoadedManifest],
    mode: VerifyMode,
    threads: usize,
    tx: Option<ProgressTx>,
) -> Result<()> {
    if manifests.is_empty() {
        bail!("nessun manifest fornito per la sincronizzazione");
    }
    tracing::info!(
        tag,
        mode = ?mode,
        game_dir = %game_dir.display(),
        "avvio installazione/sincronizzazione gioco"
    );
    tokio::fs::create_dir_all(game_dir).await?;
    let bad = match verify(game_dir, manifests, mode, threads, tx.clone()).await {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(tag, error = %e, "verifica file di gioco fallita");
            return Err(e);
        }
    };
    tracing::info!(tag, files_to_repair = bad.len(), "verifica file completata");
    if !bad.is_empty() {
        if let Err(e) = repair(client, game_dir, &bad, threads, tx.clone()).await {
            tracing::warn!(tag, error = %e, "sincronizzazione gioco interrotta per errore");
            return Err(e);
        }
    }

    if let Ok(old) = std::fs::read_to_string(game_dir.join(FILES_FILE)) {
        let new: BTreeSet<PathBuf> = manifests
            .iter()
            .flat_map(|m| m.manifest.assets.iter())
            .filter_map(|a| target_path(game_dir, &a.name).ok())
            .collect();
        let version_file = game_dir.join(VERSION_FILE);
        let files_file = game_dir.join(FILES_FILE);
        let canon_game = game_dir.canonicalize().ok();
        for name in old.lines().filter(|l| !l.is_empty()) {
            let Ok(p) = target_path(game_dir, name) else { continue };
            if new.contains(&p) || p == version_file || p == files_file {
                continue;
            }
            let in_game_dir = match (&canon_game, p.parent().and_then(|d| d.canonicalize().ok())) {
                (Some(root), Some(parent)) => parent.starts_with(root),
                _ => false,
            };
            if !in_game_dir {
                continue;
            }
            if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
                match std::fs::remove_file(&p) {
                    Ok(()) => send(&tx, Progress::Warning(format!("rimosso file obsoleto {name}"))),
                    Err(e) => send(
                        &tx,
                        Progress::Warning(format!("impossibile rimuovere file obsoleto {name}: {e}")),
                    ),
                }
            }
        }
    }
    write_state(game_dir, tag, manifests)?;
    tracing::info!(tag, "installazione/sincronizzazione gioco completata");
    send(&tx, Progress::Stage("Gioco pronto".into()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ManifestFile, ManifestInfo, Stats};
    use tokio::sync::mpsc;

    fn dummy_download() -> Download {
        Download {
            url_prefix: "http://127.0.0.1:0".into(),
            url_suffix: String::new(),
            compression: 0,
            encryption: 0,
        }
    }

    fn make_chunk(name: &str, offset: u64, data: &[u8]) -> Chunk {
        Chunk {
            name: name.into(),
            decompressed_md5: manifest::md5_hex(data),
            offset,
            compressed_size: data.len() as u64,
            decompressed_size: data.len() as u64,
            xxh64: 0,
            compressed_md5: String::new(),
        }
    }

    fn make_file_asset(name: &str, data: &[u8]) -> Asset {
        let chunks = if data.is_empty() {
            Vec::new()
        } else {
            let mid = data.len() / 2;
            if mid > 0 {
                vec![
                    make_chunk("c0", 0, &data[..mid]),
                    make_chunk("c1", mid as u64, &data[mid..]),
                ]
            } else {
                vec![make_chunk("c0", 0, data)]
            }
        };
        Asset {
            name: name.into(),
            chunks,
            asset_type: 0,
            size: data.len() as u64,
            md5: manifest::md5_hex(data),
        }
    }

    fn make_dir_asset(name: &str) -> Asset {
        Asset {
            name: name.into(),
            chunks: Vec::new(),
            asset_type: 64,
            size: 0,
            md5: String::new(),
        }
    }

    fn make_manifest(field: &str, assets: Vec<Asset>) -> LoadedManifest {
        LoadedManifest {
            info: ManifestInfo {
                matching_field: field.into(),
                manifest: ManifestFile { id: "m1".into(), checksum: String::new() },
                chunk_download: dummy_download(),
                manifest_download: dummy_download(),
                stats: Stats { compressed_size: 0, uncompressed_size: 0, file_count: 0 },
            },
            manifest: Manifest { assets },
        }
    }

    #[test]
    fn rejects_bad_paths() {
        let d = Path::new("/tmp/x");
        assert!(target_path(d, "").is_err());
        assert!(target_path(d, ".").is_err());
        assert!(target_path(d, "./a").is_err());
        assert!(target_path(d, "..").is_err());
        assert!(target_path(d, "../etc/passwd").is_err());
        assert!(target_path(d, "a/../b").is_err());
        assert!(target_path(d, "/etc/passwd").is_err());
        assert!(target_path(d, "a\nb").is_err());
        assert!(target_path(d, "a\rb").is_err());
        assert!(target_path(d, "a\0b").is_err());
        assert_eq!(target_path(d, "PetitPlanet_Data/level0").unwrap(), d.join("PetitPlanet_Data/level0"));
        assert_eq!(target_path(d, "a//b/").unwrap(), d.join("a/b"));
    }

    #[test]
    fn region_reuse() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"helloworld").unwrap();
        let f = File::open(&p).unwrap();
        let c = make_chunk("n", 5, b"world");
        assert!(region_matches(&f, &c));
        let c2 = Chunk { offset: 0, ..c };
        assert!(!region_matches(&f, &c2));
    }

    #[test]
    fn version_from_config_ini() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.ini"), "[General]\ngame_version=1.0.0\n").unwrap();
        assert_eq!(installed_version(dir.path()).as_deref(), Some("1.0.0"));
    }

    #[test]
    fn version_precedence_and_edge_cases() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(installed_version(dir.path()), None);

        // Empty game_version= must return None.
        std::fs::write(dir.path().join("config.ini"), "[General]\ngame_version=\n").unwrap();
        assert_eq!(installed_version(dir.path()), None);

        // Spaces around '=' in config.ini.
        std::fs::write(dir.path().join("config.ini"), "[General]\ngame_version = 1.2.3 \n").unwrap();
        assert_eq!(installed_version(dir.path()).as_deref(), Some("1.2.3"));

        // Whitespace-only .pp-version falls back to config.ini.
        std::fs::write(dir.path().join(VERSION_FILE), "   \n").unwrap();
        assert_eq!(installed_version(dir.path()).as_deref(), Some("1.2.3"));

        // .pp-version takes precedence over config.ini.
        std::fs::write(dir.path().join(VERSION_FILE), "2.0.0\n").unwrap();
        assert_eq!(installed_version(dir.path()).as_deref(), Some("2.0.0"));
    }

    #[tokio::test]
    async fn verify_fast_vs_full_and_dedupes() {
        let dir = tempfile::tempdir().unwrap();
        let good = make_file_asset("sub/good.bin", b"abcdef");
        let corrupt = make_file_asset("corrupt.bin", b"123456");
        let missing = make_file_asset("missing.bin", b"xyz");
        let empty = make_file_asset("empty.bin", b"");
        let folder = make_dir_asset("assets_dir");

        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/good.bin"), b"abcdef").unwrap();
        // Same size as corrupt.bin, wrong content.
        std::fs::write(dir.path().join("corrupt.bin"), b"654321").unwrap();
        std::fs::write(dir.path().join("empty.bin"), b"").unwrap();
        std::fs::create_dir_all(dir.path().join("assets_dir")).unwrap();

        let m1 = make_manifest(
            "game",
            vec![good.clone(), corrupt.clone(), missing.clone(), empty.clone(), folder.clone()],
        );
        // Duplicate of missing.bin with unnormalized path.
        let dup_missing = Asset { name: "missing.bin".into(), ..missing.clone() };
        let dup_good = Asset { name: "sub//good.bin".into(), ..good.clone() };
        let m2 = make_manifest("en-us", vec![dup_missing, dup_good]);

        let (tx, mut rx) = mpsc::unbounded_channel();
        let bad_fast = verify(dir.path(), &[m1.clone(), m2.clone()], VerifyMode::Fast, 4, Some(tx))
            .await
            .unwrap();
        // Fast mode only catches missing.bin (deduped to 1).
        assert_eq!(bad_fast.len(), 1);
        assert_eq!(bad_fast[0].asset.name, "missing.bin");

        // Progress must be monotonic and end at done == total == 5 unique assets.
        let mut last_done = 0;
        let mut final_pair = None;
        while let Ok(ev) = rx.try_recv() {
            if let Progress::Verify { done, total } = ev {
                assert_eq!(total, 5);
                assert!(done >= last_done, "progress jumped backwards: {done} < {last_done}");
                last_done = done;
                final_pair = Some((done, total));
            }
        }
        assert_eq!(final_pair, Some((5, 5)));

        // Full mode catches both corrupt.bin and missing.bin.
        let bad_full = verify(dir.path(), &[m1, m2], VerifyMode::Full, 4, None).await.unwrap();
        let mut names: Vec<_> = bad_full.into_iter().map(|j| j.asset.name).collect();
        names.sort();
        assert_eq!(names, vec!["corrupt.bin", "missing.bin"]);
    }

    #[tokio::test]
    async fn repair_reuses_tmp_and_dedupes_without_race() {
        let dir = tempfile::tempdir().unwrap();
        let payload = b"hello sophon world!";
        let asset = make_file_asset("data/file.bin", payload);
        let dir_asset = Asset { size: 999, ..make_dir_asset("empty_dir") };
        let zero_asset = make_file_asset("zero.bin", b"");

        // Pre-seed .pp-tmp with valid chunks so no network is needed.
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/file.bin.pp-tmp"), payload).unwrap();

        let job1 = Job { asset: asset.clone(), download: dummy_download() };
        // Duplicate job pointing to same path (would race on .pp-tmp without dedup).
        let job1_dup = Job {
            asset: Asset { name: "data//file.bin".into(), ..asset.clone() },
            download: dummy_download(),
        };
        let job_dir = Job { asset: dir_asset, download: dummy_download() };
        let job_zero = Job { asset: zero_asset, download: dummy_download() };

        let client = reqwest::Client::new();
        let (tx, mut rx) = mpsc::unbounded_channel();
        repair(&client, dir.path(), &[job1, job1_dup, job_dir, job_zero], 4, Some(tx))
            .await
            .unwrap();

        assert_eq!(std::fs::read(dir.path().join("data/file.bin")).unwrap(), payload);
        assert!(!dir.path().join("data/file.bin.pp-tmp").exists());
        assert!(dir.path().join("empty_dir").is_dir());
        assert_eq!(std::fs::read(dir.path().join("zero.bin")).unwrap(), b"");

        let mut last_done = 0;
        let mut final_pair = None;
        while let Ok(ev) = rx.try_recv() {
            if let Progress::Download { done, total } = ev {
                assert_eq!(total, payload.len() as u64);
                assert!(done >= last_done);
                last_done = done;
                final_pair = Some((done, total));
            }
        }
        assert_eq!(final_pair, Some((payload.len() as u64, payload.len() as u64)));
    }

    #[tokio::test]
    async fn repair_reuses_old_file_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let payload = b"0123456789";
        let asset = make_file_asset("f.bin", payload);
        // Existing target already has valid chunks; repair copies them into tmp and renames.
        std::fs::write(dir.path().join("f.bin"), payload).unwrap();

        let client = reqwest::Client::new();
        let job = Job { asset, download: dummy_download() };
        repair(&client, dir.path(), &[job], 1, None).await.unwrap();
        assert_eq!(std::fs::read(dir.path().join("f.bin")).unwrap(), payload);
        assert!(!dir.path().join("f.bin.pp-tmp").exists());
    }

    #[tokio::test]
    async fn repair_removes_poisoned_tmp_on_final_md5_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let payload = b"abcdefgh";
        let mut asset = make_file_asset("bad.bin", payload);
        // Chunks match .pp-tmp so no HTTP fetch happens, but asset final MD5 is wrong.
        asset.md5 = "00000000000000000000000000000000".into();
        let tmp = dir.path().join("bad.bin.pp-tmp");
        std::fs::write(&tmp, payload).unwrap();

        let client = reqwest::Client::new();
        let job = Job { asset, download: dummy_download() };
        let err = repair(&client, dir.path(), &[job], 1, None).await;
        assert!(err.is_err());
        assert!(!tmp.exists(), "poisoned .pp-tmp should be removed on final MD5 mismatch");
        assert!(!dir.path().join("bad.bin").exists());
    }

    #[tokio::test]
    async fn fetch_chunk_fails_fast_on_unsupported_flags() {
        let client = reqwest::Client::new();
        let chunk = make_chunk("c0", 0, b"abc");
        let mut dl = dummy_download();
        dl.encryption = 1;
        let start = std::time::Instant::now();
        assert!(fetch_chunk(&client, &dl, &chunk).await.is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(1));

        dl.encryption = 0;
        dl.compression = 99;
        let start = std::time::Instant::now();
        assert!(fetch_chunk(&client, &dl, &chunk).await.is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }

    #[tokio::test]
    async fn sync_deletes_only_safe_obsolete_files_and_writes_state() {
        let outer = tempfile::tempdir().unwrap();
        let game_dir = outer.path().join("game");
        let outside_dir = outer.path().join("outside");
        std::fs::create_dir_all(game_dir.join("sub")).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let kept_data = b"kept-content";
        std::fs::write(game_dir.join("sub/kept.bin"), kept_data).unwrap();
        std::fs::write(game_dir.join("obsolete.bin"), b"old").unwrap();
        std::fs::write(game_dir.join("user_save.txt"), b"do-not-delete").unwrap();
        std::fs::write(outside_dir.join("secret.txt"), b"outside").unwrap();
        std::os::unix::fs::symlink(&outside_dir, game_dir.join("ext_link")).unwrap();

        // Previous .pp-files lists kept.bin, obsolete.bin, traversal, symlinked dir, and .pp-version.
        std::fs::write(
            game_dir.join(FILES_FILE),
            "sub/kept.bin\nobsolete.bin\n../outside/secret.txt\next_link/secret.txt\n.pp-version\n",
        )
        .unwrap();

        // New manifest references sub//kept.bin (unnormalized) -> must NOT delete sub/kept.bin!
        let m = make_manifest("game", vec![make_file_asset("sub//kept.bin", kept_data)]);
        let client = reqwest::Client::new();
        sync(&client, &game_dir, "1.1.0", &[m], VerifyMode::Full, 2, None).await.unwrap();

        assert!(game_dir.join("sub/kept.bin").is_file());
        assert!(!game_dir.join("obsolete.bin").exists());
        assert!(game_dir.join("user_save.txt").is_file());
        assert!(outside_dir.join("secret.txt").is_file());
        assert_eq!(installed_version(&game_dir).as_deref(), Some("1.1.0"));
        assert_eq!(std::fs::read_to_string(game_dir.join(FILES_FILE)).unwrap(), "sub//kept.bin");
    }

    #[tokio::test]
    async fn sync_rejects_empty_manifests_without_wiping_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("game.exe"), b"exe").unwrap();
        std::fs::write(dir.path().join(FILES_FILE), "game.exe\n").unwrap();

        let client = reqwest::Client::new();
        assert!(sync(&client, dir.path(), "1.0.0", &[], VerifyMode::Fast, 1, None).await.is_err());
        assert!(dir.path().join("game.exe").is_file());
    }
}
