//! API pubbliche di HoYoPlay e del downloader Sophon.

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::{GAME_ID, LAUNCHER_ID};

const BRANCHES_URL: &str = "https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getGameBranches";
const BUILD_URL: &str = "https://sg-public-api.hoyoverse.com/downloader/sophon_chunk/api/getBuild";

#[derive(Debug, Deserialize)]
struct Envelope<T> {
    retcode: i64,
    message: String,
    data: Option<T>,
}

impl<T> Envelope<T> {
    fn into_data(self, what: &str) -> Result<T> {
        if self.retcode != 0 {
            bail!("{what}: retcode {} ({})", self.retcode, self.message);
        }
        self.data.with_context(|| format!("{what}: risposta senza dati"))
    }
}

#[derive(Debug, Deserialize)]
struct BranchesData {
    game_branches: Vec<GameBranches>,
}

#[derive(Debug, Deserialize)]
struct GameBranches {
    main: Option<Branch>,
    pre_download: Option<Branch>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Branch {
    pub package_id: String,
    pub branch: String,
    pub password: String,
    pub tag: String,
}

#[derive(Debug, Clone)]
pub struct Branches {
    pub main: Branch,
    pub pre_download: Option<Branch>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Build {
    pub build_id: String,
    pub tag: String,
    pub manifests: Vec<ManifestInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestInfo {
    pub matching_field: String,
    pub manifest: ManifestFile,
    pub chunk_download: Download,
    pub manifest_download: Download,
    pub stats: Stats,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestFile {
    pub id: String,
    pub checksum: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Download {
    pub url_prefix: String,
    #[serde(default)]
    pub url_suffix: String,
    pub compression: u32,
    pub encryption: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Stats {
    #[serde(deserialize_with = "de_u64_str")]
    pub compressed_size: u64,
    #[serde(deserialize_with = "de_u64_str")]
    pub uncompressed_size: u64,
    #[serde(deserialize_with = "de_u64_str")]
    pub file_count: u64,
}

fn de_u64_str<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum N {
        S(String),
        U(u64),
    }
    match N::deserialize(d)? {
        N::S(s) => s.parse().map_err(serde::de::Error::custom),
        N::U(u) => Ok(u),
    }
}

impl Download {
    pub fn url(&self, name: &str) -> String {
        format!(
            "{}/{}{}",
            self.url_prefix.trim_end_matches('/'),
            name.trim_start_matches('/'),
            self.url_suffix
        )
    }
}

pub fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent("petit-anime-game-launcher")
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()?)
}

fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    status.is_server_error()
        || status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status == reqwest::StatusCode::REQUEST_TIMEOUT
}

fn is_retryable(err: &anyhow::Error) -> bool {
    err.downcast_ref::<reqwest::Error>()
        .and_then(|e| e.status())
        .map_or(true, is_retryable_status)
}

async fn with_retry_delay<T, F, Fut>(
    what: &str,
    base_delay: std::time::Duration,
    mut f: F,
) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let mut last = None;
    for attempt in 0..4u32 {
        if attempt > 0 && !base_delay.is_zero() {
            tokio::time::sleep(base_delay * 2u32.pow(attempt)).await;
        }
        match f().await {
            Ok(v) => return Ok(v),
            Err(e) => {
                let retry = is_retryable(&e);
                last = Some(e);
                if !retry {
                    break;
                }
            }
        }
    }
    Err(last.unwrap()).with_context(|| format!("{what}: tutti i tentativi falliti"))
}

async fn with_retry<T, F, Fut>(what: &str, f: F) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    with_retry_delay(what, std::time::Duration::from_secs(1), f).await
}

pub async fn get_branches(client: &reqwest::Client) -> Result<Branches> {
    with_retry("getGameBranches", || get_branches_once(client)).await
}

async fn get_branches_once(client: &reqwest::Client) -> Result<Branches> {
    let env: Envelope<BranchesData> = client
        .get(BRANCHES_URL)
        .query(&[("launcher_id", LAUNCHER_ID), ("game_ids[]", GAME_ID)])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let data = env.into_data("getGameBranches")?;
    let g = data
        .game_branches
        .into_iter()
        .next()
        .context("getGameBranches: gioco non trovato")?;
    Ok(Branches {
        main: g.main.context("getGameBranches: nessun ramo main")?,
        pre_download: g.pre_download,
    })
}

pub async fn get_build(client: &reqwest::Client, branch: &Branch) -> Result<Build> {
    with_retry("getBuild", || get_build_once(client, branch)).await
}

async fn get_build_once(client: &reqwest::Client, branch: &Branch) -> Result<Build> {
    let env: Envelope<Build> = client
        .get(BUILD_URL)
        .query(&[
            ("branch", branch.branch.as_str()),
            ("package_id", branch.package_id.as_str()),
            ("password", branch.password.as_str()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    env.into_data("getBuild")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn download_url_normalizes_slashes() {
        let dl = Download {
            url_prefix: "https://cdn.example.com/chunks/".into(),
            url_suffix: "?token=abc".into(),
            compression: 1,
            encryption: 0,
        };
        assert_eq!(dl.url("/c1"), "https://cdn.example.com/chunks/c1?token=abc");
        assert_eq!(dl.url("c1"), "https://cdn.example.com/chunks/c1?token=abc");
    }

    #[test]
    fn envelope_and_stats_deserialization() {
        let ok_json = r#"{"retcode":0,"message":"OK","data":{"compressed_size":"123","uncompressed_size":456,"file_count":"7"}}"#;
        let env: Envelope<Stats> = serde_json::from_str(ok_json).unwrap();
        let st = env.into_data("test").unwrap();
        assert_eq!(st.compressed_size, 123);
        assert_eq!(st.uncompressed_size, 456);
        assert_eq!(st.file_count, 7);

        let err_json = r#"{"retcode":-100,"message":"bad","data":null}"#;
        let env: Envelope<Stats> = serde_json::from_str(err_json).unwrap();
        assert!(env.into_data("test").is_err());

        let empty_json = r#"{"retcode":0,"message":"OK","data":null}"#;
        let env: Envelope<Stats> = serde_json::from_str(empty_json).unwrap();
        assert!(env.into_data("test").is_err());
    }

    #[tokio::test]
    async fn retry_succeeds_after_transient_failures() {
        let calls = AtomicUsize::new(0);
        let val = with_retry_delay("op", Duration::ZERO, || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if n < 2 {
                    bail!("transient {n}");
                }
                Ok(42)
            }
        })
        .await
        .unwrap();
        assert_eq!(val, 42);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn retry_stops_after_four_attempts() {
        let calls = AtomicUsize::new(0);
        let err = with_retry_delay::<(), _, _>("op", Duration::ZERO, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { bail!("boom") }
        })
        .await
        .unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert!(err.to_string().contains("op"));
    }

    #[test]
    fn retryable_http_status_classification() {
        use reqwest::StatusCode;
        assert!(!is_retryable_status(StatusCode::BAD_REQUEST));
        assert!(!is_retryable_status(StatusCode::FORBIDDEN));
        assert!(!is_retryable_status(StatusCode::NOT_FOUND));
        assert!(is_retryable_status(StatusCode::REQUEST_TIMEOUT));
        assert!(is_retryable_status(StatusCode::TOO_MANY_REQUESTS));
        assert!(is_retryable_status(StatusCode::INTERNAL_SERVER_ERROR));
        assert!(is_retryable_status(StatusCode::BAD_GATEWAY));
        assert!(is_retryable_status(StatusCode::SERVICE_UNAVAILABLE));
    }
}
