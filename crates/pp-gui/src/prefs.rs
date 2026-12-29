use pp_core::components::{self, RemoteRunner, RunnerFamily};
use pp_core::config::{AfterLaunch, BackgroundMode, Config, IntelFixMode};
use pp_core::prefix::{self, WineTool};
use pp_core::sophon::Progress;
use pp_core::{accounts, api, gpu, intel_fix, launch, runner};
use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk};

use crate::i18n::{tr, trf, LANGUAGES};
use crate::{game_data_dir, open_path, App, CfgEdit, Msg};

pub const VOICES: &[(&str, &str)] = &[
    ("en-us", "Inglese"),
    ("ja-jp", "Giapponese"),
    ("zh-cn", "Cinese"),
    ("ko-kr", "Coreano"),
];

const BACKGROUNDS: &[(BackgroundMode, &str)] = &[
    (BackgroundMode::Animated, "Animato"),
    (BackgroundMode::Static, "Statico"),
    (BackgroundMode::Custom, "Personalizzato"),
];

pub fn edit(sender: &ComponentSender<App>, f: impl FnOnce(&mut Config) + Send + 'static) {
    sender.input(Msg::Edit(CfgEdit(Box::new(f))));
}

fn switch_row(
    title: &str,
    subtitle: &str,
    active: bool,
    sender: &ComponentSender<App>,
    apply: fn(&mut Config, bool),
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).subtitle(subtitle).active(active).build();
    let s = sender.clone();
    row.connect_active_notify(move |r| {
        let v = r.is_active();
        edit(&s, move |c| apply(c, v));
    });
    row
}

fn folder_row(title: &str, path: std::path::PathBuf, subtitle: Option<&str>) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle.map(str::to_string).unwrap_or_else(|| path.display().to_string()))
        .subtitle_lines(2)
        .build();
    let btn = gtk::Button::builder()
        .icon_name("folder-open-symbolic")
        .tooltip_text(tr("Apri"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    btn.connect_clicked(move |_| open_path(path.clone()));
    row.add_suffix(&btn);
    row.set_activatable_widget(Some(&btn));
    row
}

fn general_page(root: &adw::ApplicationWindow, cfg: &Config, sender: &ComponentSender<App>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title(tr("Generale"))
        .icon_name("preferences-system-symbolic")
        .build();

    let look = adw::PreferencesGroup::builder().title(tr("Aspetto")).build();

    let names: Vec<&str> = LANGUAGES.iter().map(|(_, n)| *n).collect();
    let lang_row = adw::ComboRow::builder()
        .title(tr("Lingua del launcher"))
        .subtitle(tr("Si applica dopo il riavvio del launcher"))
        .model(&gtk::StringList::new(&names))
        .selected(LANGUAGES.iter().position(|(c, _)| *c == cfg.language).unwrap_or(0) as u32)
        .build();
    {
        let s = sender.clone();
        lang_row.connect_selected_notify(move |r| {
            let code = LANGUAGES.get(r.selected() as usize).map(|(c, _)| c.to_string()).unwrap_or_else(|| "it".into());
            edit(&s, move |c| c.language = code);
            s.input(Msg::Toast(tr("Riavvia il launcher per cambiare lingua").into()));
        });
    }
    look.add(&lang_row);

    let bg_names: Vec<&str> = BACKGROUNDS.iter().map(|(_, n)| tr(n)).collect();
    let bg_row = adw::ComboRow::builder()
        .title(tr("Sfondo"))
        .model(&gtk::StringList::new(&bg_names))
        .selected(BACKGROUNDS.iter().position(|(m, _)| *m == cfg.background).unwrap_or(0) as u32)
        .build();
    {
        let s = sender.clone();
        bg_row.connect_selected_notify(move |r| {
            let mode = BACKGROUNDS.get(r.selected() as usize).map(|(m, _)| *m).unwrap_or_default();
            edit(&s, move |c| c.background = mode);
        });
    }
    look.add(&bg_row);

    let custom_row = adw::ActionRow::builder()
        .title(tr("Immagine personalizzata"))
        .subtitle(
            cfg.custom_background
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| tr("Nessuna immagine scelta").to_string()),
        )
        .subtitle_lines(2)
        .build();
    let pick = gtk::Button::builder().label(tr("Scegli…")).valign(gtk::Align::Center).build();
    {
        let s = sender.clone();
        let root = root.clone();
        let row = custom_row.clone();
        let bg_row = bg_row.clone();
        pick.connect_clicked(move |_| {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(tr("Immagini")));
            for mime in ["image/png", "image/jpeg", "image/webp"] {
                filter.add_mime_type(mime);
            }
            let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let dialog = gtk::FileDialog::builder().title(tr("Scegli uno sfondo")).filters(&filters).modal(true).build();
            let s = s.clone();
            let row = row.clone();
            let bg_row = bg_row.clone();
            dialog.open(Some(&root), None::<&gtk::gio::Cancellable>, move |res| {
                if let Some(path) = res.ok().and_then(|f| f.path()) {
                    row.set_subtitle(&path.display().to_string());
                    let custom = BACKGROUNDS.iter().position(|(m, _)| *m == BackgroundMode::Custom).unwrap_or(2) as u32;
                    edit(&s, move |c| {
                        c.custom_background = Some(path);
                        c.background = BackgroundMode::Custom;
                    });
                    bg_row.set_selected(custom);
                }
            });
        });
    }
    custom_row.add_suffix(&pick);
    look.add(&custom_row);
    page.add(&look);

    let game = adw::PreferencesGroup::builder().title(tr("Gioco")).build();
    game.add(&folder_row(tr("Cartella del gioco"), cfg.game_dir.clone(), None));
    game.add(&folder_row(tr("Dati di gioco"), game_data_dir(cfg), Some(tr("Log e dati locali del gioco nel prefisso"))));

    let voices = adw::ExpanderRow::builder()
        .title(tr("Lingue delle voci"))
        .subtitle(cfg.voice_languages.join(", "))
        .build();
    for (code, name) in VOICES {
        let row = adw::SwitchRow::builder()
            .title(tr(name))
            .subtitle(*code)
            .active(cfg.voice_languages.iter().any(|l| l == code))
            .build();
        let s = sender.clone();
        let code = code.to_string();
        row.connect_active_notify(move |r| {
            let on = r.is_active();
            let code = code.clone();
            edit(&s, move |c| {
                c.voice_languages.retain(|l| l != &code);
                if on {
                    c.voice_languages.push(code);
                }
            });
        });
        voices.add_row(&row);
    }
    game.add(&voices);
    page.add(&game);
    page.add(&accounts_group(root, cfg, sender));
    page
}

/// Più account: il login del gioco sta nel registro del prefisso, e ogni
/// account ne conserva una copia. Si cambia solo a gioco chiuso.
fn accounts_group(root: &adw::ApplicationWindow, cfg: &Config, sender: &ComponentSender<App>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(tr("Account"))
        .description(tr("Per giocare con più account HoYoverse: il launcher conserva il login di ciascuno e lo ripristina. Cambia account solo a gioco chiuso."))
        .build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    group.add(&list);

    let prefix = cfg.prefix_dir.clone();
    let rebuild: std::rc::Rc<dyn Fn()> = {
        let list = list.clone();
        let s = sender.clone();
        let root = root.clone();
        let prefix = prefix.clone();
        let this: std::rc::Rc<std::cell::RefCell<Option<std::rc::Rc<dyn Fn()>>>> = Default::default();
        let this2 = this.clone();
        let f: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(move || {
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let current = accounts::current();
            let names = accounts::list();
            if names.is_empty() {
                list.append(
                    &adw::ActionRow::builder()
                        .title(tr("Nessun account salvato"))
                        .subtitle(tr("Salva quello con cui hai fatto il login per poterci tornare dopo."))
                        .build(),
                );
            }
            for name in names {
                let is_current = current.as_deref() == Some(name.as_str());
                let row = adw::ActionRow::builder()
                    .title(&name)
                    .subtitle(if is_current { tr("In uso") } else { "" })
                    .build();
                if is_current {
                    row.add_prefix(&gtk::Image::from_icon_name("object-select-symbolic"));
                } else {
                    let use_btn = gtk::Button::builder().label(tr("Usa")).valign(gtk::Align::Center).build();
                    let s = s.clone();
                    let prefix = prefix.clone();
                    let name2 = name.clone();
                    let this = this2.clone();
                    use_btn.connect_clicked(move |_| {
                        match accounts::switch_to(&prefix, &name2) {
                            Ok(()) => s.input(Msg::Toast(trf("Account {} attivo", &[&name2]))),
                            Err(e) => s.input(Msg::Toast(format!("{e:#}"))),
                        }
                        if let Some(f) = this.borrow().as_ref() {
                            f();
                        }
                    });
                    row.add_suffix(&use_btn);
                }
                let del = gtk::Button::builder()
                    .icon_name("user-trash-symbolic")
                    .tooltip_text(tr("Rimuovi"))
                    .valign(gtk::Align::Center)
                    .css_classes(["flat"])
                    .build();
                {
                    let s = s.clone();
                    let root = root.clone();
                    let name = name.clone();
                    let this = this2.clone();
                    del.connect_clicked(move |_| {
                        let d = adw::AlertDialog::new(
                            Some(&trf("Rimuovere l'account {}?", &[&name])),
                            Some(tr("Il launcher dimentica il login salvato. L'account HoYoverse non viene toccato.")),
                        );
                        d.add_response("cancel", tr("Annulla"));
                        d.add_response("remove", tr("Rimuovi"));
                        d.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                        d.set_default_response(Some("cancel"));
                        let s = s.clone();
                        let name = name.clone();
                        let this = this.clone();
                        d.connect_response(None, move |_, resp| {
                            if resp == "remove" {
                                if let Err(e) = accounts::remove(&name) {
                                    s.input(Msg::Toast(format!("{e:#}")));
                                }
                                if let Some(f) = this.borrow().as_ref() {
                                    f();
                                }
                            }
                        });
                        d.present(Some(&root));
                    });
                }
                row.add_suffix(&del);
                list.append(&row);
            }
        });
        *this.borrow_mut() = Some(f.clone());
        f
    };
    rebuild();

    let save_row = adw::EntryRow::builder()
        .title(tr("Salva l'account attuale con il nome…"))
        .show_apply_button(true)
        .build();
    {
        let s = sender.clone();
        let prefix = prefix.clone();
        let rebuild = rebuild.clone();
        save_row.connect_apply(move |r| {
            let name = r.text().trim().to_string();
            match accounts::save_current_as(&prefix, &name) {
                Ok(()) => {
                    r.set_text("");
                    s.input(Msg::Toast(trf("Account {} salvato", &[&name])));
                }
                Err(e) => s.input(Msg::Toast(format!("{e:#}"))),
            }
            rebuild();
        });
    }
    // Campi in una lista a parte: nel gruppo le righe verrebbero prima della lista degli account.
    let entries = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .margin_top(12)
        .build();
    entries.append(&save_row);
    group.add(&entries);

    let new_row = adw::EntryRow::builder()
        .title(tr("Nuovo account (il gioco chiederà il login)…"))
        .show_apply_button(true)
        .build();
    {
        let s = sender.clone();
        let rebuild = rebuild.clone();
        new_row.connect_apply(move |r| {
            let name = r.text().trim().to_string();
            if launch::game_running() {
                s.input(Msg::Toast(tr("Chiudi il gioco prima di cambiare account").into()));
                return;
            }
            match accounts::new_empty(&prefix, &name) {
                Ok(()) => {
                    r.set_text("");
                    s.input(Msg::Toast(trf("Account {} creato: fai il login al prossimo avvio", &[&name])));
                }
                Err(e) => s.input(Msg::Toast(format!("{e:#}"))),
            }
            rebuild();
        });
    }
    entries.append(&new_row);
    group
}

pub fn human_size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

fn runner_row(remote: RemoteRunner, sender: &ComponentSender<App>) -> adw::ActionRow {
    let installed = components::installed()
        .into_iter()
        .filter(|r| r.name == remote.name || r.name.strip_suffix("-x86_64") == Some(remote.name.as_str()))
        .max_by_key(|r| r.managed);
    let row = adw::ActionRow::builder()
        .title(&remote.name)
        .subtitle(format!("{} · {}", remote.published.get(..10).unwrap_or(&remote.published), human_size(remote.size)))
        .build();
    match installed {
        Some(inst) if inst.managed => {
            let del = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text(tr("Rimuovi"))
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            let s = sender.clone();
            let name = remote.name.clone();
            let path = inst.path.clone();
            let row2 = row.clone();
            del.connect_clicked(move |b| match components::uninstall(&name) {
                Ok(()) => {
                    let path = path.clone();
                    edit(&s, move |c| {
                        if c.proton.as_ref() == Some(&path) {
                            c.proton = None;
                        }
                    });
                    row2.set_subtitle(tr("Rimosso"));
                    b.set_sensitive(false);
                    s.input(Msg::Toast(trf("{} rimosso", &[&name])));
                }
                Err(e) => s.input(Msg::Toast(format!("{e:#}"))),
            });
            row.add_suffix(&del);
        }
        Some(_) => {
            let l = gtk::Label::new(Some(tr("Installato (esterno)")));
            l.add_css_class("dim-label");
            row.add_suffix(&l);
        }
        None => {
            let dl = gtk::Button::builder()
                .icon_name("folder-download-symbolic")
                .tooltip_text(tr("Scarica"))
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            let s = sender.clone();
            let row2 = row.clone();
            dl.connect_clicked(move |b| {
                b.set_sensitive(false);
                let r = remote.clone();
                let row = row2.clone();
                let s = s.clone();
                relm4::spawn_local(async move {
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
                    let name = r.name.clone();
                    let handle = relm4::spawn(async move {
                        let client = api::http_client()?;
                        components::install(&client, &r, Some(tx)).await
                    });
                    let mut last = std::time::Instant::now();
                    while let Some(p) = rx.recv().await {
                        if let Progress::Download { done, total } = p {
                            if total > 0 && (last.elapsed().as_millis() > 300 || done == total) {
                                last = std::time::Instant::now();
                                row.set_subtitle(&trf("Download {}%", &[&(done * 100 / total).to_string()]));
                            }
                        }
                    }
                    match handle.await {
                        Ok(Ok(_)) => {
                            row.set_subtitle(tr("Installato"));
                            s.input(Msg::Toast(trf("{} installato", &[&name])));
                        }
                        Ok(Err(e)) => {
                            row.set_subtitle(tr("Download non riuscito"));
                            s.input(Msg::Toast(format!("{e:#}")));
                        }
                        Err(e) => s.input(Msg::Toast(e.to_string())),
                    }
                });
            });
            row.add_suffix(&dl);
        }
    }
    row
}

fn tool_row(title: &str, subtitle: &str, tool: WineTool, cfg: &Config, sender: &ComponentSender<App>) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).subtitle(subtitle).build();
    let btn = gtk::Button::builder()
        .icon_name("media-playback-start-symbolic")
        .tooltip_text(tr("Apri"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let cfg = cfg.clone();
    let s = sender.clone();
    btn.connect_clicked(move |_| match prefix::run_tool(&cfg, tool) {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => s.input(Msg::Toast(format!("{e:#}"))),
    });
    row.add_suffix(&btn);
    row.set_activatable_widget(Some(&btn));
    row
}

fn components_page(root: &adw::ApplicationWindow, cfg: &Config, sender: &ComponentSender<App>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title(tr("Componenti"))
        .icon_name("application-x-addon-symbolic")
        .build();

    let group = adw::PreferencesGroup::builder()
        .title("Proton")
        .description(tr("Versione di Proton usata per avviare il gioco. Consigliato: dwproton."))
        .build();
    let protons = runner::list();
    let mut labels = vec![tr("Automatico (dwproton più recente)").to_string()];
    labels.extend(protons.iter().map(|p| p.name.clone()));
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let proton_row = adw::ComboRow::builder()
        .title(tr("Versione in uso"))
        .model(&gtk::StringList::new(&label_refs))
        .selected(
            cfg.proton
                .as_ref()
                .and_then(|p| protons.iter().position(|x| &x.path == p))
                .map(|i| i as u32 + 1)
                .unwrap_or(0),
        )
        .build();
    {
        let s = sender.clone();
        let paths: Vec<_> = protons.iter().map(|p| p.path.clone()).collect();
        proton_row.connect_selected_notify(move |r| {
            let sel = r.selected() as usize;
            let choice = if sel == 0 { None } else { paths.get(sel - 1).cloned() };
            edit(&s, move |c| c.proton = choice);
        });
    }
    group.add(&proton_row);

    let only_rec = adw::SwitchRow::builder()
        .title(tr("Solo versioni consigliate"))
        .subtitle(tr("Nasconde le versioni vecchie o non provate"))
        .active(cfg.recommended_only)
        .build();
    group.add(&only_rec);
    let all_rows: std::rc::Rc<std::cell::RefCell<Vec<(adw::ActionRow, bool)>>> = Default::default();
    {
        let s = sender.clone();
        let rows = all_rows.clone();
        only_rec.connect_active_notify(move |r| {
            let v = r.is_active();
            for (row, rec) in rows.borrow().iter() {
                row.set_visible(*rec || !v);
            }
            edit(&s, move |c| c.recommended_only = v);
        });
    }

    for family in RunnerFamily::ALL {
        let exp = adw::ExpanderRow::builder()
            .title(family.display_name())
            .subtitle(if family == RunnerFamily::DwProton { tr("Consigliato") } else { tr("Alternativo") })
            .build();
        let loading = adw::ActionRow::builder().title(tr("Caricamento delle versioni…")).build();
        exp.add_row(&loading);
        group.add(&exp);
        let s = sender.clone();
        let rows = all_rows.clone();
        let only_rec = only_rec.clone();
        relm4::spawn_local(async move {
            let res = relm4::spawn(async move {
                let client = api::http_client()?;
                components::list_remote(&client, family, 8).await
            })
            .await;
            exp.remove(&loading);
            match res {
                Ok(Ok(list)) => {
                    let rec = components::recommended(&list);
                    for r in list {
                        let is_rec = rec.contains(&r.name);
                        let row = runner_row(r, &s);
                        if is_rec {
                            row.add_prefix(&gtk::Image::from_icon_name("starred-symbolic"));
                        }
                        row.set_visible(is_rec || !only_rec.is_active());
                        rows.borrow_mut().push((row.clone(), is_rec));
                        exp.add_row(&row);
                    }
                }
                Ok(Err(e)) => exp.add_row(&adw::ActionRow::builder().title(tr("Elenco non disponibile")).subtitle(format!("{e:#}")).build()),
                Err(e) => exp.add_row(&adw::ActionRow::builder().title(tr("Elenco non disponibile")).subtitle(e.to_string()).build()),
            }
        });
    }
    page.add(&group);

    let pfx_group = adw::PreferencesGroup::builder()
        .title(tr("Prefisso Wine"))
        .description(tr("Contiene il login e i dati locali del gioco."))
        .build();
    let pfx_row = folder_row(tr("Cartella del prefisso"), cfg.prefix_dir.clone(), None);
    pfx_group.add(&pfx_row);
    {
        let dir = cfg.prefix_dir.clone();
        let row = pfx_row.clone();
        relm4::spawn_local(async move {
            let d = dir.clone();
            if let Ok(size) = relm4::spawn_blocking(move || prefix::size_bytes(&d)).await {
                row.set_subtitle(&format!("{} · {}", dir.display(), human_size(size)));
            }
        });
    }

    let tools = adw::ExpanderRow::builder().title(tr("Strumenti di Wine")).build();
    tools.add_row(&tool_row(tr("Configurazione"), "winecfg", WineTool::Winecfg, cfg, sender));
    tools.add_row(&tool_row(tr("Editor del registro"), "regedit", WineTool::Regedit, cfg, sender));
    tools.add_row(&tool_row(tr("Esplora file"), "explorer", WineTool::Explorer, cfg, sender));
    tools.add_row(&tool_row(tr("Gestore attività"), "taskmgr", WineTool::Taskmgr, cfg, sender));
    tools.add_row(&tool_row(tr("Riga di comando"), "wineconsole", WineTool::Console, cfg, sender));
    pfx_group.add(&tools);

    let reset_row = adw::ActionRow::builder()
        .title(tr("Ricrea prefisso"))
        .subtitle(tr("Il prefisso attuale viene rinominato come backup. Dovrai rifare il login nel gioco."))
        .build();
    let reset_btn = gtk::Button::builder()
        .label(tr("Ricrea"))
        .valign(gtk::Align::Center)
        .css_classes(["destructive-action"])
        .build();
    {
        let s = sender.clone();
        let dir = cfg.prefix_dir.clone();
        let root = root.clone();
        reset_btn.connect_clicked(move |_| {
            let d = adw::AlertDialog::new(
                Some(tr("Ricreare il prefisso?")),
                Some(tr("Il prefisso attuale verrà rinominato come backup e al prossimo avvio ne verrà creato uno nuovo. Dovrai rifare il login nel gioco.")),
            );
            d.add_response("cancel", tr("Annulla"));
            d.add_response("reset", tr("Ricrea"));
            d.set_response_appearance("reset", adw::ResponseAppearance::Destructive);
            d.set_default_response(Some("cancel"));
            let s = s.clone();
            let dir = dir.clone();
            d.connect_response(None, move |_, resp| {
                if resp == "reset" {
                    match prefix::reset(&dir) {
                        Ok(backup) => s.input(Msg::Toast(trf("Backup del prefisso: {}", &[&backup.display().to_string()]))),
                        Err(e) => s.input(Msg::Toast(format!("{e:#}"))),
                    }
                }
            });
            d.present(Some(&root));
        });
    }
    reset_row.add_suffix(&reset_btn);
    pfx_group.add(&reset_row);
    page.add(&pfx_group);
    page
}

fn compat_page(cfg: &Config, sender: &ComponentSender<App>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title(tr("Compatibilità"))
        .icon_name("video-display-symbolic")
        .build();
    let gfx = adw::PreferencesGroup::builder()
        .title(tr("Grafica"))
        .description(match gpu::has_intel_gen9() {
            Some(g) => trf("Rilevata {}: GPU Intel Gen9.", &[&g.label()]),
            None => tr("Nessuna GPU Intel Gen9 rilevata: la correzione non serve.").to_string(),
        })
        .build();

    let modes = [tr("Automatico"), tr("Attivo"), tr("Disattivato")];
    let fix_row = adw::ComboRow::builder()
        .title(tr("Fix OLD Intel Integrated Graphics"))
        .subtitle(tr("Driver Vulkan patchato contro i GPU hang delle GPU Intel Gen9 (HD/UHD 5xx-6xx)"))
        .model(&gtk::StringList::new(&modes))
        .selected(match cfg.intel_fix {
            IntelFixMode::Auto => 0,
            IntelFixMode::On => 1,
            IntelFixMode::Off => 2,
        })
        .build();
    {
        let s = sender.clone();
        fix_row.connect_selected_notify(move |r| {
            let m = match r.selected() {
                1 => IntelFixMode::On,
                2 => IntelFixMode::Off,
                _ => IntelFixMode::Auto,
            };
            edit(&s, move |c| c.intel_fix = m);
        });
    }
    gfx.add(&fix_row);

    let installed = intel_fix::is_installed();
    let drv_row = adw::ActionRow::builder()
        .title(tr("Driver patchato"))
        .subtitle(match (installed, intel_fix::installed_driver_version()) {
            (true, Some(v)) => trf("Installato: {}", &[&v]),
            (true, None) => trf("Installato in {}", &[&intel_fix::driver_dir().display().to_string()]),
            _ => tr("Driver non installato: viene scaricato già compilato").to_string(),
        })
        .subtitle_lines(2)
        .build();
    let drv_btn = gtk::Button::builder()
        .label(if installed { tr("Aggiorna") } else { tr("Scarica") })
        .valign(gtk::Align::Center)
        .build();
    {
        let s = sender.clone();
        drv_btn.connect_clicked(move |_| s.input(Msg::InstallDriver));
    }
    drv_row.add_suffix(&drv_btn);
    gfx.add(&drv_row);

    let o = &cfg.intel_fix_options;
    gfx.add(&switch_row(
        tr("Disattiva ottimizzazione PMA dello stencil"),
        tr("PP_NO_STENCIL_PMA — la correzione vera, lasciala attiva"),
        o.no_stencil_pma,
        sender,
        |c, v| c.intel_fix_options.no_stencil_pma = v,
    ));
    gfx.add(&switch_row(
        tr("Stall prima dei disegni con stencil"),
        tr("PP_STENCIL_STALL — non necessario, solo per diagnosi (più lento)"),
        o.stencil_stall,
        sender,
        |c, v| c.intel_fix_options.stencil_stall = v,
    ));
    gfx.add(&switch_row(
        tr("DXVK senza graphics pipeline library"),
        tr("dxvk.enableGraphicsPipelineLibrary = False — non necessario"),
        o.dxvk_disable_gpl,
        sender,
        |c, v| c.intel_fix_options.dxvk_disable_gpl = v,
    ));
    page.add(&gfx);
    page
}

const AFTER_LAUNCH: &[(AfterLaunch, &str)] = &[
    (AfterLaunch::Hide, "Nascondi (riappare alla chiusura del gioco)"),
    (AfterLaunch::Stay, "Resta aperto"),
    (AfterLaunch::Close, "Chiudi"),
];

fn env_text(cfg: &Config) -> String {
    cfg.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
}

fn launch_page(cfg: &Config, sender: &ComponentSender<App>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title(tr("Avvio"))
        .icon_name("media-playback-start-symbolic")
        .build();

    let behaviour = adw::PreferencesGroup::new();
    let names: Vec<&str> = AFTER_LAUNCH.iter().map(|(_, n)| tr(n)).collect();
    let after_row = adw::ComboRow::builder()
        .title(tr("Dopo l'avvio del gioco"))
        .subtitle(tr("Cosa fa il launcher quando parte il gioco"))
        .model(&gtk::StringList::new(&names))
        .selected(AFTER_LAUNCH.iter().position(|(m, _)| *m == cfg.after_launch).unwrap_or(0) as u32)
        .build();
    {
        let s = sender.clone();
        after_row.connect_selected_notify(move |r| {
            let m = AFTER_LAUNCH.get(r.selected() as usize).map(|(m, _)| *m).unwrap_or_default();
            edit(&s, move |c| c.after_launch = m);
        });
    }
    behaviour.add(&after_row);
    behaviour.add(&switch_row(tr("GameMode"), tr("Avvia con gamemoderun"), cfg.gamemode, sender, |c, v| c.gamemode = v));
    behaviour.add(&switch_row(tr("MangoHud"), tr("Mostra FPS e statistiche"), cfg.mangohud, sender, |c, v| c.mangohud = v));
    behaviour.add(&switch_row(
        tr("Gamescope"),
        tr("Avvia il gioco dentro gamescope a schermo intero"),
        cfg.gamescope,
        sender,
        |c, v| c.gamescope = v,
    ));
    behaviour.add(&switch_row(
        tr("Wayland nativo"),
        tr("PROTON_ENABLE_WAYLAND=1 — sperimentale, evita XWayland"),
        cfg.wayland,
        sender,
        |c, v| c.wayland = v,
    ));
    page.add(&behaviour);

    let display = adw::PreferencesGroup::builder().title(tr("Schermo")).build();
    let fsr = adw::ExpanderRow::builder()
        .title("FSR")
        .subtitle(tr("Ingrandisce il gioco alla risoluzione dello schermo con AMD FSR 1. Scegli nel gioco una risoluzione più bassa, a schermo intero senza bordi. Ogni volta che accendi o spegni FSR il gioco può cambiare risoluzione da solo: se compaiono bande nere, reimpostala nel gioco (es. 1280×720). Serve dwproton o GE-Proton."))
        .show_enable_switch(true)
        .enable_expansion(cfg.fsr)
        .build();
    {
        let s = sender.clone();
        fsr.connect_enable_expansion_notify(move |r| {
            let v = r.enables_expansion();
            edit(&s, move |c| c.fsr = v);
        });
    }
    let strengths = [tr("0 — più nitido"), "1", "2", "3", "4", tr("5 — più morbido")];
    let strength = adw::ComboRow::builder()
        .title(tr("Nitidezza"))
        .model(&gtk::StringList::new(&strengths))
        .selected(cfg.fsr_strength.min(5) as u32)
        .build();
    {
        let s = sender.clone();
        strength.connect_selected_notify(move |r| {
            let v = r.selected().min(5) as u8;
            edit(&s, move |c| c.fsr_strength = v);
        });
    }
    fsr.add_row(&strength);
    display.add(&fsr);
    page.add(&display);

    let advanced = adw::PreferencesGroup::builder()
        .title(tr("Avanzate"))
        .description(tr("%command% viene sostituito dal comando del gioco, per esempio: gamescope -f -- %command%"))
        .build();
    let cmd_row = adw::EntryRow::builder()
        .title(tr("Comando di avvio"))
        .text(&cfg.launch_command)
        .show_apply_button(true)
        .build();
    {
        let s = sender.clone();
        cmd_row.connect_apply(move |r| {
            let text = r.text().to_string();
            edit(&s, move |c| c.launch_command = text);
            s.input(Msg::Toast(tr("Comando di avvio salvato").into()));
        });
    }
    advanced.add(&cmd_row);
    let env_row = adw::EntryRow::builder()
        .title(tr("Variabili d'ambiente (NOME=valore, separate da spazi)"))
        .text(&env_text(cfg))
        .show_apply_button(true)
        .build();
    {
        let s = sender.clone();
        env_row.connect_apply(move |r| {
            let mut env = std::collections::BTreeMap::new();
            for pair in r.text().split_whitespace() {
                if let Some((k, v)) = pair.split_once('=') {
                    if !k.is_empty() {
                        env.insert(k.to_string(), v.to_string());
                    }
                }
            }
            edit(&s, move |c| c.env = env);
            s.input(Msg::Toast(tr("Variabili d'ambiente salvate").into()));
        });
    }
    advanced.add(&env_row);
    page.add(&advanced);
    page
}

pub fn open(root: &adw::ApplicationWindow, cfg: &Config, sender: &ComponentSender<App>) {
    if root.visible_dialog().is_some() {
        return;
    }
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title(tr("Impostazioni"));
    dialog.set_content_width(760);
    dialog.set_search_enabled(true);
    dialog.add(&general_page(root, cfg, sender));
    dialog.add(&components_page(root, cfg, sender));
    dialog.add(&compat_page(cfg, sender));
    dialog.add(&launch_page(cfg, sender));
    dialog.present(Some(root));
}
