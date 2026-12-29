//! Preparazione dei componenti che servono per giocare: umu-run, Proton e,
//! sulle GPU Intel Gen9, il driver patchato. Usata dalla procedura guidata e
//! dal pulsante Gioca quando manca qualcosa.

use anyhow::{Context, Result};
use pp_core::components::{self, RunnerFamily};
use pp_core::config::Config;
use pp_core::sophon::{Progress, ProgressTx};
use pp_core::{api, intel_fix, runner, umu};

use crate::i18n::{tr, trf};

/// Cosa manca, in ordine di installazione.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Umu,
    Proton,
    IntelDriver,
}

impl Missing {
    pub fn label(self) -> &'static str {
        match self {
            Missing::Umu => "umu-run",
            Missing::Proton => "Proton (dwproton)",
            Missing::IntelDriver => tr("Driver Intel patchato"),
        }
    }
}

pub fn missing(cfg: &Config) -> Vec<Missing> {
    let mut v = Vec::new();
    if runner::umu_run().is_err() {
        v.push(Missing::Umu);
    }
    if runner::resolve(cfg.proton.as_deref()).is_err() {
        v.push(Missing::Proton);
    }
    if intel_fix::active(cfg) && !intel_fix::is_installed() {
        v.push(Missing::IntelDriver);
    }
    v
}

fn stage(tx: &ProgressTx, s: String) {
    let _ = tx.send(Progress::Stage(s));
}

/// Installa una parte mancante.
pub async fn install(client: &pp_core::reqwest::Client, what: Missing, tx: ProgressTx) -> Result<()> {
    match what {
        Missing::Umu => {
            stage(&tx, trf("Download di {}…", &["umu-run"]));
            umu::install(client, Some(tx)).await.context("umu-run")?;
        }
        Missing::Proton => {
            stage(&tx, tr("Cerco la versione consigliata di Proton…").into());
            let list = components::list_remote(client, RunnerFamily::DwProton, 8).await?;
            let rec = components::recommended(&list);
            let pick = list
                .iter()
                .find(|r| rec.contains(&r.name))
                .or_else(|| list.first())
                .cloned()
                .context("nessuna versione di dwproton disponibile")?;
            stage(&tx, trf("Download di {}…", &[&pick.name]));
            components::install(client, &pick, Some(tx)).await?;
        }
        Missing::IntelDriver => {
            stage(&tx, trf("Download di {}…", &[tr("Driver Intel patchato")]));
            intel_fix::download_and_install(client, Some(tx)).await?;
        }
    }
    Ok(())
}

/// Installa tutto ciò che manca. Il driver Intel, se non disponibile, non
/// blocca il resto: l'errore torna in fondo.
pub async fn ensure(cfg: &Config, tx: ProgressTx) -> Result<()> {
    let client = api::http_client()?;
    let mut driver_err = None;
    for m in missing(cfg) {
        match install(&client, m, tx.clone()).await {
            Err(e) if m == Missing::IntelDriver => driver_err = Some(e),
            r => r?,
        }
    }
    match driver_err {
        Some(e) => Err(e.context(tr("Driver Intel patchato non installato"))),
        None => Ok(()),
    }
}
