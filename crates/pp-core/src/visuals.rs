//! Grafica ufficiale del gioco (sfondo, logo, icona) presa dalle API di
//! HoYoPlay a runtime e salvata in cache. Niente di questo è nel repository.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::{paths, GAME_ID, LAUNCHER_ID};

const BASIC_INFO_URL: &str = "https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getAllGameBasicInfo";
const GAMES_URL: &str = "https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getGames";

/// Grafica ufficiale disponibile in cache.
#[derive(Debug, Clone, Default)]
pub struct Visuals {
    /// Sfondo statico dell'evento attuale (fotogramma del video).
    pub background: Option<PathBuf>,
    /// Sfondo animato (webm VP9, in loop).
    pub video: Option<PathBuf>,
    /// Livello trasparente con logo e slogan, nella lingua scelta.
    pub theme: Option<PathBuf>,
    pub logo: Option<PathBuf>,
    pub icon: Option<PathBuf>,
}

/// Codice lingua delle API di HoYoPlay a partire da quello del launcher.
pub fn api_language(lang: &str) -> &'static str {
    match lang {
        "it" => "it-it",
        _ => "en-us",
    }
}

#[derive(Deserialize)]
struct Env<T> {
    retcode: i64,
    data: Option<T>,
}

#[derive(Deserialize)]
struct Url {
    url: String,
}

#[derive(Deserialize)]
struct BasicInfo {
    game_info_list: Vec<BasicGame>,
}

#[derive(Deserialize)]
struct BasicGame {
    #[serde(default)]
    backgrounds: Vec<BgEntry>,
}

#[derive(Deserialize)]
struct BgEntry {
    background: Url,
    video: Option<Url>,
    theme: Option<Url>,
}

#[derive(Deserialize)]
struct Games {
    games: Vec<Game>,
}

#[derive(Deserialize)]
struct Game {
    id: String,
    display: Display,
}

#[derive(Deserialize)]
struct Display {
    background: Option<Url>,
    logo: Option<Url>,
    icon: Option<Url>,
}

const MARKERS: [&str; 5] = ["background.txt", "video.txt", "theme.txt", "logo.txt", "icon.txt"];

fn cache_dir() -> PathBuf {
    paths::cache_dir().join("visuals")
}

fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let seg = path.rsplit('/').next().unwrap_or("");
    let clean: String = seg
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
        .collect();
    let clean = clean.trim_start_matches('.');
    if clean.is_empty() {
        let digest = crate::sophon::manifest::md5_hex(url.as_bytes());
        format!("img-{}", &digest[..16])
    } else if MARKERS.contains(&clean) {
        format!("img-{clean}")
    } else {
        clean.to_string()
    }
}

fn is_single_normal_component(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None))
}

async fn download(client: &reqwest::Client, url: &str) -> Result<PathBuf> {
    let dir = cache_dir();
    tokio::fs::create_dir_all(&dir).await?;
    let path = dir.join(file_name(url));
    if path.is_file() {
        return Ok(path);
    }
    let bytes = client.get(url).send().await?.error_for_status()?.bytes().await?;
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".part");
    let tmp = PathBuf::from(tmp_os);
    tokio::fs::write(&tmp, &bytes).await?;
    tokio::fs::rename(&tmp, &path).await?;
    Ok(path)
}

fn cached_in(dir: &Path) -> Visuals {
    let read = |marker: &str| -> Option<PathBuf> {
        let text = std::fs::read_to_string(dir.join(marker)).ok()?;
        let name = text.trim();
        if !is_single_normal_component(name) {
            return None;
        }
        let p = dir.join(name);
        p.is_file().then_some(p)
    };
    Visuals {
        background: read("background.txt"),
        video: read("video.txt"),
        theme: read("theme.txt"),
        logo: read("logo.txt"),
        icon: read("icon.txt"),
    }
}

/// Grafica già in cache, senza rete: per mostrare subito qualcosa all'avvio.
pub fn cached() -> Visuals {
    cached_in(&cache_dir())
}

/// Scarica (se serve) la grafica attuale e ricorda quali file usare.
pub async fn fetch(client: &reqwest::Client, language: &str) -> Result<Visuals> {
    fetch_opts(client, language, true).await
}

/// Come `fetch`, ma il video (circa 15 MB) si può saltare: serve al primo
/// avvio per avere subito le immagini prima di aprire la finestra.
pub async fn fetch_opts(client: &reqwest::Client, language: &str, with_video: bool) -> Result<Visuals> {
    let lang = [("launcher_id", LAUNCHER_ID), ("language", api_language(language))];
    let basic: Env<BasicInfo> = client
        .get(BASIC_INFO_URL)
        .query(&lang)
        .query(&[("game_id", GAME_ID)])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let games: Env<Games> = client.get(GAMES_URL).query(&lang).send().await?.error_for_status()?.json().await?;
    if basic.retcode != 0 || games.retcode != 0 {
        anyhow::bail!("API grafica: retcode {}/{}", basic.retcode, games.retcode);
    }
    let display = games
        .data
        .context("getGames vuoto")?
        .games
        .into_iter()
        .find(|g| g.id == GAME_ID)
        .map(|g| g.display);

    let event = basic
        .data
        .and_then(|d| d.game_info_list.into_iter().next())
        .and_then(|g| g.backgrounds.into_iter().next());
    let fallback_url = display.as_ref().and_then(|d| d.background.as_ref().map(|u| u.url.clone()));
    let bg_url = event.as_ref().map(|b| b.background.url.clone()).or(fallback_url);
    let video_url = event
        .as_ref()
        .and_then(|b| b.video.as_ref().map(|u| u.url.clone()))
        .filter(|_| with_video);
    let theme_url = event.as_ref().and_then(|b| b.theme.as_ref().map(|u| u.url.clone()));
    let logo_url = display.as_ref().and_then(|d| d.logo.as_ref().map(|u| u.url.clone()));
    let icon_url = display.as_ref().and_then(|d| d.icon.as_ref().map(|u| u.url.clone()));

    let mut v = Visuals::default();
    for (url, slot, marker) in [
        (bg_url, &mut v.background, "background.txt"),
        (video_url, &mut v.video, "video.txt"),
        (theme_url, &mut v.theme, "theme.txt"),
        (logo_url, &mut v.logo, "logo.txt"),
        (icon_url, &mut v.icon, "icon.txt"),
    ] {
        if let Some(url) = url.filter(|u| !u.is_empty()) {
            if let Ok(p) = download(client, &url).await {
                if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                    let marker_path = cache_dir().join(marker);
                    let marker_tmp = marker_path.with_extension("txt.tmp");
                    if tokio::fs::write(&marker_tmp, fname).await.is_ok() {
                        let _ = tokio::fs::rename(&marker_tmp, &marker_path).await;
                    }
                }
                *slot = Some(p);
            }
        }
    }
    Ok(v)
}

const CONTENT_URL: &str = "https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getGameContent";

/// Una notizia ufficiale del launcher (annunci, eventi, info).
#[derive(Debug, Clone, Deserialize)]
pub struct NewsPost {
    #[serde(rename = "type", default)]
    pub kind: String,
    pub title: String,
    pub link: String,
    #[serde(default)]
    pub date: String,
}

impl NewsPost {
    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "POST_TYPE_ANNOUNCE" => "announce",
            "POST_TYPE_ACTIVITY" => "event",
            "POST_TYPE_INFO" => "info",
            _ => "news",
        }
    }
}

#[derive(Deserialize)]
struct ContentData {
    content: Content,
}

#[derive(Deserialize)]
struct Content {
    #[serde(default)]
    posts: Vec<NewsPost>,
}

/// Notizie ufficiali di Petit Planet nella lingua indicata (al massimo `limit`).
pub async fn fetch_news(client: &reqwest::Client, language: &str, limit: usize) -> Result<Vec<NewsPost>> {
    let env: Env<ContentData> = client
        .get(CONTENT_URL)
        .query(&[("launcher_id", LAUNCHER_ID), ("game_id", GAME_ID), ("language", api_language(language))])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if env.retcode != 0 {
        anyhow::bail!("getGameContent: retcode {}", env.retcode);
    }
    let mut posts = env.data.context("getGameContent vuoto")?.content.posts;
    posts.retain(|p| !p.title.trim().is_empty() && p.link.starts_with("https://"));
    posts.truncate(limit);
    Ok(posts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_sanitizes_queries_and_traversal() {
        assert_eq!(file_name("https://cdn.example.com/a/bg.png"), "bg.png");
        assert_eq!(
            file_name("https://cdn.example.com/a/bg.png?x-oss-process=image/resize&sig=1#top"),
            "bg.png"
        );
        assert_eq!(file_name("https://cdn.example.com/.hidden.webp"), "hidden.webp");

        // Dangerous or empty segments must produce a safe, non-empty single filename.
        for bad in [
            "https://cdn.example.com/..",
            "https://cdn.example.com/.",
            "https://cdn.example.com/...",
            "https://cdn.example.com/dir/",
            "https://cdn.example.com/???",
            "",
        ] {
            let out = file_name(bad);
            assert!(is_single_normal_component(&out), "unsafe file_name for {bad:?}: {out:?}");
            assert!(!out.starts_with('.'));
        }

        // Cannot overwrite marker files.
        assert_ne!(file_name("https://cdn.example.com/background.txt"), "background.txt");
    }

    #[test]
    fn cached_in_validates_markers_against_traversal() {
        let outer = tempfile::tempdir().unwrap();
        let cache = outer.path().join("visuals");
        std::fs::create_dir_all(&cache).unwrap();

        let outside = outer.path().join("secret.txt");
        std::fs::write(&outside, b"nope").unwrap();
        std::fs::write(cache.join("hero.png"), b"png").unwrap();

        // Valid marker.
        std::fs::write(cache.join("background.txt"), "hero.png\n").unwrap();
        // Relative traversal marker.
        std::fs::write(cache.join("logo.txt"), "../secret.txt\n").unwrap();
        // Absolute path marker.
        std::fs::write(cache.join("icon.txt"), outside.display().to_string()).unwrap();

        let v = cached_in(&cache);
        assert_eq!(v.background, Some(cache.join("hero.png")));
        assert_eq!(v.logo, None);
        assert_eq!(v.icon, None);

        // Missing target file returns None.
        std::fs::write(cache.join("background.txt"), "deleted.png").unwrap();
        assert_eq!(cached_in(&cache).background, None);
    }
}
