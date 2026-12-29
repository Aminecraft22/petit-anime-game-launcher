mod i18n;
mod images;
mod prefs;
mod setup;
mod style;
mod wizard;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use i18n::{tr, trf};
use pp_core::config::{AfterLaunch, BackgroundMode, Config};
use pp_core::sophon::{self, Progress, VerifyMode};
use pp_core::stats::{self, Stats};
use pp_core::visuals::Visuals;
use pp_core::{api, diagnostics, intel_fix, launch, logging, paths, visuals};
use relm4::adw::prelude::*;
use relm4::prelude::*;
use relm4::{adw, gtk};

pub const APP_ID: &str = "io.github.aminecraft22.PetitAnimeGameLauncher";

pub struct CfgEdit(pub Box<dyn FnOnce(&mut Config) + Send>);

impl std::fmt::Debug for CfgEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CfgEdit")
    }
}

#[derive(Debug)]
pub enum Msg {
    CheckRemote,
    MainAction,
    Verify,
    OpenPrefs,
    InstallDriver,
    FirstRun,
    OpenGameDir,
    OpenGameData,
    OpenLogs,
    About,
    Tick,
    Toast(String),
    Progress(Progress),
    Edit(CfgEdit),
}

#[derive(Debug)]
pub enum Cmd {
    Remote(Result<String, String>),
    /// Grafica decodificata; `true` se appena scaricata (ha la precedenza sulla cache).
    Visuals(images::Decoded, bool),
    News(Vec<visuals::NewsPost>),
    TaskDone(Result<String, String>),
    /// Componenti preparati prima di avviare il gioco.
    Prepared(Result<(), String>),
    GameExited(Result<launch::LaunchResult, String>),
}

pub struct App {
    cfg: Config,
    installed: Option<String>,
    remote: Option<String>,
    busy: bool,
    playing: bool,
    status: String,
    fraction: Option<f64>,
    stats: Stats,
    visuals: Visuals,
    tex_event: Option<gtk::gdk::Texture>,
    tex_custom: Option<(PathBuf, gtk::gdk::Texture)>,
    tex_theme: Option<gtk::gdk::Texture>,
    tex_logo: Option<gtk::gdk::Texture>,
    video: Option<gtk::MediaFile>,
    visuals_fresh: bool,
    toaster: adw::ToastOverlay,
    news_list: gtk::Box,
    news_count: usize,
    dl_started: Option<Instant>,
    play_started: Option<Instant>,
    play_label: String,
    ticker_alive: Arc<AtomicBool>,
}

/// Durata leggibile nella lingua del launcher.
fn duration(secs: u64) -> String {
    if secs < 60 {
        tr("meno di un minuto").to_string()
    } else {
        stats::human_duration(secs)
    }
}

impl App {
    fn refresh_local(&mut self) {
        self.installed = if self.cfg.game_dir.join(pp_core::GAME_EXE).is_file() {
            sophon::installed_version(&self.cfg.game_dir).or(Some("?".into()))
        } else {
            None
        };
    }

    fn needs_update(&self) -> bool {
        matches!((&self.installed, &self.remote), (Some(i), Some(r)) if i != r)
    }

    fn main_label(&self) -> &'static str {
        if self.playing {
            tr("In gioco")
        } else if self.busy {
            tr("Attendi…")
        } else if self.installed.is_none() {
            tr("Installa")
        } else if self.needs_update() {
            tr("Aggiorna")
        } else {
            tr("Gioca")
        }
    }

    fn version_text(&self) -> String {
        match (&self.installed, &self.remote) {
            (None, Some(r)) => trf("Non installato · disponibile {}", &[r]),
            (None, None) => tr("Non installato").into(),
            (Some(i), Some(r)) if i != r => trf("Versione {} · aggiornamento {} disponibile", &[i, r]),
            (Some(i), _) => trf("Versione {}", &[i]),
        }
    }

    fn playtime_text(&self) -> String {
        if self.playing && !self.play_label.is_empty() {
            return self.play_label.clone();
        }
        if self.stats.sessions == 0 {
            tr("Mai giocato con questo launcher").into()
        } else {
            trf("Tempo di gioco: {}", &[&duration(self.stats.playtime_secs)])
        }
    }

    fn banner_visible(&self) -> bool {
        intel_fix::active(&self.cfg) && !intel_fix::is_installed()
    }

    /// Lo sfondo ufficiale dell'evento ha già logo e slogan nel livello theme.
    fn uses_event_art(&self) -> bool {
        matches!(self.cfg.background, BackgroundMode::Animated | BackgroundMode::Static)
    }

    fn theme_visible(&self) -> bool {
        self.uses_event_art() && self.tex_theme.is_some()
    }

    fn logo_visible(&self) -> bool {
        !self.theme_visible() && self.tex_logo.is_some()
    }

    /// Immagine sotto il video: si vede subito, anche mentre il video parte.
    fn static_background(&self) -> Option<gtk::gdk::Texture> {
        match self.cfg.background {
            BackgroundMode::Custom => self.tex_custom.as_ref().map(|(_, t)| t.clone()).or_else(|| self.tex_event.clone()),
            _ => self.tex_event.clone(),
        }
    }

    fn video_visible(&self) -> bool {
        self.cfg.background == BackgroundMode::Animated && self.video.is_some()
    }

    /// Prepara video e immagine personalizzata secondo la configurazione.
    fn apply_background(&mut self) {
        if self.cfg.background == BackgroundMode::Animated {
            if self.video.is_none() {
                if let Some(path) = &self.visuals.video {
                    let m = gtk::MediaFile::for_filename(path);
                    m.set_loop(true);
                    m.set_muted(true);
                    self.video = Some(m);
                }
            }
            if let Some(v) = &self.video {
                if !self.playing {
                    v.play();
                }
            }
        } else if let Some(v) = self.video.take() {
            v.pause();
        }

        if self.cfg.background == BackgroundMode::Custom {
            match &self.cfg.custom_background {
                Some(p) if self.tex_custom.as_ref().map(|(cp, _)| cp != p).unwrap_or(true) => {
                    self.tex_custom = images::texture_from_path(p).map(|t| (p.clone(), t));
                }
                None => self.tex_custom = None,
                _ => {}
            }
        }
    }

    /// Applica la grafica decodificata. Quella appena scaricata (`fresh`)
    /// ha la precedenza su quella in cache.
    fn apply_visuals(&mut self, d: images::Decoded, fresh: bool) {
        if !fresh && self.visuals_fresh {
            return;
        }
        self.visuals_fresh |= fresh;
        let new_video = d.paths.video.is_some() && d.paths.video != self.visuals.video;
        if let Some(t) = d.background.and_then(images::texture_from_rgba) {
            self.tex_event = Some(t);
        }
        if let Some(t) = d.theme.and_then(images::texture_from_rgba) {
            self.tex_theme = Some(t);
        }
        if let Some(t) = d.logo.and_then(images::texture_from_rgba) {
            self.tex_logo = Some(t);
        }
        let mut paths = d.paths;
        for (dst, src) in [
            (&mut self.visuals.background, paths.background.take()),
            (&mut self.visuals.video, paths.video.take()),
            (&mut self.visuals.theme, paths.theme.take()),
            (&mut self.visuals.logo, paths.logo.take()),
            (&mut self.visuals.icon, paths.icon.take()),
        ] {
            if src.is_some() {
                *dst = src;
            }
        }
        if new_video {
            if let Some(v) = self.video.take() {
                v.pause();
            }
        }
        self.apply_background();
    }

    fn toast(&self, text: &str) {
        let t = adw::Toast::new(text);
        t.set_timeout(4);
        self.toaster.add_toast(t);
    }

    fn save(&self) {
        if let Err(e) = self.cfg.save() {
            tracing::warn!("salvataggio configurazione: {e:#}");
        }
    }

    fn progress_forwarder(sender: &ComponentSender<Self>) -> sophon::ProgressTx {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
        let input = sender.input_sender().clone();
        relm4::spawn(async move {
            let mut last = Instant::now();
            while let Some(p) = rx.recv().await {
                let important = matches!(p, Progress::Stage(_) | Progress::Warning(_))
                    || matches!(p, Progress::Download { done, total } | Progress::Verify { done, total } if done == total);
                if important || last.elapsed().as_millis() >= 200 {
                    last = Instant::now();
                    input.emit(Msg::Progress(p));
                }
            }
        });
        tx
    }

    fn start_sync(&mut self, sender: &ComponentSender<Self>, mode: VerifyMode) {
        self.busy = true;
        self.fraction = Some(0.0);
        self.dl_started = None;
        self.status = tr("Contatto i server…").into();
        let cfg = self.cfg.clone();
        let tx = Self::progress_forwarder(sender);
        sender.oneshot_command(async move {
            let res = async {
                let client = api::http_client()?;
                let branches = api::get_branches(&client).await?;
                let build = api::get_build(&client, &branches.main).await?;
                let m = sophon::manifest::fetch_for(&client, &build, &cfg.voice_languages).await?;
                sophon::sync(&client, &cfg.game_dir, &build.tag, &m, mode, cfg.download_threads, Some(tx)).await?;
                anyhow::Ok(trf("Petit Planet {} pronto", &[&build.tag]))
            }
            .await;
            Cmd::TaskDone(res.map_err(|e| format!("{e:#}")))
        });
    }

    /// Scarica umu-run, Proton e il driver Intel se mancano, poi avvia.
    fn prepare_and_play(&mut self, sender: &ComponentSender<Self>) {
        self.busy = true;
        self.fraction = Some(0.0);
        self.dl_started = None;
        self.status = tr("Preparo i componenti…").into();
        let cfg = self.cfg.clone();
        let tx = Self::progress_forwarder(sender);
        sender.oneshot_command(async move { Cmd::Prepared(setup::ensure(&cfg, tx).await.map_err(|e| format!("{e:#}"))) });
    }

    fn start_game(&mut self, sender: &ComponentSender<Self>, root: &adw::ApplicationWindow) {
        if launch::game_running() {
            self.toast(tr("Petit Planet è già in esecuzione"));
            return;
        }
        let plan = match launch::plan(&self.cfg) {
            Ok(p) => p,
            Err(e) => {
                alert(root, tr("Impossibile avviare il gioco"), &format!("{e:#}"));
                return;
            }
        };
        self.playing = true;
        self.busy = true;
        self.fraction = None;
        self.status = trf("In esecuzione con {}", &[&plan.proton]);
        self.toast(tr("Avvio di Petit Planet…"));
        if let Some(v) = &self.video {
            v.pause();
        }
        self.play_started = Some(Instant::now());
        self.play_label = tr("In gioco da meno di un minuto").into();
        let ticker = sender.input_sender().clone();
        let alive = Arc::new(AtomicBool::new(true));
        self.ticker_alive = alive.clone();
        relm4::spawn(async move {
            while alive.load(Ordering::Relaxed) {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                if alive.load(Ordering::Relaxed) {
                    ticker.emit(Msg::Tick);
                }
            }
        });
        sender.oneshot_command(async move {
            Cmd::GameExited(launch::run(&plan).await.map_err(|e| format!("{e:#}")))
        });
        match self.cfg.after_launch {
            AfterLaunch::Stay => {}
            AfterLaunch::Hide => root.set_visible(false),
            AfterLaunch::Close => {
                let root = root.clone();
                relm4::gtk::glib::timeout_add_seconds_local_once(3, move || root.close());
            }
        }
    }

    fn download_status(&mut self, done: u64, total: u64) -> String {
        let started = *self.dl_started.get_or_insert_with(Instant::now);
        let secs = started.elapsed().as_secs_f64();
        let mut s = trf(
            "Download {} / {} GB",
            &[&format!("{:.2}", done as f64 / 1e9), &format!("{:.2}", total as f64 / 1e9)],
        );
        if secs > 2.0 && done > 0 {
            let speed = done as f64 / secs;
            s.push_str(&format!(" · {:.1} MB/s", speed / 1e6));
            if total > done {
                let eta = ((total - done) as f64 / speed) as u64;
                s.push_str(&format!(" · {}", trf("{} rimanenti", &[&duration(eta)])));
            }
        }
        s
    }

    fn fetch_visuals(sender: &ComponentSender<Self>, language: String) {
        sender.oneshot_command(async move {
            let res = async {
                let client = api::http_client()?;
                let v = visuals::fetch(&client, &language).await?;
                anyhow::Ok(tokio::task::spawn_blocking(move || images::decode(v)).await?)
            }
            .await;
            match res {
                Ok(d) => Cmd::Visuals(d, true),
                Err(e) => {
                    tracing::warn!("grafica: {e:#}");
                    Cmd::Visuals(images::Decoded::default(), false)
                }
            }
        });
    }
}

fn news_kind(post: &visuals::NewsPost) -> &'static str {
    match post.kind_label() {
        "announce" => tr("Annuncio"),
        "event" => tr("Evento"),
        "info" => tr("Info"),
        _ => tr("Notizia"),
    }
}

fn news_row(post: &visuals::NewsPost) -> gtk::Button {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let kind = gtk::Label::new(Some(news_kind(post)));
    kind.add_css_class("pp-news-kind");
    row.append(&kind);
    let title = gtk::Label::new(Some(&post.title));
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_max_width_chars(34);
    row.append(&title);
    let date = gtk::Label::new(Some(&post.date));
    date.add_css_class("pp-news-date");
    row.append(&date);
    let b = gtk::Button::builder().child(&row).css_classes(["flat", "pp-news-row"]).tooltip_text(&post.title).build();
    let link = post.link.clone();
    b.connect_clicked(move |_| {
        xdg_open(link.as_ref());
    });
    b
}

pub fn open_path(path: PathBuf) {
    let _ = std::fs::create_dir_all(&path);
    xdg_open(path.as_ref());
}

/// Cartella con log e dati locali del gioco, dentro il prefisso.
pub fn game_data_dir(cfg: &Config) -> PathBuf {
    pp_core::prefix::game_data_dir(&cfg.prefix_dir)
}

pub fn alert(root: &adw::ApplicationWindow, heading: &str, body: &str) {
    let d = adw::AlertDialog::new(Some(heading), Some(body));
    d.add_response("ok", "OK");
    d.present(Some(root));
}

fn menu_button(icon: &str, label: &str, msg: fn() -> Msg, sender: &ComponentSender<App>) -> gtk::Button {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&gtk::Image::from_icon_name(icon));
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    l.set_hexpand(true);
    row.append(&l);
    let b = gtk::Button::builder().child(&row).css_classes(["flat", "pp-menu-item"]).build();
    let s = sender.clone();
    b.connect_clicked(move |b| {
        if let Some(p) = b.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
            p.popdown();
        }
        s.input(msg());
    });
    b
}

fn xdg_open(target: &std::ffi::OsStr) {
    let mut cmd = std::process::Command::new("xdg-open");
    pp_core::host_env::apply(&mut cmd);
    let _ = cmd.arg(target).spawn();
}

fn show_about(root: &adw::ApplicationWindow, cfg: &Config) {
    if root.visible_dialog().is_some() {
        return;
    }
    let about = adw::AboutDialog::builder()
        .application_name("Petit Anime Game Launcher")
        .application_icon(APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .developer_name("Aminecraft22")
        .license_type(gtk::License::Gpl30)
        .website("https://github.com/Aminecraft22/petit-anime-game-launcher")
        .issue_url("https://github.com/Aminecraft22/petit-anime-game-launcher/issues")
        .comments(tr("Launcher non ufficiale per giocare a Petit Planet su Linux."))
        .release_notes_version(env!("CARGO_PKG_VERSION"))
        .release_notes(tr(i18n::RELEASE_NOTES))
        .debug_info(diagnostics::report(cfg))
        .debug_info_filename("petit-anime-game-launcher-info.txt")
        .build();
    about.add_credit_section(Some(tr("Basato su")), &["Mesa (ANV)", "DXVK", "Proton / dwproton", "umu-launcher", "relm4 / libadwaita"]);
    about.add_legal_section(
        "Petit Planet",
        Some("© HoYoverse"),
        gtk::License::Custom,
        Some(tr("Petit Planet e i suoi personaggi sono di HoYoverse. Questo launcher non è affiliato a HoYoverse. L'icona è una fan art. La grafica del gioco viene scaricata dalle API ufficiali di HoYoPlay e non è distribuita con il launcher.")),
    );
    about.present(Some(root));
}

#[relm4::component(pub)]
impl Component for App {
    type Init = images::Decoded;
    type Input = Msg;
    type Output = ();
    type CommandOutput = Cmd;

    view! {
        adw::ApplicationWindow {
            set_title: Some("Petit Anime Game Launcher"),
            set_default_size: (1280, 720),
            set_size_request: (360, 420),

            #[local_ref]
            toaster -> adw::ToastOverlay {
                gtk::Overlay {
                    #[wrap(Some)]
                    set_child = &gtk::Picture {
                        set_content_fit: gtk::ContentFit::Cover,
                        set_can_shrink: true,
                        add_css_class: "pp-bg",
                        #[watch]
                        set_paintable: model.static_background().as_ref(),
                    },

                    add_overlay = &gtk::Picture {
                        set_content_fit: gtk::ContentFit::Cover,
                        set_can_shrink: true,
                        set_can_target: false,
                        #[watch]
                        set_visible: model.video_visible(),
                        #[watch]
                        set_paintable: model.video.as_ref(),
                    },

                    // Logo e slogan stanno in alto a sinistra del livello
                    // theme: con Cover una finestra stretta li taglierebbe,
                    // quindi l'immagine si vede sempre intera, ancorata lì.
                    add_overlay = &gtk::Picture {
                        set_content_fit: gtk::ContentFit::Contain,
                        set_can_shrink: true,
                        set_can_target: false,
                        set_halign: gtk::Align::Start,
                        set_valign: gtk::Align::Start,
                        #[watch]
                        set_visible: model.theme_visible(),
                        #[watch]
                        set_paintable: model.tex_theme.as_ref(),
                    },

                    add_overlay = &gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,

                        adw::HeaderBar {
                            add_css_class: "flat",
                            add_css_class: "pp-header",
                            #[wrap(Some)]
                            set_title_widget = &gtk::Label {
                                set_label: "",
                            },
                            pack_end = &gtk::MenuButton {
                                set_icon_name: "open-menu-symbolic",
                                set_tooltip_text: Some(tr("Menu")),
                                add_css_class: "pp-menu",
                                #[wrap(Some)]
                                set_popover = &gtk::Popover {
                                    add_css_class: "menu",
                                    set_has_arrow: false,
                                    #[wrap(Some)]
                                    set_child = &gtk::Box {
                                        set_orientation: gtk::Orientation::Vertical,
                                        set_spacing: 2,
                                        append: &menu_button("emblem-system-symbolic", tr("Impostazioni"), || Msg::OpenPrefs, &sender),
                                        append: &menu_button("emblem-ok-symbolic", tr("Verifica e ripara i file"), || Msg::Verify, &sender),
                                        append: &gtk::Separator::new(gtk::Orientation::Horizontal),
                                        append: &menu_button("folder-symbolic", tr("Apri cartella del gioco"), || Msg::OpenGameDir, &sender),
                                        append: &menu_button("folder-documents-symbolic", tr("Apri dati di gioco"), || Msg::OpenGameData, &sender),
                                        append: &menu_button("text-x-generic-symbolic", tr("Apri cartella dei log"), || Msg::OpenLogs, &sender),
                                        append: &gtk::Separator::new(gtk::Orientation::Horizontal),
                                        append: &menu_button("help-about-symbolic", tr("Informazioni"), || Msg::About, &sender),
                                    },
                                },
                            },
                        },

                        adw::Banner {
                            set_title: tr("GPU Intel Gen9: per giocare serve il driver patchato (Fix OLD Intel Integrated Graphics)"),
                            set_button_label: Some(tr("Installa driver")),
                            #[watch]
                            set_revealed: model.banner_visible(),
                            connect_button_clicked => Msg::InstallDriver,
                        },

                        gtk::Box {
                            set_vexpand: true,
                        },

                        #[name = "bottom_bar"]
                        gtk::Box {
                            add_css_class: "pp-bottom",
                            set_spacing: 20,

                            gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                set_valign: gtk::Align::End,
                                set_spacing: 10,
                                set_hexpand: true,

                                #[name = "logo_pic"]
                                gtk::Image {
                                    set_halign: gtk::Align::Start,
                                    set_pixel_size: 220,
                                    #[watch]
                                    set_visible: model.logo_visible(),
                                    #[watch]
                                    set_paintable: model.tex_logo.as_ref(),
                                },

                                #[name = "news_card"]
                                gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_halign: gtk::Align::Start,
                                    set_width_request: 420,
                                    add_css_class: "pp-card",
                                    #[watch]
                                    set_visible: model.news_count > 0,

                                    gtk::Label {
                                        set_label: tr("Notizie"),
                                        set_halign: gtk::Align::Start,
                                        add_css_class: "pp-card-title",
                                    },
                                    #[local_ref]
                                    news_list -> gtk::Box {
                                        set_orientation: gtk::Orientation::Vertical,
                                        set_spacing: 2,
                                    },
                                },

                                #[name = "badges"]
                                gtk::Box {
                                    set_spacing: 8,
                                    gtk::Label {
                                        set_halign: gtk::Align::Start,
                                        add_css_class: "pp-sub",
                                        #[watch]
                                        set_label: &model.version_text(),
                                    },
                                    gtk::Label {
                                        add_css_class: "pp-badge",
                                        set_halign: gtk::Align::Start,
                                        #[watch]
                                        set_label: &model.playtime_text(),
                                    },
                                },
                            },

                            gtk::Box {
                                set_orientation: gtk::Orientation::Vertical,
                                set_valign: gtk::Align::End,
                                set_halign: gtk::Align::End,
                                set_spacing: 10,

                                gtk::Label {
                                    add_css_class: "pp-status",
                                    set_halign: gtk::Align::End,
                                    set_xalign: 1.0,
                                    set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    set_max_width_chars: 42,
                                    #[watch]
                                    set_visible: !model.status.is_empty(),
                                    #[watch]
                                    set_label: &model.status,
                                },
                                gtk::ProgressBar {
                                    add_css_class: "pp-progress",
                                    set_width_request: 300,
                                    set_halign: gtk::Align::End,
                                    #[watch]
                                    set_visible: model.fraction.is_some(),
                                    #[watch]
                                    set_fraction: model.fraction.unwrap_or(0.0),
                                },
                                gtk::Box {
                                    set_halign: gtk::Align::End,
                                    set_spacing: 12,

                                    gtk::Button {
                                        set_icon_name: "emblem-system-symbolic",
                                        set_tooltip_text: Some(tr("Impostazioni")),
                                        add_css_class: "circular",
                                        add_css_class: "pp-round",
                                        set_valign: gtk::Align::Center,
                                        connect_clicked => Msg::OpenPrefs,
                                    },
                                    gtk::Button {
                                        add_css_class: "suggested-action",
                                        add_css_class: "pp-play",
                                        #[watch]
                                        set_label: model.main_label(),
                                        #[watch]
                                        set_sensitive: !model.busy,
                                        connect_clicked => Msg::MainAction,
                                    },
                                },
                            },
                        },
                    },
                },
            },
        }
    }

    fn init(initial: images::Decoded, root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let cfg = Config::load().unwrap_or_default();
        let toaster = adw::ToastOverlay::new();
        let language = cfg.language.clone();
        let mut model = App {
            cfg,
            installed: None,
            remote: None,
            busy: false,
            playing: false,
            status: String::new(),
            fraction: None,
            stats: Stats::load(),
            visuals: Visuals::default(),
            tex_event: None,
            tex_custom: None,
            tex_theme: None,
            tex_logo: None,
            video: None,
            visuals_fresh: false,
            toaster: toaster.clone(),
            news_list: gtk::Box::new(gtk::Orientation::Vertical, 2),
            news_count: 0,
            dl_started: None,
            play_started: None,
            play_label: String::new(),
            ticker_alive: Default::default(),
        };
        model.refresh_local();
        model.apply_visuals(initial, false);

        register_icon();
        let toaster = &model.toaster;
        let news_list = &model.news_list;
        let widgets = view_output!();

        let short = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxHeight,
            640.0,
            adw::LengthUnit::Px,
        ));
        short.add_setter(&widgets.logo_pic, "pixel-size", Some(&110.to_value()));
        root.add_breakpoint(short);

        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            760.0,
            adw::LengthUnit::Px,
        ));
        let vertical = gtk::Orientation::Vertical.to_value();
        narrow.add_setter(&widgets.bottom_bar, "orientation", Some(&vertical));
        narrow.add_setter(&widgets.badges, "orientation", Some(&vertical));
        narrow.add_setter(&widgets.news_card, "width-request", Some(&(-1).to_value()));
        narrow.add_setter(&widgets.logo_pic, "pixel-size", Some(&110.to_value()));
        root.add_breakpoint(narrow);

        App::fetch_visuals(&sender, language.clone());
        sender.oneshot_command(async move {
            let res = async {
                let client = api::http_client()?;
                visuals::fetch_news(&client, &language, 6).await
            }
            .await;
            Cmd::News(res.unwrap_or_default())
        });
        sender.input(Msg::CheckRemote);
        if !model.cfg.first_run_done {
            let s = sender.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || s.input(Msg::FirstRun));
        }
        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Msg, sender: ComponentSender<Self>, root: &Self::Root) {
        match msg {
            Msg::CheckRemote => {
                sender.oneshot_command(async {
                    let r = async {
                        let c = api::http_client()?;
                        anyhow::Ok(api::get_branches(&c).await?.main.tag)
                    }
                    .await;
                    Cmd::Remote(r.map_err(|e| format!("{e:#}")))
                });
            }
            Msg::MainAction => {
                if self.installed.is_none() {
                    self.start_sync(&sender, VerifyMode::Fast);
                } else if self.needs_update() {
                    self.start_sync(&sender, VerifyMode::Full);
                } else if !setup::missing(&self.cfg).is_empty() {
                    self.prepare_and_play(&sender);
                } else {
                    self.start_game(&sender, root);
                }
            }
            Msg::FirstRun => wizard::open(root, &self.cfg, &sender),
            Msg::Verify => {
                if self.busy {
                    self.toast(tr("Attendi la fine dell'operazione in corso"));
                } else if self.installed.is_none() {
                    self.toast(tr("Il gioco non è ancora installato"));
                } else {
                    self.start_sync(&sender, VerifyMode::Full);
                }
            }
            Msg::OpenPrefs => prefs::open(root, &self.cfg, &sender),
            Msg::OpenGameDir => open_path(self.cfg.game_dir.clone()),
            Msg::OpenGameData => open_path(game_data_dir(&self.cfg)),
            Msg::OpenLogs => open_path(paths::logs_dir()),
            Msg::About => show_about(root, &self.cfg),
            Msg::Toast(t) => self.toast(&t),
            Msg::InstallDriver => {
                if self.busy {
                    self.toast(tr("Attendi la fine dell'operazione in corso"));
                    return;
                }
                self.busy = true;
                self.fraction = Some(0.0);
                self.dl_started = None;
                self.status = tr("Download del driver patchato…").into();
                let tx = Self::progress_forwarder(&sender);
                sender.oneshot_command(async move {
                    let res = async {
                        let client = api::http_client()?;
                        match intel_fix::download_and_install(&client, Some(tx)).await {
                            Ok(()) => anyhow::Ok(()),
                            // Chi ha compilato il driver da sé (driver/build-driver.sh) lo usa da lì.
                            Err(e) => {
                                let local = intel_fix::default_build_lib();
                                if local.is_file() {
                                    tracing::info!("driver precompilato non disponibile ({e:#}), uso {}", local.display());
                                    intel_fix::install_from(&local)
                                } else {
                                    Err(e)
                                }
                            }
                        }
                    }
                    .await;
                    Cmd::TaskDone(res.map(|_| tr("Driver patchato installato").to_string()).map_err(|e| format!("{e:#}")))
                });
            }
            Msg::Tick => {
                if let (true, Some(t)) = (self.playing, self.play_started) {
                    let secs = t.elapsed().as_secs();
                    self.play_label = if secs < 60 {
                        tr("In gioco da meno di un minuto").into()
                    } else {
                        trf("In gioco da {}", &[&duration(secs)])
                    };
                }
            }
            Msg::Progress(p) => match p {
                Progress::Stage(s) => self.status = s,
                Progress::Warning(w) => tracing::warn!("{w}"),
                Progress::Verify { done, total } => {
                    self.fraction = Some(if total > 0 { done as f64 / total as f64 } else { 1.0 });
                    self.status = trf("Verifica dei file {} / {}", &[&done.to_string(), &total.to_string()]);
                }
                Progress::Download { done, total } => {
                    self.fraction = Some(if total > 0 { done as f64 / total as f64 } else { 1.0 });
                    self.status = self.download_status(done, total);
                }
            },
            Msg::Edit(CfgEdit(f)) => {
                f(&mut self.cfg);
                self.save();
                self.refresh_local();
                self.apply_background();
            }
        }
    }

    fn update_cmd(&mut self, cmd: Cmd, _sender: ComponentSender<Self>, root: &Self::Root) {
        match cmd {
            Cmd::Remote(r) => match r {
                Ok(tag) => self.remote = Some(tag),
                Err(e) => {
                    tracing::warn!("server: {e}");
                    self.toast(tr("Server di HoYoverse non raggiungibili"));
                }
            },
            Cmd::Visuals(d, fresh) => self.apply_visuals(d, fresh),
            Cmd::News(posts) => {
                while let Some(c) = self.news_list.first_child() {
                    self.news_list.remove(&c);
                }
                for p in &posts {
                    self.news_list.append(&news_row(p));
                }
                self.news_count = posts.len();
            }
            Cmd::TaskDone(r) => {
                self.busy = false;
                self.fraction = None;
                self.status.clear();
                self.refresh_local();
                match r {
                    Ok(s) => self.toast(&s),
                    Err(e) => alert(root, tr("Operazione non riuscita"), &e),
                }
            }
            Cmd::Prepared(r) => {
                self.busy = false;
                self.fraction = None;
                self.status.clear();
                match r {
                    Ok(()) => self.start_game(&_sender, root),
                    Err(e) => alert(root, tr("Componenti non pronti"), &e),
                }
            }
            Cmd::GameExited(r) => {
                self.busy = false;
                self.playing = false;
                self.play_started = None;
                self.play_label.clear();
                self.ticker_alive.store(false, Ordering::Relaxed);
                self.status.clear();
                self.apply_background();
                if !root.is_visible() {
                    root.set_visible(true);
                    root.present();
                }
                match r {
                    Ok(res) => {
                        self.stats = res.stats.clone();
                        if res.hangs.is_empty() {
                            self.toast(&trf("Sessione di {} terminata", &[&duration(res.duration_secs)]));
                        } else {
                            let lines: Vec<String> = res.hangs.iter().map(|h| h.line.clone()).collect();
                            alert(
                                root,
                                tr("GPU hang rilevato"),
                                &trf(
                                    "Il kernel ha resettato la GPU durante la partita:\n\n{}\n\nSe hai una GPU Intel integrata vecchia, attiva \"Fix OLD Intel Integrated Graphics\" in Impostazioni → Compatibilità.\n\nLog: {}",
                                    &[&lines.join("\n"), &res.log.display().to_string()],
                                ),
                            );
                        }
                    }
                    Err(e) => alert(root, tr("Errore di avvio"), &e),
                }
            }
        }
    }
}

/// Icona dell'app incorporata: chi non ha installato i file delle icone (per
/// esempio chi avvia il binario scaricato) la vede comunque.
fn register_icon() {
    const PNG: &[u8] = include_bytes!("../../../assets/icons/hicolor/256x256/apps/io.github.aminecraft22.PetitAnimeGameLauncher.png");
    let Some(display) = gtk::gdk::Display::default() else { return };
    let theme = gtk::IconTheme::for_display(&display);
    if theme.has_icon(APP_ID) {
        return;
    }
    let base = paths::cache_dir().join("icons");
    let dir = base.join("hicolor/256x256/apps");
    let file = dir.join(format!("{APP_ID}.png"));
    if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&file, PNG).is_ok() {
        theme.add_search_path(&base);
    }
}

/// Grafica per la prima apertura della finestra: quella in cache, oppure, al
/// primo avvio, le immagini scaricate subito (il video arriva dopo).
fn startup_visuals(language: &str) -> images::Decoded {
    let mut v = visuals::cached();
    if v.background.is_none() || v.theme.is_none() {
        let fetched = tokio::runtime::Builder::new_current_thread().enable_all().build().ok().and_then(|rt| {
            rt.block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(8), async {
                    let client = api::http_client()?;
                    visuals::fetch_opts(&client, language, false).await
                })
                .await
                .ok()
                .and_then(Result::ok)
            })
        });
        if let Some(f) = fetched {
            v.background = f.background.or(v.background);
            v.theme = f.theme.or(v.theme);
            v.logo = f.logo.or(v.logo);
            v.icon = f.icon.or(v.icon);
        }
    }
    images::decode(v)
}

fn main() {
    if let Err(e) = pp_core::paths::migrate_legacy() {
        eprintln!("Migrazione dei dati dal vecchio nome non riuscita: {e}");
    }
    logging::init("launcher");
    let cfg = Config::load().unwrap_or_default();
    i18n::set_language(&cfg.language);
    let initial = startup_visuals(&cfg.language);
    let app = RelmApp::new(APP_ID);
    relm4::set_global_css(style::CSS);
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    gtk::Window::set_default_icon_name(APP_ID);
    app.run::<App>(initial);
}
