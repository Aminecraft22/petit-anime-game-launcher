//! Procedura guidata del primo avvio: cartella del gioco e lingue delle voci,
//! poi download di umu-run, Proton e (sulle GPU Intel Gen9) del driver patchato.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use pp_core::config::Config;
use pp_core::sophon::Progress;
use pp_core::{api, diagnostics, gpu};
use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk};

use crate::i18n::{tr, trf};
use crate::prefs::{human_size, VOICES};
use crate::setup::{self, Missing};
use crate::prefs::edit;
use crate::{App, Msg, APP_ID};

struct State {
    game_dir: PathBuf,
    voices: Vec<String>,
    /// Dimensioni dalle API: (codice, scaricato, installato). "game" è il gioco base.
    sizes: Vec<(String, u64, u64)>,
}

impl State {
    fn needed(&self) -> Option<(u64, u64)> {
        if self.sizes.is_empty() {
            return None;
        }
        let mut dl = 0;
        let mut inst = 0;
        for (code, c, u) in &self.sizes {
            if code == "game" || self.voices.contains(code) {
                dl += c;
                inst += u;
            }
        }
        Some((dl, inst))
    }

    fn space_text(&self) -> String {
        let free = diagnostics::free_space(&self.game_dir);
        let free_s = free.map(human_size).unwrap_or_else(|| "?".into());
        match self.needed() {
            Some((dl, inst)) => {
                let mut s = trf("Servono {} (download {}) · liberi {}", &[&human_size(inst), &human_size(dl), &free_s]);
                if free.is_some_and(|f| f < inst) {
                    s.push_str(" · ");
                    s.push_str(tr("spazio insufficiente"));
                }
                s
            }
            None => trf("Spazio libero: {}", &[&free_s]),
        }
    }
}

fn page(title: &str, child: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    hb.set_show_end_title_buttons(false);
    tv.add_top_bar(&hb);
    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).build();
    let clamp = adw::Clamp::builder().maximum_size(520).child(child).build();
    scroll.set_child(Some(&clamp));
    tv.set_content(Some(&scroll));
    adw::NavigationPage::builder().title(title).child(&tv).build()
}

fn vbox() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 18);
    b.set_margin_top(12);
    b.set_margin_bottom(24);
    b.set_margin_start(18);
    b.set_margin_end(18);
    b
}

fn pill(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Center)
        .css_classes(["pill", "suggested-action"])
        .build()
}

fn welcome_page(nav: &adw::NavigationView) -> adw::NavigationPage {
    let b = vbox();
    let status = adw::StatusPage::builder()
        .icon_name(APP_ID)
        .title(tr("Benvenuto!"))
        .description(tr(
            "Petit Anime Game Launcher installa, aggiorna e avvia Petit Planet su Linux con Proton. In due passi scegliamo dove installare il gioco e scarichiamo quello che serve.",
        ))
        .build();
    status.add_css_class("compact");
    b.append(&status);
    if let Some(g) = gpu::has_intel_gen9() {
        let note = gtk::Label::builder()
            .label(trf(
                "Rilevata {}: il launcher scaricherà anche il driver patchato che evita il blocco del gioco sulle GPU Intel Gen9.",
                &[&g.label()],
            ))
            .wrap(true)
            .justify(gtk::Justification::Center)
            .css_classes(["dim-label"])
            .build();
        b.append(&note);
    }
    let next = pill(tr("Inizia"));
    let nav = nav.clone();
    next.connect_clicked(move |_| nav.push_by_tag("game"));
    b.append(&next);
    page(tr("Benvenuto"), &b)
}

fn game_page(root: &adw::ApplicationWindow, nav: &adw::NavigationView, st: &Rc<RefCell<State>>) -> adw::NavigationPage {
    let b = vbox();
    let group = adw::PreferencesGroup::builder()
        .title(tr("Installazione del gioco"))
        .description(tr("Se il gioco è già installato, scegli la sua cartella: verranno scaricati solo i file mancanti."))
        .build();

    let dir_row = adw::ActionRow::builder()
        .title(tr("Cartella del gioco"))
        .subtitle(st.borrow().game_dir.display().to_string())
        .subtitle_lines(2)
        .build();
    let space = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).build();
    space.set_label(&st.borrow().space_text());

    let pick = gtk::Button::builder().label(tr("Scegli…")).valign(gtk::Align::Center).build();
    {
        let root = root.clone();
        let st = st.clone();
        let row = dir_row.clone();
        let space = space.clone();
        pick.connect_clicked(move |_| {
            let dialog = gtk::FileDialog::builder().title(tr("Cartella del gioco")).modal(true).build();
            let st = st.clone();
            let row = row.clone();
            let space = space.clone();
            dialog.select_folder(Some(&root), None::<&gtk::gio::Cancellable>, move |res| {
                if let Some(path) = res.ok().and_then(|f| f.path()) {
                    row.set_subtitle(&path.display().to_string());
                    st.borrow_mut().game_dir = path;
                    space.set_label(&st.borrow().space_text());
                }
            });
        });
    }
    dir_row.add_suffix(&pick);
    group.add(&dir_row);

    let voices = adw::PreferencesGroup::builder()
        .title(tr("Lingue delle voci"))
        .description(tr("Ogni lingua occupa qualche GB. Si possono cambiare dopo nelle impostazioni."))
        .build();
    for (code, name) in VOICES {
        let row = adw::SwitchRow::builder()
            .title(tr(name))
            .subtitle(*code)
            .active(st.borrow().voices.iter().any(|v| v == code))
            .build();
        let st = st.clone();
        let space = space.clone();
        let code = code.to_string();
        row.connect_active_notify(move |r| {
            let mut s = st.borrow_mut();
            s.voices.retain(|v| v != &code);
            if r.is_active() {
                s.voices.push(code.clone());
            }
            drop(s);
            space.set_label(&st.borrow().space_text());
        });
        voices.add(&row);
    }

    // Dimensioni dalle API, in background.
    {
        let st = st.clone();
        let space = space.clone();
        relm4::spawn_local(async move {
            let res = relm4::spawn(async {
                let c = api::http_client()?;
                let b = api::get_branches(&c).await?;
                let build = api::get_build(&c, &b.main).await?;
                anyhow::Ok(
                    build
                        .manifests
                        .into_iter()
                        .map(|m| {
                            let code = if m.matching_field == "game" { "game".to_string() } else { m.matching_field };
                            (code, m.stats.compressed_size, m.stats.uncompressed_size)
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .await;
            if let Ok(Ok(sizes)) = res {
                st.borrow_mut().sizes = sizes;
                space.set_label(&st.borrow().space_text());
            }
        });
    }

    b.append(&group);
    b.append(&space);
    b.append(&voices);
    let next = pill(tr("Avanti"));
    let nav = nav.clone();
    next.connect_clicked(move |_| nav.push_by_tag("components"));
    b.append(&next);
    let p = page(tr("Gioco"), &b);
    p.set_tag(Some("game"));
    p
}

fn status_icon(row: &adw::ActionRow, icon: &str, css: &str) -> gtk::Image {
    let img = gtk::Image::from_icon_name(icon);
    img.add_css_class(css);
    row.add_suffix(&img);
    img
}

fn components_page(dialog: &adw::Dialog, cfg: &Config, st: &Rc<RefCell<State>>, sender: &ComponentSender<App>) -> adw::NavigationPage {
    let b = vbox();
    let group = adw::PreferencesGroup::builder()
        .title(tr("Componenti"))
        .description(tr("Strumenti che servono per far girare il gioco su Linux. Vengono scaricati nella cartella del launcher, senza toccare il sistema."))
        .build();

    let missing = setup::missing(cfg);
    let mut items: Vec<(Missing, adw::ActionRow, gtk::Image)> = Vec::new();
    let mut all = vec![Missing::Umu, Missing::Proton];
    if pp_core::intel_fix::active(cfg) {
        all.push(Missing::IntelDriver);
    }
    for m in all {
        let present = !missing.contains(&m);
        let row = adw::ActionRow::builder()
            .title(m.label())
            .subtitle(if present { tr("Già presente") } else { tr("Da scaricare") })
            .build();
        let img = if present {
            status_icon(&row, "emblem-ok-symbolic", "success")
        } else {
            status_icon(&row, "folder-download-symbolic", "dim-label")
        };
        group.add(&row);
        if !present {
            items.push((m, row, img));
        }
    }
    b.append(&group);

    let bar = gtk::ProgressBar::builder().visible(false).show_text(false).build();
    b.append(&bar);

    let start_now = adw::SwitchRow::builder()
        .title(tr("Avvia subito il download del gioco"))
        .active(true)
        .build();
    let after = adw::PreferencesGroup::new();
    after.add(&start_now);
    b.append(&after);

    let go = pill(if items.is_empty() { tr("Fine") } else { tr("Scarica e termina") });
    b.append(&go);

    let finish = {
        let dialog = dialog.clone();
        let st = st.clone();
        let sender = sender.clone();
        let start_now = start_now.clone();
        move || {
            let s = st.borrow();
            let dir = s.game_dir.clone();
            let voices = s.voices.clone();
            edit(&sender, move |c| {
                c.game_dir = dir;
                c.voice_languages = voices;
                c.first_run_done = true;
            });
            if start_now.is_active() {
                sender.input(Msg::MainAction);
            }
            dialog.force_close();
        }
    };

    // Dopo i download lo stesso pulsante chiude la procedura.
    let done = Rc::new(std::cell::Cell::new(false));
    go.connect_clicked(move |btn| {
        if items.is_empty() || done.get() {
            finish();
            return;
        }
        btn.set_sensitive(false);
        bar.set_visible(true);
        let items = items.clone();
        let bar = bar.clone();
        let btn = btn.clone();
        let done = done.clone();
        relm4::spawn_local(async move {
            let mut failed = false;
            for (m, row, img) in &items {
                row.set_subtitle(tr("Download…"));
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
                let what = *m;
                let handle = relm4::spawn(async move {
                    let client = api::http_client()?;
                    setup::install(&client, what, tx).await
                });
                while let Some(p) = rx.recv().await {
                    match p {
                        Progress::Download { done, total } if total > 0 => {
                            bar.set_fraction(done as f64 / total as f64);
                            row.set_subtitle(&trf("Download {}%", &[&(done * 100 / total).to_string()]));
                        }
                        Progress::Stage(s) => row.set_subtitle(&s),
                        _ => {}
                    }
                }
                match handle.await {
                    Ok(Ok(())) => {
                        row.set_subtitle(tr("Installato"));
                        img.set_icon_name(Some("emblem-ok-symbolic"));
                        img.remove_css_class("dim-label");
                        img.add_css_class("success");
                    }
                    res => {
                        let err = match res {
                            Ok(Err(e)) => format!("{e:#}"),
                            Err(e) => e.to_string(),
                            _ => unreachable!(),
                        };
                        tracing::warn!("procedura guidata, {}: {err}", m.label());
                        row.set_subtitle(&if *m == Missing::IntelDriver {
                            trf("Non disponibile ora: potrai installarlo da Impostazioni → Compatibilità.\n{}", &[&err])
                        } else {
                            trf("Non riuscito: {}", &[&err])
                        });
                        row.set_subtitle_lines(4);
                        img.set_icon_name(Some("dialog-warning-symbolic"));
                        img.remove_css_class("dim-label");
                        img.add_css_class("warning");
                        failed |= *m != Missing::IntelDriver;
                    }
                }
            }
            bar.set_visible(false);
            if failed {
                // Si può riprovare dopo: il pulsante Gioca riscarica ciò che manca.
                btn.set_label(tr("Continua comunque"));
            } else {
                btn.set_label(tr("Fine"));
            }
            done.set(true);
            btn.set_sensitive(true);
        });
    });

    let p = page(tr("Componenti"), &b);
    p.set_tag(Some("components"));
    p
}

pub fn open(root: &adw::ApplicationWindow, cfg: &Config, sender: &ComponentSender<App>) {
    if root.visible_dialog().is_some() {
        return;
    }
    let st = Rc::new(RefCell::new(State {
        game_dir: cfg.game_dir.clone(),
        voices: cfg.voice_languages.clone(),
        sizes: Vec::new(),
    }));
    let dialog = adw::Dialog::builder()
        .title(tr("Benvenuto"))
        .content_width(560)
        .content_height(640)
        .build();
    // Chiudere senza finire = rivedere la procedura al prossimo avvio.
    let nav = adw::NavigationView::new();
    nav.add(&welcome_page(&nav));
    nav.add(&game_page(root, &nav, &st));
    nav.add(&components_page(&dialog, cfg, &st, sender));
    dialog.set_child(Some(&nav));
    dialog.present(Some(root));
}
