//! Ambiente dei programmi esterni (umu-run, xdg-open…) quando il launcher gira
//! da un'AppImage: le variabili che puntano dentro `$APPDIR` servono solo alla
//! nostra interfaccia e nel gioco farebbero caricare le librerie sbagliate.

use std::ffi::OsString;

/// Variabili create dall'AppImage stessa.
const APPIMAGE_VARS: [&str; 4] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD"];

fn clean(vars: impl Iterator<Item = (OsString, OsString)>, appdir: &str) -> Vec<(OsString, Option<OsString>)> {
    let appdir = appdir.trim_end_matches('/');
    if appdir.is_empty() {
        return Vec::new();
    }
    let inside = |p: &str| p == appdir || p.strip_prefix(appdir).is_some_and(|r| r.starts_with('/'));
    vars.filter_map(|(k, v)| {
        if APPIMAGE_VARS.iter().any(|n| k == *n) {
            return Some((k, None));
        }
        let text = v.to_str()?;
        if !text.split(':').any(inside) {
            return None;
        }
        let kept: Vec<&str> = text.split(':').filter(|p| !p.is_empty() && !inside(p)).collect();
        Some((k, (!kept.is_empty()).then(|| kept.join(":").into())))
    })
    .collect()
}

/// Toglie da `cmd` l'ambiente dell'AppImage. Fuori da un'AppImage non fa nulla.
/// Va chiamata prima di impostare le variabili proprie del comando.
pub fn apply(cmd: &mut std::process::Command) {
    let Ok(appdir) = std::env::var("APPDIR") else { return };
    for (k, v) in clean(std::env::vars_os(), &appdir) {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_appimage_paths() {
        let vars = [
            ("APPDIR", "/tmp/.mount_x"),
            ("GTK_PATH", "/tmp/.mount_x/usr/lib/gtk-4.0"),
            ("XDG_DATA_DIRS", "/tmp/.mount_x/usr/share:/usr/share"),
            ("PATH", "/usr/bin:/bin"),
            ("OTHER", "/tmp/.mount_xyz/a"),
        ];
        let out = clean(vars.iter().map(|(k, v)| (k.into(), v.into())), "/tmp/.mount_x");
        assert_eq!(
            out,
            vec![
                ("APPDIR".into(), None),
                ("GTK_PATH".into(), None),
                ("XDG_DATA_DIRS".into(), Some("/usr/share".into())),
            ]
        );
        assert!(clean(std::iter::once(("A".into(), "/x".into())), "").is_empty());
    }
}
