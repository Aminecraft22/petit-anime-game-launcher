//! Configurazione salvata in `~/.config/petit-anime-game-launcher/config.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths;

/// Modalità dell'opzione "Fix OLD Intel Integrated Graphics".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IntelFixMode {
    /// Attiva solo se viene rilevata una GPU Intel Gen9.
    #[default]
    Auto,
    On,
    Off,
}

/// Sfondo della finestra principale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundMode {
    /// Video ufficiale dell'evento attuale, in loop.
    #[default]
    Animated,
    /// Immagine ufficiale dell'evento attuale ("classic" dalle versioni vecchie).
    #[serde(alias = "classic")]
    Static,
    /// Immagine scelta dall'utente.
    Custom,
}

/// Cosa fa il launcher quando parte il gioco.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AfterLaunch {
    /// Resta aperto.
    Stay,
    /// Si nasconde e riappare quando il gioco si chiude.
    #[default]
    Hide,
    /// Si chiude (tempo di gioco e controllo dei GPU hang non vengono registrati).
    Close,
}

/// Lingua predefinita: italiano se il sistema è in italiano, altrimenti inglese.
pub fn system_language() -> String {
    let lang = std::env::var("LC_ALL")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var("LC_MESSAGES").ok().filter(|v| !v.is_empty()))
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default();
    if lang.starts_with("it") { "it".into() } else { "en".into() }
}

/// Quali correzioni del driver patchato applicare.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct IntelFixOptions {
    /// `PP_NO_STENCIL_PMA=1`: niente STC PMA optimization. È la correzione:
    /// provato il 15/12/2026, con la PMA attiva il GPU hang si ripresenta.
    pub no_stencil_pma: bool,
    /// `PP_STENCIL_STALL=1`: stall prima dei disegni con lo stencil (non necessario).
    pub stencil_stall: bool,
    /// `PP_DRAW_STALL=1`: stall prima di ogni disegno (molto lento, solo diagnosi).
    pub draw_stall: bool,
    /// `dxvk.enableGraphicsPipelineLibrary = False`.
    pub dxvk_disable_gpl: bool,
}

impl Default for IntelFixOptions {
    fn default() -> Self {
        Self {
            no_stencil_pma: true,
            stencil_stall: false,
            draw_stall: false,
            dxvk_disable_gpl: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Lingua del launcher: "it" o "en".
    pub language: String,
    pub background: BackgroundMode,
    /// Immagine per `BackgroundMode::Custom`.
    pub custom_background: Option<PathBuf>,
    pub game_dir: PathBuf,
    pub prefix_dir: PathBuf,
    /// Cartella di Proton da usare; vuota = scelta automatica.
    pub proton: Option<PathBuf>,
    /// Lingue voce da installare (zh-cn, en-us, ja-jp, ko-kr).
    pub voice_languages: Vec<String>,
    pub intel_fix: IntelFixMode,
    pub intel_fix_options: IntelFixOptions,
    /// Argomenti extra per PetitPlanet.exe.
    pub game_args: Vec<String>,
    /// Comando di avvio: `%command%` viene sostituito dal comando del gioco
    /// (es. `gamescope -f -- %command%`). Vuoto = solo il gioco.
    pub launch_command: String,
    pub after_launch: AfterLaunch,
    /// Variabili d'ambiente extra.
    pub env: BTreeMap<String, String>,
    pub gamemode: bool,
    pub mangohud: bool,
    /// Avvia il gioco dentro gamescope a schermo intero.
    pub gamescope: bool,
    /// Driver Wayland nativo di Wine (`PROTON_ENABLE_WAYLAND=1`).
    pub wayland: bool,
    /// Abilita AMD FSR a schermo intero (`WINE_FULLSCREEN_FSR=1`).
    /// Richiede un Proton che supporti FSR (GE-Proton / dwproton) e una
    /// risoluzione di gioco inferiore a quella dello schermo.
    pub fsr: bool,
    /// Nitidezza FSR (`WINE_FULLSCREEN_FSR_STRENGTH`, valori 0–5, predefinito 2;
    /// 0 = massima nitidezza, 5 = minima). Richiede un Proton con supporto FSR
    /// (GE-Proton / dwproton) e una risoluzione di gioco inferiore allo schermo.
    pub fsr_strength: u8,
    /// Procedura guidata iniziale già completata.
    /// Predefinito `false` per nuove installazioni; se un file di configurazione
    /// esistente non contiene questo campo, al caricamento viene impostato a `true`.
    pub first_run_done: bool,
    /// Mostra solo le versioni di Proton consigliate nella lista dei runner.
    pub recommended_only: bool,
    /// Download paralleli dei chunk.
    pub download_threads: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: system_language(),
            background: BackgroundMode::Animated,
            custom_background: None,
            game_dir: paths::default_game_dir(),
            prefix_dir: paths::default_prefix_dir(),
            proton: None,
            voice_languages: vec!["en-us".into()],
            intel_fix: IntelFixMode::Auto,
            intel_fix_options: IntelFixOptions::default(),
            game_args: Vec::new(),
            launch_command: "%command%".into(),
            after_launch: AfterLaunch::Hide,
            env: BTreeMap::new(),
            gamemode: false,
            mangohud: false,
            gamescope: false,
            wayland: false,
            fsr: false,
            fsr_strength: 2,
            first_run_done: false,
            recommended_only: true,
            download_threads: 8,
        }
    }
}

impl Config {
    fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("lettura di {}", path.display()))?;
        let raw: toml::Table = toml::from_str(&text)
            .with_context(|| format!("config non valida: {}", path.display()))?;
        let has_first_run_done = raw.contains_key("first_run_done");
        let mut cfg: Self = toml::from_str(&text)
            .with_context(|| format!("config non valida: {}", path.display()))?;
        if !has_first_run_done {
            cfg.first_run_done = true;
        }
        Ok(cfg)
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&paths::config_file())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&paths::config_file())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn old_classic_background_becomes_static() {
        let cfg: super::Config = toml::from_str("background = \"classic\"").unwrap();
        assert_eq!(cfg.background, super::BackgroundMode::Static);
    }

    use super::*;

    #[test]
    fn old_minimal_config_loads_with_defaults() {
        let old_toml = r#"
game_dir = "/games/pp"
prefix_dir = "/games/pfx"
legacy_removed_field = true
"#;
        let cfg: Config = toml::from_str(old_toml).unwrap();
        let def = Config::default();
        assert_eq!(cfg.game_dir, PathBuf::from("/games/pp"));
        assert_eq!(cfg.prefix_dir, PathBuf::from("/games/pfx"));
        assert_eq!(cfg.proton, None);
        assert_eq!(cfg.voice_languages, def.voice_languages);
        assert_eq!(cfg.intel_fix, IntelFixMode::Auto);
        assert!(cfg.intel_fix_options.no_stencil_pma);
        assert!(!cfg.intel_fix_options.stencil_stall);
        assert!(!cfg.intel_fix_options.draw_stall);
        assert!(!cfg.intel_fix_options.dxvk_disable_gpl);
        assert!(cfg.game_args.is_empty());
        assert!(cfg.env.is_empty());
        assert!(!cfg.gamemode);
        assert!(!cfg.mangohud);
        assert_eq!(cfg.download_threads, 8);
    }

    #[test]
    fn empty_and_partial_intel_fix_options_keep_defaults() {
        let empty: Config = toml::from_str("").unwrap();
        assert!(empty.intel_fix_options.no_stencil_pma);
        assert_eq!(empty.download_threads, 8);

        let partial = r#"
intel_fix = "on"
[intel_fix_options]
dxvk_disable_gpl = true
"#;
        let cfg: Config = toml::from_str(partial).unwrap();
        assert_eq!(cfg.intel_fix, IntelFixMode::On);
        assert!(cfg.intel_fix_options.no_stencil_pma);
        assert!(cfg.intel_fix_options.dxvk_disable_gpl);
        assert!(!cfg.intel_fix_options.stencil_stall);
    }

    #[test]
    fn save_and_load_roundtrip_and_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/config.toml");

        // Missing file returns default.
        let missing = Config::load_from(&path).unwrap();
        assert_eq!(missing.download_threads, 8);

        let mut cfg = Config::default();
        cfg.game_dir = PathBuf::from("/tmp/game");
        cfg.proton = Some(PathBuf::from("/tmp/dwproton"));
        cfg.voice_languages = vec!["en-us".into(), "ja-jp".into()];
        cfg.intel_fix = IntelFixMode::Off;
        cfg.intel_fix_options.no_stencil_pma = false;
        cfg.intel_fix_options.draw_stall = true;
        cfg.game_args = vec!["-popupwindow".into()];
        cfg.env.insert("FOO".into(), "BAR".into());
        cfg.gamemode = true;
        cfg.mangohud = true;
        cfg.download_threads = 4;

        cfg.save_to(&path).unwrap();
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.game_dir, cfg.game_dir);
        assert_eq!(loaded.proton, cfg.proton);
        assert_eq!(loaded.voice_languages, cfg.voice_languages);
        assert_eq!(loaded.intel_fix, IntelFixMode::Off);
        assert!(!loaded.intel_fix_options.no_stencil_pma);
        assert!(loaded.intel_fix_options.draw_stall);
        assert_eq!(loaded.game_args, cfg.game_args);
        assert_eq!(loaded.env, cfg.env);
        assert!(loaded.gamemode);
        assert!(loaded.mangohud);
        assert_eq!(loaded.download_threads, 4);

        // Invalid TOML returns error.
        std::fs::write(&path, "not valid = [toml").unwrap();
        assert!(Config::load_from(&path).is_err());
    }

    #[test]
    fn first_run_done_migration_and_new_option_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");

        // File inesistente: nuova installazione -> first_run_done = false.
        let fresh = Config::load_from(&path).unwrap();
        assert!(!fresh.first_run_done);
        assert!(!fresh.fsr);
        assert_eq!(fresh.fsr_strength, 2);
        assert!(fresh.recommended_only);

        // File esistente senza il campo first_run_done -> utente esistente -> true.
        std::fs::write(&path, "game_dir = \"/games/pp\"\n").unwrap();
        let migrated = Config::load_from(&path).unwrap();
        assert!(migrated.first_run_done);
        assert!(migrated.recommended_only);
        assert_eq!(migrated.fsr_strength, 2);

        // File esistente con first_run_done = false esplicito -> resta false.
        // `borderless` è un'opzione rimossa: le vecchie configurazioni devono ancora caricarsi.
        std::fs::write(&path, "first_run_done = false\nborderless = true\nfsr = true\nfsr_strength = 4\nrecommended_only = false\n").unwrap();
        let explicit = Config::load_from(&path).unwrap();
        assert!(!explicit.first_run_done);
        assert!(explicit.fsr);
        assert_eq!(explicit.fsr_strength, 4);
        assert!(!explicit.recommended_only);
    }
}
