//! Libreria del launcher di Petit Planet: nessuna dipendenza dalla GUI.

pub mod accounts;
pub mod api;
pub mod components;
pub mod config;
pub mod diagnostics;
pub mod gen9_ids;
pub mod gpu;
pub mod host_env;
pub mod intel_fix;
pub mod launch;
pub mod logging;
pub mod paths;
pub mod prefix;
pub mod runner;
pub mod sophon;
pub mod stats;
pub mod umu;
pub mod visuals;

pub use reqwest;

/// ID del gioco su HoYoPlay (versione globale).
pub const GAME_ID: &str = "viiywh5G2H";
/// ID del launcher HoYoPlay globale.
pub const LAUNCHER_ID: &str = "VYTpXlbWo8";
/// Nome dell'eseguibile del gioco.
pub const GAME_EXE: &str = "PetitPlanet.exe";
