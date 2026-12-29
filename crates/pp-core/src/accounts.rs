//! Gestione di più account Petit Planet tramite la sezione
//! `[Software\\miHoYo\\PetitPlanet]` in `prefix_dir/pfx/user.reg`.
//!
//! La sezione `[Software\\miHoYoSDK]` (identificativo dispositivo) non viene mai toccata.

use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::{launch, paths, prefix};

const SECTION_HEADER: &str = r"[Software\\miHoYo\\PetitPlanet]";
const CURRENT_FILE: &str = "current";
const MAX_NAME_LEN: usize = 64;

fn accounts_dir() -> PathBuf {
    paths::data_dir().join("accounts")
}

fn user_reg_path(prefix_dir: &Path) -> PathBuf {
    prefix::pfx(prefix_dir).join("user.reg")
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > MAX_NAME_LEN
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | '.'))
    {
        bail!("nome account non valido: '{name}' (max {MAX_NAME_LEN} caratteri, senza '/', '\\', '.' o spazi ai bordi)");
    }
    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => bail!("nome account non valido: '{name}'"),
    }
}

fn account_file(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.reg"))
}

fn ensure_accounts_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("creazione cartella account {}", dir.display()))?;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    Ok(())
}

fn write_atomic_private(path: &Path, content: &[u8]) -> Result<()> {
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);
    std::fs::write(&tmp, content)
        .with_context(|| format!("scrittura temporanea di {}", path.display()))?;
    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    std::fs::rename(&tmp, path)
        .with_context(|| format!("salvataggio atomico di {}", path.display()))?;
    Ok(())
}

fn write_atomic_reg(reg_path: &Path, content: &str) -> Result<()> {
    let parent = reg_path
        .parent()
        .with_context(|| format!("percorso user.reg non valido: {}", reg_path.display()))?;
    let bak_tmp = parent.join("user.reg.pp-bak.tmp");
    let bak = parent.join("user.reg.pp-bak");
    if reg_path.is_file() {
        std::fs::copy(reg_path, &bak_tmp)
            .with_context(|| format!("creazione backup di {}", reg_path.display()))?;
        std::fs::rename(&bak_tmp, &bak)
            .with_context(|| format!("salvataggio backup {}", bak.display()))?;
    }

    let tmp = parent.join("user.reg.pp-tmp");
    std::fs::write(&tmp, content.as_bytes())
        .with_context(|| format!("scrittura temporanea di {}", reg_path.display()))?;
    if let Ok(meta) = std::fs::metadata(reg_path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, reg_path)
        .with_context(|| format!("aggiornamento atomico di {}", reg_path.display()))?;
    Ok(())
}

fn is_target_header(line_no_eol: &str) -> bool {
    if let Some(rest) = line_no_eol.strip_prefix(SECTION_HEADER) {
        rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t')
    } else {
        false
    }
}

/// Restituisce l'intervallo di byte `[start, end)` della sezione PetitPlanet
/// all'interno di `user.reg`, includendo il newline finale dell'ultima riga della sezione
/// ma escludendo la riga vuota separatrice successiva.
fn find_section_span(reg: &str) -> Option<(usize, usize)> {
    let bytes = reg.as_bytes();
    let mut pos = 0usize;
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    let mut in_continuation = false;

    while pos < bytes.len() {
        let line_start = pos;
        let nl_rel = bytes[pos..].iter().position(|&b| b == b'\n');
        let line_end = match nl_rel {
            Some(rel) => pos + rel + 1,
            None => bytes.len(),
        };
        let line = &reg[line_start..line_end];
        let line_no_eol = line.trim_end_matches(['\r', '\n']);

        if start.is_none() {
            if is_target_header(line_no_eol) {
                start = Some(line_start);
                end = line_end;
                in_continuation = line_no_eol.ends_with('\\');
            }
        } else {
            if !in_continuation && (line_no_eol.trim().is_empty() || line_no_eol.starts_with('[')) {
                break;
            }
            end = line_end;
            in_continuation = line_no_eol.ends_with('\\');
        }

        pos = line_end;
    }

    start.map(|s| (s, end))
}

fn normalize_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Estrae la sezione `[Software\\miHoYo\\PetitPlanet]` da `user.reg`, normalizzata con LF.
fn extract_section(reg: &str) -> Option<String> {
    let (start, end) = find_section_span(reg)?;
    let mut sec = normalize_lf(&reg[start..end]);
    if !sec.ends_with('\n') {
        sec.push('\n');
    }
    Some(sec)
}

/// Rimuove la sezione `[Software\\miHoYo\\PetitPlanet]` da `user.reg`,
/// preservando tutte le altre sezioni (inclusa `[Software\\miHoYoSDK]`) senza introdurre CRLF.
fn remove_section(reg: &str) -> String {
    let clean = normalize_lf(reg);
    let Some((start, mut end)) = find_section_span(&clean) else {
        return clean;
    };
    // Consuma una eventuale riga vuota subito dopo la sezione rimossa.
    if clean[end..].starts_with('\n') {
        end += 1;
    } else if start > 0 && clean[..start].ends_with("\n\n") && end == clean.len() {
        // Se la sezione era in fondo al file, evita di lasciare righe vuote extra.
        let mut out = clean[..start].trim_end_matches('\n').to_string();
        if !out.is_empty() {
            out.push('\n');
        }
        return out;
    }

    let mut out = String::with_capacity(clean.len() - (end - start));
    out.push_str(&clean[..start]);
    out.push_str(&clean[end..]);
    out
}

/// Sostituisce la sezione `[Software\\miHoYo\\PetitPlanet]` con `section_text`
/// (oppure la aggiunge in fondo se assente). Se `section_text` è vuota, rimuove la sezione.
fn replace_section(reg: &str, section_text: &str) -> String {
    let clean_sec = normalize_lf(section_text).trim().to_string();
    if clean_sec.is_empty() {
        return remove_section(reg);
    }
    let clean_reg = normalize_lf(reg);
    if let Some((start, end)) = find_section_span(&clean_reg) {
        let mut out = String::with_capacity(clean_reg.len() + clean_sec.len() + 4);
        out.push_str(&clean_reg[..start]);
        out.push_str(&clean_sec);
        out.push('\n');
        let rest = &clean_reg[end..];
        if !rest.is_empty() && !rest.starts_with('\n') {
            out.push('\n');
        }
        out.push_str(rest);
        out
    } else {
        let trimmed = clean_reg.trim_end_matches('\n');
        let mut out = String::with_capacity(trimmed.len() + clean_sec.len() + 4);
        if !trimmed.is_empty() {
            out.push_str(trimmed);
            out.push_str("\n\n");
        }
        out.push_str(&clean_sec);
        out.push('\n');
        out
    }
}

fn normalize_prefix_path(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| {
        let s = p.to_string_lossy();
        let trimmed = s.trim_end_matches('/');
        if trimmed.is_empty() {
            PathBuf::from("/")
        } else {
            PathBuf::from(trimmed)
        }
    })
}

fn wineserver_running_in(proc_dir: &Path, target_pfx: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(proc_dir) else {
        return false;
    };
    let target_norm = normalize_prefix_path(target_pfx);

    for entry in entries.flatten() {
        let fname = entry.file_name();
        if !fname.as_bytes().iter().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let pid_dir = entry.path();
        let Ok(comm) = std::fs::read_to_string(pid_dir.join("comm")) else {
            continue;
        };
        if comm.trim() != "wineserver" {
            continue;
        }

        // Se non riusciamo a leggere environ, per sicurezza consideriamo attivo il wineserver.
        let Ok(environ) = std::fs::read(pid_dir.join("environ")) else {
            return true;
        };
        let mut wineprefix: Option<PathBuf> = None;
        let mut home_env: Option<PathBuf> = None;
        for var in environ.split(|&b| b == 0) {
            if let Some(val) = var.strip_prefix(b"WINEPREFIX=") {
                if !val.is_empty() {
                    wineprefix = Some(PathBuf::from(std::ffi::OsStr::from_bytes(val)));
                }
            } else if let Some(val) = var.strip_prefix(b"HOME=") {
                if !val.is_empty() {
                    home_env = Some(PathBuf::from(std::ffi::OsStr::from_bytes(val)));
                }
            }
        }
        let proc_pfx = wineprefix.or_else(|| home_env.map(|h| h.join(".wine")));
        match proc_pfx {
            Some(p) => {
                if normalize_prefix_path(&p) == target_norm {
                    return true;
                }
            }
            None => {
                // Environ privo di WINEPREFIX e HOME (o non determinabile): conservativo.
                return true;
            }
        }
    }
    false
}

fn ensure_idle(prefix_dir: &Path) -> Result<()> {
    if launch::game_running() {
        bail!("impossibile cambiare account mentre Petit Planet è in esecuzione: chiudi prima il gioco");
    }
    let pfx = prefix::pfx(prefix_dir);
    if wineserver_running_in(Path::new("/proc"), &pfx) {
        bail!(
            "impossibile cambiare account mentre wineserver è ancora attivo per questo prefisso: attendi la chiusura di Wine"
        );
    }
    Ok(())
}

fn list_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let fname = entry.file_name();
        let Some(s) = fname.to_str() else { continue };
        let Some(name) = s.strip_suffix(".reg") else {
            continue;
        };
        if validate_name(name).is_ok() {
            names.push(name.to_string());
        }
    }
    names.sort();
    names
}

/// Elenca i nomi degli account salvati in `<data_dir>/accounts/`.
pub fn list() -> Vec<String> {
    list_in(&accounts_dir())
}

fn current_in(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(CURRENT_FILE)).ok()?;
    let name = text.trim();
    if validate_name(name).is_ok() {
        Some(name.to_string())
    } else {
        None
    }
}

/// Nome dell'account attualmente selezionato (se impostato).
pub fn current() -> Option<String> {
    current_in(&accounts_dir())
}

fn set_current_in(dir: &Path, name: &str) -> Result<()> {
    ensure_accounts_dir(dir)?;
    write_atomic_private(&dir.join(CURRENT_FILE), format!("{name}\n").as_bytes())
}

fn read_user_reg(prefix_dir: &Path) -> Result<String> {
    let path = user_reg_path(prefix_dir);
    std::fs::read_to_string(&path).with_context(|| {
        format!(
            "impossibile leggere {} (il prefisso Wine è inizializzato?)",
            path.display()
        )
    })
}

fn save_current_as_in(dir: &Path, prefix_dir: &Path, name: &str) -> Result<()> {
    validate_name(name)?;
    let reg = read_user_reg(prefix_dir)?;
    let section = extract_section(&reg)
        .context("nessun login trovato nel prefisso (sezione PetitPlanet assente in user.reg)")?;
    ensure_accounts_dir(dir)?;
    write_atomic_private(&account_file(dir, name), section.as_bytes())?;
    set_current_in(dir, name)?;
    tracing::info!(account = name, "account corrente salvato");
    Ok(())
}

/// Copia la sezione PetitPlanet attuale da `user.reg` come account `name`.
pub fn save_current_as(prefix_dir: &Path, name: &str) -> Result<()> {
    save_current_as_in(&accounts_dir(), prefix_dir, name)
}

fn save_active_if_any(dir: &Path, reg: &str) -> Result<()> {
    if let Some(cur) = current_in(dir) {
        if let Some(sec) = extract_section(reg) {
            ensure_accounts_dir(dir)?;
            write_atomic_private(&account_file(dir, &cur), sec.as_bytes())?;
        }
    }
    Ok(())
}

fn switch_to_in(dir: &Path, prefix_dir: &Path, name: &str) -> Result<()> {
    validate_name(name)?;
    let target_file = account_file(dir, name);
    if !target_file.is_file() {
        bail!("account '{name}' non trovato");
    }
    let reg = read_user_reg(prefix_dir)?;
    save_active_if_any(dir, &reg)?;

    let saved = std::fs::read_to_string(&target_file)
        .with_context(|| format!("lettura dell'account '{name}'"))?;
    let updated = replace_section(&reg, &saved);
    write_atomic_reg(&user_reg_path(prefix_dir), &updated)?;
    set_current_in(dir, name)?;
    tracing::info!(account = name, "cambio account completato");
    Ok(())
}

/// Salva la sezione attuale nell'account corrente (se presente), quindi carica
/// l'account `name` in `user.reg` con backup `user.reg.pp-bak` e scrittura atomica.
pub fn switch_to(prefix_dir: &Path, name: &str) -> Result<()> {
    validate_name(name)?;
    ensure_idle(prefix_dir)?;
    switch_to_in(&accounts_dir(), prefix_dir, name)
}

fn new_empty_in(dir: &Path, prefix_dir: &Path, name: &str) -> Result<()> {
    validate_name(name)?;
    let target_file = account_file(dir, name);
    if target_file.exists() {
        bail!("esiste già un account chiamato '{name}'");
    }
    let reg = read_user_reg(prefix_dir)?;
    save_active_if_any(dir, &reg)?;

    let updated = remove_section(&reg);
    write_atomic_reg(&user_reg_path(prefix_dir), &updated)?;
    ensure_accounts_dir(dir)?;
    write_atomic_private(&target_file, b"")?;
    set_current_in(dir, name)?;
    tracing::info!(account = name, "creato nuovo account vuoto");
    Ok(())
}

/// Salva l'account corrente (se presente), rimuove la sezione PetitPlanet da `user.reg`
/// (al prossimo avvio il gioco chiederà il login) e imposta `name` come account corrente.
pub fn new_empty(prefix_dir: &Path, name: &str) -> Result<()> {
    validate_name(name)?;
    ensure_idle(prefix_dir)?;
    new_empty_in(&accounts_dir(), prefix_dir, name)
}

fn remove_in(dir: &Path, name: &str) -> Result<()> {
    validate_name(name)?;
    let target = account_file(dir, name);
    if !target.is_file() {
        bail!("account '{name}' non trovato");
    }
    std::fs::remove_file(&target)
        .with_context(|| format!("rimozione dell'account '{name}'"))?;
    if current_in(dir).as_deref() == Some(name) {
        let _ = std::fs::remove_file(dir.join(CURRENT_FILE));
    }
    tracing::info!(account = name, "account rimosso");
    Ok(())
}

/// Rimuove un account salvato.
pub fn remove(name: &str) -> Result<()> {
    remove_in(&accounts_dir(), name)
}

fn rename_in(dir: &Path, old: &str, new: &str) -> Result<()> {
    validate_name(old)?;
    validate_name(new)?;
    let old_file = account_file(dir, old);
    if !old_file.is_file() {
        bail!("account '{old}' non trovato");
    }
    if old == new {
        return Ok(());
    }
    let new_file = account_file(dir, new);
    if new_file.exists() {
        bail!("esiste già un account chiamato '{new}'");
    }
    std::fs::rename(&old_file, &new_file)
        .with_context(|| format!("rinomina account '{old}' in '{new}'"))?;
    if current_in(dir).as_deref() == Some(old) {
        set_current_in(dir, new)?;
    }
    tracing::info!(old, new, "account rinominato");
    Ok(())
}

/// Rinomina un account salvato (aggiornando `current` se necessario).
pub fn rename(old: &str, new: &str) -> Result<()> {
    rename_in(&accounts_dir(), old, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_USER_REG: &str = r#"WINE REGISTRY Version 2
;; All keys relative to \\User\\S-1-5-21-0-0-0-1000

[Software\\miHoYoSDK] 1700000000
#time=1db000000000000
"MIHOYOSDK_DEVICE_ID"="synthetic-device-id-do-not-touch"

[Software\\miHoYo\\PetitPlanet] 1700000001
#time=1db000000000001
"GENERAL_DATA_h123"=hex:01,02,03,\
  04,05,06,\
  07,08
"MIHOYOSDK_ADL_PROD_OVERSEA_h999"=hex:aa,bb,cc

[Software\\Wine\\Direct3D] 1700000002
"renderer"="vulkan"
"#;

    const SAMPLE_USER_REG_NO_PP: &str = r#"WINE REGISTRY Version 2

[Software\\miHoYoSDK] 1700000000
"MIHOYOSDK_DEVICE_ID"="synthetic-device-id-do-not-touch"

[Software\\Wine\\Direct3D] 1700000002
"renderer"="vulkan"
"#;

    const ALT_SECTION: &str = r#"[Software\\miHoYo\\PetitPlanet] 1700000999
#time=1db000000000999
"GENERAL_DATA_h123"=hex:ff,ee,\
  dd,cc
"MIHOYOSDK_ADL_PROD_OVERSEA_h999"=hex:11,22
"#;

    #[test]
    fn validates_account_names() {
        for ok in ["main", "Account_2", "Alt EU-1", "a"] {
            assert!(validate_name(ok).is_ok(), "should accept {ok:?}");
        }
        let max_ok = "a".repeat(64);
        assert!(validate_name(&max_ok).is_ok());

        let too_long = "a".repeat(65);
        for bad in [
            "",
            " ",
            " lead",
            "trail ",
            ".",
            "..",
            ".hidden",
            "foo.reg",
            "a/b",
            "a\\b",
            "a\nb",
            "a\0b",
            &too_long,
        ] {
            assert!(validate_name(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn extract_section_handles_continuations_and_ignores_sdk() {
        let sec = extract_section(SAMPLE_USER_REG).unwrap();
        assert!(sec.starts_with(r"[Software\\miHoYo\\PetitPlanet] 1700000001"));
        assert!(sec.contains("04,05,06,\\"));
        assert!(sec.contains("07,08"));
        assert!(sec.contains("aa,bb,cc"));
        assert!(!sec.contains("miHoYoSDK"));
        assert!(!sec.contains("Direct3D"));
        assert!(!sec.contains('\r'));

        assert!(extract_section(SAMPLE_USER_REG_NO_PP).is_none());
    }

    #[test]
    fn replace_section_preserves_surrounding_sections_and_no_crlf() {
        let updated = replace_section(SAMPLE_USER_REG, ALT_SECTION);
        assert!(!updated.contains('\r'));
        assert!(updated.contains("synthetic-device-id-do-not-touch"));
        assert!(updated.contains(r#""renderer"="vulkan""#));
        assert!(updated.contains("1700000999"));
        assert!(updated.contains("dd,cc"));
        assert!(!updated.contains("aa,bb,cc"));

        // Verifica che la sezione SDK sia rimasta intatta prima della nostra sezione.
        let sdk_pos = updated.find(r"[Software\\miHoYoSDK]").unwrap();
        let pp_pos = updated.find(r"[Software\\miHoYo\\PetitPlanet]").unwrap();
        let d3d_pos = updated.find(r"[Software\\Wine\\Direct3D]").unwrap();
        assert!(sdk_pos < pp_pos && pp_pos < d3d_pos);
    }

    #[test]
    fn replace_section_appends_when_missing() {
        let updated = replace_section(SAMPLE_USER_REG_NO_PP, ALT_SECTION);
        assert!(!updated.contains('\r'));
        assert!(updated.contains("synthetic-device-id-do-not-touch"));
        assert!(updated.contains(r#""renderer"="vulkan""#));
        assert!(updated.contains("1700000999"));
        assert_eq!(extract_section(&updated).unwrap(), ALT_SECTION);
    }

    #[test]
    fn remove_section_deletes_only_petit_planet_and_handles_missing() {
        let removed = remove_section(SAMPLE_USER_REG);
        assert!(!removed.contains('\r'));
        assert!(removed.contains("synthetic-device-id-do-not-touch"));
        assert!(removed.contains(r#""renderer"="vulkan""#));
        assert!(extract_section(&removed).is_none());

        // Rimozione su file senza sezione è una no-op pulita.
        assert_eq!(remove_section(SAMPLE_USER_REG_NO_PP), SAMPLE_USER_REG_NO_PP);
    }

    #[test]
    fn handles_crlf_input_without_emitting_crlf() {
        let crlf_reg = SAMPLE_USER_REG.replace('\n', "\r\n");
        let crlf_alt = ALT_SECTION.replace('\n', "\r\n");
        let updated = replace_section(&crlf_reg, &crlf_alt);
        assert!(!updated.contains('\r'));
        assert!(updated.contains("synthetic-device-id-do-not-touch"));
        assert!(updated.contains("1700000999"));
    }

    #[test]
    fn section_without_blank_line_before_next_section() {
        let compact = "[Software\\\\miHoYoSDK] 1\n\"ID\"=\"keep\"\n\n[Software\\\\miHoYo\\\\PetitPlanet] 2\n\"A\"=\"1\"\n[Software\\\\Wine\\\\Direct3D] 3\n\"renderer\"=\"vulkan\"\n";
        let sec = extract_section(compact).unwrap();
        assert_eq!(sec, "[Software\\\\miHoYo\\\\PetitPlanet] 2\n\"A\"=\"1\"\n");

        let replaced = replace_section(compact, ALT_SECTION);
        assert!(replaced.contains("\"ID\"=\"keep\""));
        assert!(replaced.contains("[Software\\\\Wine\\\\Direct3D] 3"));
        assert!(replaced.contains("1700000999"));
        assert!(!replaced.contains("\"A\"=\"1\""));
    }

    #[test]
    fn full_account_lifecycle_save_switch_new_rename_remove() {
        let dir = tempfile::tempdir().unwrap();
        let acc_dir = dir.path().join("accounts");
        let prefix_dir = dir.path().join("prefix");
        let pfx_dir = prefix::pfx(&prefix_dir);
        std::fs::create_dir_all(&pfx_dir).unwrap();
        std::fs::write(pfx_dir.join("user.reg"), SAMPLE_USER_REG).unwrap();

        // 1) Salva account iniziale "main"
        save_current_as_in(&acc_dir, &prefix_dir, "main").unwrap();
        assert_eq!(list_in(&acc_dir), vec!["main"]);
        assert_eq!(current_in(&acc_dir), Some("main".into()));

        // 2) Crea nuovo account vuoto "alt": salva main, svuota la sezione, fa backup
        new_empty_in(&acc_dir, &prefix_dir, "alt").unwrap();
        assert_eq!(list_in(&acc_dir), vec!["alt", "main"]);
        assert_eq!(current_in(&acc_dir), Some("alt".into()));
        assert!(pfx_dir.join("user.reg.pp-bak").is_file());
        let after_new = std::fs::read_to_string(pfx_dir.join("user.reg")).unwrap();
        assert!(extract_section(&after_new).is_none());
        assert!(after_new.contains("synthetic-device-id-do-not-touch"));

        // Simula login sul nuovo account "alt" scrivendo ALT_SECTION in user.reg
        let logged_in_alt = replace_section(&after_new, ALT_SECTION);
        std::fs::write(pfx_dir.join("user.reg"), &logged_in_alt).unwrap();

        // 3) Torna a "main": salva "alt" e ripristina "main"
        switch_to_in(&acc_dir, &prefix_dir, "main").unwrap();
        assert_eq!(current_in(&acc_dir), Some("main".into()));
        let reg_main = std::fs::read_to_string(pfx_dir.join("user.reg")).unwrap();
        assert!(reg_main.contains("aa,bb,cc"));
        assert!(reg_main.contains("synthetic-device-id-do-not-touch"));

        // Verifica che "alt" sia stato salvato prima dello switch
        let saved_alt = std::fs::read_to_string(acc_dir.join("alt.reg")).unwrap();
        assert!(saved_alt.contains("1700000999"));

        // 4) Rinomina "main" -> "principale" (aggiorna current)
        rename_in(&acc_dir, "main", "principale").unwrap();
        assert_eq!(current_in(&acc_dir), Some("principale".into()));
        assert_eq!(list_in(&acc_dir), vec!["alt", "principale"]);

        // 5) Passa ad "alt" e poi rimuovi "principale"
        switch_to_in(&acc_dir, &prefix_dir, "alt").unwrap();
        let reg_alt = std::fs::read_to_string(pfx_dir.join("user.reg")).unwrap();
        assert!(reg_alt.contains("1700000999"));
        remove_in(&acc_dir, "principale").unwrap();
        assert_eq!(list_in(&acc_dir), vec!["alt"]);
        assert_eq!(current_in(&acc_dir), Some("alt".into()));

        // Rimuovere l'account corrente azzera current
        remove_in(&acc_dir, "alt").unwrap();
        assert!(list_in(&acc_dir).is_empty());
        assert_eq!(current_in(&acc_dir), None);
    }

    #[test]
    fn wineserver_detection_in_fake_proc() {
        let dir = tempfile::tempdir().unwrap();
        let proc_dir = dir.path().join("proc");
        let target_pfx = dir.path().join("prefix/pfx");
        let other_pfx = dir.path().join("other/pfx");
        std::fs::create_dir_all(&target_pfx).unwrap();
        std::fs::create_dir_all(&other_pfx).unwrap();
        std::fs::create_dir_all(&proc_dir).unwrap();

        // Nessun processo -> false
        assert!(!wineserver_running_in(&proc_dir, &target_pfx));

        // wineserver su un altro prefisso -> false
        let p1 = proc_dir.join("1001");
        std::fs::create_dir_all(&p1).unwrap();
        std::fs::write(p1.join("comm"), "wineserver\n").unwrap();
        std::fs::write(
            p1.join("environ"),
            format!("FOO=1\0WINEPREFIX={}\0", other_pfx.display()).as_bytes(),
        )
        .unwrap();
        assert!(!wineserver_running_in(&proc_dir, &target_pfx));

        // Altro processo sullo stesso prefisso -> false
        let p2 = proc_dir.join("1002");
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::write(p2.join("comm"), "bash\n").unwrap();
        std::fs::write(
            p2.join("environ"),
            format!("WINEPREFIX={}\0", target_pfx.display()).as_bytes(),
        )
        .unwrap();
        assert!(!wineserver_running_in(&proc_dir, &target_pfx));

        // wineserver sullo stesso prefisso -> true
        let p3 = proc_dir.join("1003");
        std::fs::create_dir_all(&p3).unwrap();
        std::fs::write(p3.join("comm"), "wineserver\n").unwrap();
        std::fs::write(
            p3.join("environ"),
            format!("WINEPREFIX={}/\0", target_pfx.display()).as_bytes(),
        )
        .unwrap();
        assert!(wineserver_running_in(&proc_dir, &target_pfx));

        // Rimuovi p3, aggiungi wineserver senza environ leggibile -> true (conservativo)
        std::fs::remove_dir_all(&p3).unwrap();
        let p4 = proc_dir.join("1004");
        std::fs::create_dir_all(&p4).unwrap();
        std::fs::write(p4.join("comm"), "wineserver\n").unwrap();
        assert!(wineserver_running_in(&proc_dir, &target_pfx));
    }
}
