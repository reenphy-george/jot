//! App state and behaviour (the Linux counterpart of the Mac app's AppModel).

use chrono::{Local, Timelike, Utc};
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::audio::{AudioEvent, Recorder, RATE};
use crate::hotkey::{self, HotkeyEvent};
use crate::legacy_tray::{self, LegacyTray};
use crate::parser;
use crate::paths;
use crate::settings::Settings;
use crate::store::{Filter, TaskItem, TaskStore};
use crate::transcribe;
use crate::tray::{JotTray, TrayAction};
use crate::ui;
use crate::update;

/// Messages from other threads (tray, hotkey, microphone, transcription, network) to the UI thread.
pub enum Msg {
    Tray(TrayAction),
    Hotkey(HotkeyEvent),
    Audio(u64, AudioEvent),
    Partial(u64, String),
    Final(u64, Result<String, String>),
    Parsed { spoken: String, titles: Vec<String>, engine: &'static str },
    Model(ModelStatus),
    OpenFromNotification,
    Update(UpdateEvent),
}

pub enum UpdateEvent {
    /// A check finished: the newer release, if there is one. `manual` when asked for in Settings.
    Found { release: Option<update::Release>, manual: bool },
    CheckFailed { error: String, manual: bool },
    Progress(u32),
    Installed(std::path::PathBuf),
    Failed(String),
    /// "Update" was clicked in the notification.
    Install,
}

pub enum ModelStatus {
    Downloading(u32),
    Loading,
    Ready,
    Failed(String),
}

/// How long silence must last, after speech, to finish when nothing was said at all.
const IDLE_TIMEOUT: f64 = 8.0;
const LEVEL_SLOTS: usize = 22;
/// Longest a single recording may run (seconds), so a mic left open can't grow memory and CPU without end.
const MAX_LISTEN: f64 = 600.0;
/// Automatic update checks (at start, on opening the panel, and while running) wait this long since the last one.
const UPDATE_INTERVAL: Duration = Duration::from_secs(2 * 60 * 60);

#[derive(Default)]
pub struct Speech {
    recorder: Option<Recorder>,
    pub session: u64,
    pub listening: bool,
    pub transcribing: bool,
    pub started_at: Option<Instant>,
    pub transcript: String,
    pub levels: VecDeque<f32>,
    pub error: Option<String>,
    /// Stop by itself after this many seconds of silence once something was said (None = never).
    pause_to_finish: Option<f64>,
    voiced_any: bool,
    last_voice: Option<Instant>,
    noise_floor: f32,
    partial_in_flight: bool,
    last_partial: Option<Instant>,
    /// Started by "Listen when opened", not by the person: ending with nothing heard isn't an error.
    auto_started: bool,
}

pub struct UiState {
    pub filter: Filter,
    pub query: String,
    pub searching: bool,
    pub selected: Option<String>,
    pub editing: Option<String>,
    pub showing_settings: bool,
    pub reviewing: bool,
    pub notice: Option<String>,
    /// Turning words into tasks.
    pub busy: bool,
    pub model_status: Option<(String, bool)>,
    pub hotkey_error: Option<String>,
    pub capturing_hotkey: bool,
    pub menu_open: bool,
    pub shown_at: Option<Instant>,
    pub hidden_at: Option<Instant>,
    // Push-to-talk bar
    pub hud_active: bool,
    pub hud_message: Option<(String, bool)>,
    pressed_at: Option<Instant>,
    press_ends_recording: bool,
    // Updates
    /// A newer release than this copy.
    pub update: Option<update::Release>,
    /// What the update is doing, or why it failed (true = error).
    pub update_status: Option<(String, bool)>,
    pub updating: bool,
    /// A check for a newer release is on its way.
    checking_update: bool,
}

pub struct Toast {
    pub id: u64,
    pub message: String,
    pub undo: Option<Rc<dyn Fn(&Rc<App>)>>,
}

pub struct App {
    pub gtk_app: gtk::Application,
    pub tx: async_channel::Sender<Msg>,
    pub settings: RefCell<Settings>,
    pub store: RefCell<TaskStore>,
    pub speech: RefCell<Speech>,
    pub ui: RefCell<UiState>,
    pub toast: RefCell<Option<Toast>>,
    pub w: ui::Widgets,
    pub hud: ui::Hud,
    pub twelve_hour: bool,
    /// Set while widgets are being filled from settings, so their signals don't write back.
    pub syncing: Cell<bool>,
    tray: RefCell<Option<ksni::blocking::Handle<JotTray>>>,
    /// The one-click icon used on GNOME/X11 instead of `tray`.
    legacy_tray: RefCell<Option<LegacyTray>>,
    hotkey_stop: RefCell<Option<Box<dyn Fn()>>>,
    render_queued: Cell<bool>,
    seq: Cell<u64>,
    hud_hide_gen: Cell<u64>,
    _hold: gtk::gio::ApplicationHoldGuard,
}

impl App {
    pub fn new(gtk_app: &gtk::Application) -> Rc<App> {
        ui::load_css();
        let (tx, rx) = async_channel::unbounded::<Msg>();
        let settings = Settings::load();
        let app = Rc::new(App {
            gtk_app: gtk_app.clone(),
            tx,
            speech: RefCell::new(Speech { pause_to_finish: settings.pause_to_finish(), ..Default::default() }),
            settings: RefCell::new(settings),
            store: RefCell::new(TaskStore::load()),
            ui: RefCell::new(UiState {
                filter: Filter::Pending,
                query: String::new(),
                searching: false,
                selected: None,
                editing: None,
                showing_settings: false,
                reviewing: false,
                notice: None,
                busy: false,
                model_status: None,
                hotkey_error: None,
                capturing_hotkey: false,
                menu_open: false,
                shown_at: None,
                hidden_at: None,
                hud_active: false,
                hud_message: None,
                pressed_at: None,
                press_ends_recording: false,
                update: None,
                update_status: None,
                updating: false,
                checking_update: false,
            }),
            toast: RefCell::new(None),
            w: ui::build_window(gtk_app),
            hud: ui::build_hud(gtk_app),
            twelve_hour: twelve_hour_clock(),
            syncing: Cell::new(false),
            tray: RefCell::new(None),
            legacy_tray: RefCell::new(None),
            hotkey_stop: RefCell::new(None),
            render_queued: Cell::new(false),
            seq: Cell::new(0),
            hud_hide_gen: Cell::new(0),
            _hold: gtk_app.hold(),
        });
        ui::connect(&app);

        // Messages from other threads.
        let weak = Rc::downgrade(&app);
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                match weak.upgrade() {
                    Some(app) => app.handle(msg),
                    None => break,
                }
            }
        });

        // Listening clock, silence detection and live transcription.
        let weak = Rc::downgrade(&app);
        glib::timeout_add_local(Duration::from_millis(100), move || match weak.upgrade() {
            Some(app) => {
                app.tick();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });

        // Daily reminder.
        let weak = Rc::downgrade(&app);
        glib::timeout_add_seconds_local(30, move || match weak.upgrade() {
            Some(app) => {
                app.check_reminder();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });

        // Updates: a minute after start (so login stays quick), then whenever 2 hours have passed since the
        // last check. This timer only compares times; `check_for_updates` decides whether to ask GitHub.
        let weak = Rc::downgrade(&app);
        glib::timeout_add_seconds_local_once(60, move || {
            if let Some(app) = weak.upgrade() {
                app.check_for_updates(false);
            }
        });
        let weak = Rc::downgrade(&app);
        glib::timeout_add_seconds_local(15 * 60, move || match weak.upgrade() {
            Some(app) => {
                app.check_for_updates(false);
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });

        // Open at login: on by default (once; it can be turned off in Settings).
        if !app.settings.borrow().login_default_applied {
            let mut s = app.settings.borrow_mut();
            s.login_default_applied = true;
            s.save();
            if let Err(e) = paths::set_autostart(true) {
                eprintln!("jot: couldn't turn on open at login: {e}");
            }
        }

        app.start_tray();
        app.start_hotkey();
        app.prepare_model();
        app.render_now();
        app
    }

    pub fn next_id(&self) -> u64 {
        self.seq.set(self.seq.get() + 1);
        self.seq.get()
    }

    /// Redraws the UI once the current event is handled.
    pub fn render(self: &Rc<Self>) {
        if self.render_queued.replace(true) {
            return;
        }
        let app = self.clone();
        glib::idle_add_local_once(move || {
            app.render_queued.set(false);
            app.render_now();
        });
    }

    pub fn render_now(self: &Rc<Self>) {
        ui::render(self);
        self.update_tray();
    }

    pub fn quit(&self) {
        self.cancel_listening();
        if let Some(stop) = self.hotkey_stop.borrow().as_ref() {
            stop();
        }
        if let Some(tray) = self.tray.borrow_mut().take() {
            tray.shutdown().wait();
        }
        let legacy = self.legacy_tray.borrow_mut().take();
        if let Some(t) = legacy {
            t.hide();
        }
        self.gtk_app.quit();
    }

    fn handle(self: &Rc<Self>, msg: Msg) {
        match msg {
            Msg::Tray(TrayAction::Open) => self.toggle_window(),
            Msg::Tray(TrayAction::Settings) => self.open_window(true),
            Msg::Tray(TrayAction::ToggleListening) => self.toggle_hands_free(),
            Msg::Tray(TrayAction::Quit) => self.quit(),
            Msg::Tray(TrayAction::Update) => self.install_update(),
            Msg::Update(event) => self.on_update(event),
            Msg::Hotkey(HotkeyEvent::Pressed) => self.hotkey_down(),
            Msg::Hotkey(HotkeyEvent::Released) => self.hotkey_up(),
            Msg::Hotkey(HotkeyEvent::Failed(e)) => {
                eprintln!("jot: {e}");
                self.ui.borrow_mut().hotkey_error = Some(e);
                self.render();
            }
            Msg::Audio(session, AudioEvent::Level(rms)) => self.on_level(session, rms),
            Msg::Audio(session, AudioEvent::Failed(e)) => {
                if session == self.speech.borrow().session && self.speech.borrow().listening {
                    self.speech.borrow_mut().error = Some(e);
                    self.stop_listening();
                }
            }
            Msg::Partial(session, text) => {
                let mut s = self.speech.borrow_mut();
                s.partial_in_flight = false;
                if session == s.session && s.listening && !text.is_empty() {
                    s.transcript = text;
                    drop(s);
                    self.render();
                }
            }
            Msg::Final(session, result) => {
                let mut s = self.speech.borrow_mut();
                if session != s.session {
                    return;
                }
                s.transcribing = false;
                let text = match result {
                    Ok(t) => t,
                    Err(e) => {
                        s.error = Some(e);
                        String::new()
                    }
                };
                s.transcript = text.clone();
                let quiet = std::mem::take(&mut s.auto_started) && text.trim().is_empty() && s.error.is_none();
                drop(s);
                if quiet {
                    // Opened the panel and said nothing: just go back to the input, no "Didn't catch that".
                    self.render();
                    return;
                }
                self.finished_speaking(text);
            }
            Msg::Parsed { spoken, titles, engine } => self.parsed(spoken, titles, engine),
            Msg::Model(status) => {
                self.ui.borrow_mut().model_status = match status {
                    ModelStatus::Downloading(p) => Some((format!("Downloading the speech model… {p}%"), false)),
                    ModelStatus::Loading => Some(("Loading the speech model…".into(), false)),
                    ModelStatus::Ready => None,
                    ModelStatus::Failed(e) => Some((e, true)),
                };
                self.render();
            }
            Msg::OpenFromNotification => self.open_window(false),
        }
    }

    // MARK: Tray and hotkey

    fn start_tray(self: &Rc<Self>) {
        if !legacy_tray::wanted() {
            self.start_indicator();
            return;
        }
        let legacy = LegacyTray::new(self);
        *self.legacy_tray.borrow_mut() = Some(legacy);
        // A top bar without a legacy tray never takes the icon: then use the indicator after all.
        // (The wait also covers logging in, when the top bar can come up after Jot.)
        let weak = Rc::downgrade(self);
        glib::timeout_add_seconds_local_once(15, move || {
            let Some(app) = weak.upgrade() else { return };
            let embedded = app.legacy_tray.borrow().as_ref().is_some_and(|t| t.embedded());
            if !embedded {
                eprintln!("jot: no legacy tray in the top bar; using the indicator icon");
                let legacy = app.legacy_tray.borrow_mut().take();
                if let Some(t) = legacy {
                    t.hide();
                }
                app.start_indicator();
                app.update_tray();
            }
        });
    }

    /// The StatusNotifierItem ("AppIndicator") icon.
    fn start_indicator(self: &Rc<Self>) {
        use ksni::blocking::TrayMethods;
        let tray = JotTray {
            tx: self.tx.clone(),
            pending: self.store.borrow().pending_count(),
            listening: false,
            show_count: self.settings.borrow().show_menu_count,
            update: None,
        };
        // At login Jot can start before GNOME's AppIndicator extension is up: wait for it instead of giving up.
        match tray.assume_sni_available(true).spawn() {
            Ok(handle) => *self.tray.borrow_mut() = Some(handle),
            Err(e) => eprintln!(
                "jot: no tray icon ({e}). On GNOME, turn on the AppIndicator extension. You can still open Jot from the app grid."
            ),
        }
    }

    pub fn update_tray(&self) {
        let pending = self.store.borrow().pending_count();
        let listening = self.speech.borrow().listening;
        let show_count = self.settings.borrow().show_menu_count;
        let update = self.ui.borrow().update.as_ref().map(|r| r.version.clone());
        if let Some(t) = self.legacy_tray.borrow().as_ref() {
            t.update(legacy_tray::State { pending, listening, show_count, update: update.clone() });
        }
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.update(|t| {
                t.pending = pending;
                t.listening = listening;
                t.show_count = show_count;
                t.update = update;
            });
        }
    }

    pub fn hotkey_label(&self) -> String {
        let (key, mods) = gtk::accelerator_parse(&self.settings.borrow().hotkey);
        if key == 0 { "not set".into() } else { gtk::accelerator_get_label(key, mods).map(|s| s.to_string()).unwrap_or_default() }
    }

    pub fn start_hotkey(self: &Rc<Self>) {
        if let Some(stop) = self.hotkey_stop.borrow_mut().take() {
            stop();
        }
        self.ui.borrow_mut().hotkey_error = None;
        if paths::is_wayland() {
            self.ui.borrow_mut().hotkey_error = Some(
                "Wayland doesn't let apps listen for shortcuts. Add a shortcut in Settings › Keyboard that runs: jot --listen".into(),
            );
            return;
        }
        let accel = self.settings.borrow().hotkey.clone();
        let (key, mods) = gtk::accelerator_parse(&accel);
        if key == 0 {
            return;
        }
        let tx = self.tx.clone();
        let stop = hotkey::start(key, hotkey::x_mods(mods), self.hotkey_label(), move |e| {
            let _ = tx.try_send(Msg::Hotkey(e));
        });
        *self.hotkey_stop.borrow_mut() = Some(stop);
    }

    // MARK: Speech model

    pub fn prepare_model(self: &Rc<Self>) {
        let (engine, model) = {
            let s = self.settings.borrow();
            (s.speech_engine.clone(), s.whisper_model.clone())
        };
        if engine != "Local" {
            self.ui.borrow_mut().model_status = None;
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if !transcribe::model_ready(&model) {
                let tx2 = tx.clone();
                if let Err(e) = transcribe::ensure_model(&model, |p| {
                    let _ = tx2.try_send(Msg::Model(ModelStatus::Downloading(p)));
                }) {
                    let _ = tx.try_send(Msg::Model(ModelStatus::Failed(e)));
                    return;
                }
            }
            let _ = tx.try_send(Msg::Model(ModelStatus::Loading));
            let _ = tx.try_send(Msg::Model(match transcribe::load(&model) {
                Ok(()) => ModelStatus::Ready,
                Err(e) => ModelStatus::Failed(e),
            }));
        });
    }

    // MARK: Listening

    pub fn is_listening(&self) -> bool {
        self.speech.borrow().listening
    }

    pub fn is_busy(&self) -> bool {
        self.ui.borrow().busy || self.speech.borrow().transcribing
    }

    pub fn start_listening(self: &Rc<Self>) {
        if self.is_listening() || self.is_busy() {
            return;
        }
        let (engine, model, groq_key) = {
            let s = self.settings.borrow();
            (s.speech_engine.clone(), s.whisper_model.clone(), s.groq_api_key.trim().to_string())
        };
        let not_ready = if engine == "Local" && !transcribe::model_ready(&model) {
            Some(
                self.ui
                    .borrow()
                    .model_status
                    .as_ref()
                    .map(|(m, _)| m.clone())
                    .unwrap_or_else(|| "The speech model isn't downloaded yet.".into()),
            )
        } else if engine == "Groq" && groq_key.is_empty() {
            Some("Add a Groq API key in Settings to use Groq for speech.".into())
        } else {
            None
        };
        self.ui.borrow_mut().notice = None;
        if let Some(e) = not_ready {
            self.speech.borrow_mut().error = Some(e);
            self.render();
            return;
        }

        let session = {
            let mut s = self.speech.borrow_mut();
            s.session += 1;
            s.session
        };
        let tx = self.tx.clone();
        let started = Recorder::start(move |ev| {
            let _ = tx.try_send(Msg::Audio(session, ev));
        });
        {
            let mut s = self.speech.borrow_mut();
            match started {
                Ok(rec) => {
                    s.recorder = Some(rec);
                    s.listening = true;
                    s.started_at = Some(Instant::now());
                    s.transcript.clear();
                    s.levels.clear();
                    s.error = None;
                    s.voiced_any = false;
                    s.last_voice = None;
                    s.noise_floor = -1.0;
                    s.partial_in_flight = false;
                    s.last_partial = Some(Instant::now());
                    s.auto_started = false;
                }
                Err(e) => s.error = Some(e),
            }
        }
        self.render();
    }

    /// Stops listening; the final transcript arrives as `Msg::Final`.
    pub fn stop_listening(self: &Rc<Self>) {
        let (recorder, session, voiced) = {
            let mut s = self.speech.borrow_mut();
            if !s.listening {
                return;
            }
            s.listening = false;
            s.started_at = None;
            s.transcribing = true;
            (s.recorder.take(), s.session, s.voiced_any)
        };
        let samples = recorder.map(|r| r.stop()).unwrap_or_default();
        let tx = self.tx.clone();
        if !voiced || samples.len() < RATE / 4 {
            let _ = tx.try_send(Msg::Final(session, Ok(String::new())));
        } else {
            let (engine, model, key) = {
                let s = self.settings.borrow();
                (s.speech_engine.clone(), s.whisper_model.clone(), s.groq_api_key.clone())
            };
            std::thread::spawn(move || {
                // Always answer, even if transcription panics: otherwise Jot would stay on "Adding…" for good.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if engine == "Groq" {
                        transcribe::groq(&samples, &key)
                    } else {
                        transcribe::local(&samples, &model, false).map(|t| t.unwrap_or_default())
                    }
                }))
                .unwrap_or_else(|_| Err("Transcription failed. Try again.".into()));
                let _ = tx.try_send(Msg::Final(session, result));
            });
        }
        self.render();
    }

    /// Stops without making tasks.
    pub fn cancel_listening(&self) {
        let mut s = self.speech.borrow_mut();
        s.session += 1;
        drop(s.recorder.take());
        s.listening = false;
        s.transcribing = false;
        s.started_at = None;
        s.transcript.clear();
    }

    pub fn toggle_listening(self: &Rc<Self>) {
        self.ui.borrow_mut().notice = None;
        if self.is_listening() {
            self.stop_listening();
        } else {
            self.speech.borrow_mut().pause_to_finish = self.settings.borrow().pause_to_finish();
            self.start_listening();
        }
    }

    fn on_level(self: &Rc<Self>, session: u64, rms: f32) {
        {
            let mut s = self.speech.borrow_mut();
            if session != s.session || !s.listening {
                return;
            }
            // Voice is anything well above the room's background noise.
            if s.noise_floor < 0.0 || rms < s.noise_floor {
                s.noise_floor = rms;
            } else {
                s.noise_floor += (rms - s.noise_floor) * 0.01;
            }
            if rms > (s.noise_floor * 3.0).max(0.012) {
                s.voiced_any = true;
                s.last_voice = Some(Instant::now());
            }
            s.levels.push_back((rms * 14.0).min(1.0));
            while s.levels.len() > LEVEL_SLOTS {
                s.levels.pop_front();
            }
        }
        self.w.waveform.queue_draw();
        self.hud.waveform.queue_draw();
    }

    fn tick(self: &Rc<Self>) {
        let mut stop = false;
        let mut partial: Option<(u64, Vec<f32>)> = None;
        {
            let mut s = self.speech.borrow_mut();
            if !s.listening {
                return;
            }
            let started = s.started_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
            if let (Some(pause), Some(last)) = (s.pause_to_finish, s.last_voice) {
                if last.elapsed().as_secs_f64() > pause {
                    stop = true;
                }
            }
            if (!s.voiced_any && started > IDLE_TIMEOUT) || started > MAX_LISTEN {
                stop = true;
            }
            let settings = self.settings.borrow();
            if !stop
                && settings.speech_engine == "Local"
                && s.voiced_any
                && !s.partial_in_flight
                && s.last_partial.map_or(true, |t| t.elapsed() > Duration::from_millis(900))
                && transcribe::is_loaded(&settings.whisper_model)
            {
                if let Some(samples) = s.recorder.as_ref().map(|r| r.snapshot()) {
                    s.partial_in_flight = true;
                    s.last_partial = Some(Instant::now());
                    partial = Some((s.session, samples));
                }
            }
        }
        ui::render_clock(self);
        if stop {
            self.stop_listening();
            return;
        }
        if let Some((session, samples)) = partial {
            let model = self.settings.borrow().whisper_model.clone();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let text = transcribe::local(&samples, &model, true).ok().flatten().unwrap_or_default();
                let _ = tx.try_send(Msg::Partial(session, text));
            });
        }
    }

    // MARK: Window

    pub fn toggle_window(self: &Rc<Self>) {
        let recently_hidden = self.ui.borrow().hidden_at.is_some_and(|t| t.elapsed() < Duration::from_millis(600));
        if self.w.window.is_visible() || recently_hidden {
            self.hide_window();
        } else {
            self.open_window(false);
        }
    }

    pub fn open_window(self: &Rc<Self>, settings: bool) {
        {
            let mut u = self.ui.borrow_mut();
            u.showing_settings = settings;
            u.shown_at = Some(Instant::now());
            u.notice = None; // a leftover from an earlier attempt isn't news now
        }
        if settings {
            self.cancel_listening();
            ui::sync_settings(self);
        }
        self.render_now();
        ui::present_near_pointer(&self.w.window, ui::Placement::TopBar);
        self.panel_opened();
        // Look for a newer release in the background, if the last check was 2 hours ago or more.
        self.check_for_updates(false);
    }

    pub fn hide_window(self: &Rc<Self>) {
        if !self.w.window.is_visible() {
            return;
        }
        self.w.window.hide();
        {
            let mut u = self.ui.borrow_mut();
            u.hidden_at = Some(Instant::now());
            u.editing = None;
            u.capturing_hotkey = false;
        }
        self.panel_closed();
        self.render();
    }

    fn panel_opened(self: &Rc<Self>) {
        let (auto, settings_open, editing, reviewing) = {
            let u = self.ui.borrow();
            (self.settings.borrow().auto_listen, u.showing_settings, u.editing.is_some(), u.reviewing)
        };
        if auto && !settings_open && !editing && !reviewing && !self.is_listening() && !self.is_busy() {
            self.speech.borrow_mut().pause_to_finish = self.settings.borrow().pause_to_finish();
            self.start_listening();
            self.speech.borrow_mut().auto_started = self.is_listening();
        }
    }

    fn panel_closed(self: &Rc<Self>) {
        if self.is_listening() && !self.ui.borrow().hud_active {
            self.stop_listening();
        }
    }

    // MARK: Push-to-talk
    //
    // Hold: speak while holding, release to add.
    // Tap:  starts hands-free listening; it ends when you pause, press the shortcut again, or press Stop.

    fn hotkey_down(self: &Rc<Self>) {
        if self.ui.borrow().reviewing || self.ui.borrow().capturing_hotkey {
            return;
        }
        if self.is_listening() {
            self.ui.borrow_mut().press_ends_recording = true;
            self.stop_listening();
            return;
        }
        if self.is_busy() {
            return;
        }
        {
            let mut u = self.ui.borrow_mut();
            u.pressed_at = Some(Instant::now());
            u.hud_active = true;
            u.hud_message = None;
        }
        self.speech.borrow_mut().pause_to_finish = None; // no auto-stop while the key is held
        self.hud_show();
        self.start_listening();
        if !self.is_listening() && !self.is_busy() {
            let e = self.speech.borrow().error.clone().unwrap_or_else(|| "Couldn't start the microphone".into());
            self.finish_hud(&e, true);
        }
    }

    fn hotkey_up(self: &Rc<Self>) {
        if std::mem::take(&mut self.ui.borrow_mut().press_ends_recording) {
            return;
        }
        let Some(t) = self.ui.borrow_mut().pressed_at.take() else { return };
        self.speech.borrow_mut().pause_to_finish = self.settings.borrow().pause_to_finish();
        if t.elapsed() >= Duration::from_millis(350) {
            self.stop_listening(); // held: release adds the task
        }
        // A quick tap keeps listening hands-free.
    }

    /// `jot --listen` and the tray's "Start Listening": hands-free, with the bar.
    pub fn toggle_hands_free(self: &Rc<Self>) {
        if self.is_listening() {
            self.stop_listening();
            return;
        }
        if self.is_busy() || self.ui.borrow().reviewing {
            return;
        }
        {
            let mut u = self.ui.borrow_mut();
            u.hud_active = !self.w.window.is_visible();
            u.hud_message = None;
        }
        self.speech.borrow_mut().pause_to_finish = self.settings.borrow().pause_to_finish();
        if self.ui.borrow().hud_active {
            self.hud_show();
        }
        self.start_listening();
        if !self.is_listening() {
            let e = self.speech.borrow().error.clone().unwrap_or_else(|| "Couldn't start the microphone".into());
            self.finish_hud(&e, true);
        }
    }

    pub fn hud_stop(self: &Rc<Self>) {
        self.stop_listening();
    }

    pub fn hud_cancel(self: &Rc<Self>) {
        self.cancel_listening();
        self.cancel_review();
        self.hud_hide(0);
    }

    fn hud_show(self: &Rc<Self>) {
        self.hud_hide_gen.set(self.hud_hide_gen.get() + 1);
        self.render_now();
        ui::show_hud(&self.hud, false);
    }

    pub fn hud_hide(self: &Rc<Self>, after_ms: u64) {
        let gen = self.hud_hide_gen.get() + 1;
        self.hud_hide_gen.set(gen);
        let app = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(after_ms), move || {
            if app.hud_hide_gen.get() != gen {
                return;
            }
            app.hud.window.hide();
            let mut u = app.ui.borrow_mut();
            u.hud_active = false;
            u.hud_message = None;
            drop(u);
            app.render();
        });
    }

    fn finish_hud(self: &Rc<Self>, message: &str, error: bool) {
        if !self.ui.borrow().hud_active {
            return;
        }
        self.ui.borrow_mut().hud_message = Some((message.to_string(), error));
        self.render();
        self.hud_hide(if error { 2200 } else { 1400 });
    }

    // MARK: Review before adding

    fn finished_speaking(self: &Rc<Self>, text: String) {
        let t = text.trim().to_string();
        if self.settings.borrow().review_before_adding && !t.is_empty() {
            self.ui.borrow_mut().reviewing = true;
            ui::set_draft(self, &t);
            self.render_now();
            if self.ui.borrow().hud_active {
                self.hud_hide_gen.set(self.hud_hide_gen.get() + 1);
                ui::show_hud(&self.hud, true);
            } else {
                ui::focus_review(self);
            }
        } else {
            self.convert(&t);
        }
    }

    pub fn submit_draft(self: &Rc<Self>) {
        let t = ui::take_draft(self);
        self.ui.borrow_mut().reviewing = false;
        self.speech.borrow_mut().transcript.clear();
        if self.ui.borrow().hud_active {
            ui::show_hud(&self.hud, false); // stop taking keyboard focus
        }
        self.convert(&t);
    }

    pub fn cancel_review(self: &Rc<Self>) {
        let was_hud = {
            let mut u = self.ui.borrow_mut();
            u.reviewing = false;
            u.hud_active
        };
        ui::take_draft(self);
        self.speech.borrow_mut().transcript.clear();
        if was_hud {
            self.hud_hide(0);
        }
        self.render();
    }

    // MARK: Speech → tasks

    pub fn convert(self: &Rc<Self>, raw: &str) {
        let text = raw.trim().to_string();
        if text.is_empty() {
            let err = self.speech.borrow().error.clone();
            match err {
                Some(e) => self.finish_hud(&e, true),
                None => {
                    self.ui.borrow_mut().notice = Some("Didn't catch that. Try again.".into());
                    self.finish_hud("Didn't catch that", true);
                }
            }
            self.render();
            return;
        }
        {
            let mut u = self.ui.borrow_mut();
            if u.busy {
                return;
            }
            u.busy = true;
            u.notice = None;
        }
        self.render();
        let (provider, keys) = {
            let s = self.settings.borrow();
            (
                s.provider.clone(),
                parser::Keys {
                    groq: s.groq_api_key.trim().into(),
                    grok: s.grok_api_key.trim().into(),
                    claude: s.claude_api_key.trim().into(),
                    groq_model: s.groq_model.trim().into(),
                    grok_model: s.grok_model.trim().into(),
                },
            )
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // As above: a panic here must not leave Jot busy for good.
            let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parser::parse(&text, &provider, &keys)))
                .unwrap_or_else(|_| parser::Parsed { titles: parser::heuristic(&text), engine: "simple splitting" });
            let _ = tx.try_send(Msg::Parsed { spoken: text, titles: parsed.titles, engine: parsed.engine });
        });
    }

    fn parsed(self: &Rc<Self>, spoken: String, titles: Vec<String>, engine: &'static str) {
        self.ui.borrow_mut().busy = false;
        let now = Utc::now();
        let items: Vec<TaskItem> = titles
            .iter()
            .take(25)
            .enumerate()
            .map(|(i, t)| TaskItem::new(t, now + chrono::Duration::milliseconds(i as i64), Some(spoken.clone())))
            .collect();
        if items.is_empty() {
            self.ui.borrow_mut().notice = Some("No tasks found. Try again.".into());
            self.finish_hud("No tasks found", true);
            self.render();
            return;
        }
        eprintln!("jot: {} task(s) via {engine}", items.len());
        let ids: Vec<String> = items.iter().map(|t| t.id.clone()).collect();
        let first = items[0].title.clone();
        let n = items.len();
        self.store.borrow_mut().add(items);
        self.speech.borrow_mut().transcript.clear();
        self.finish_hud(&if n == 1 { first } else { format!("{n} tasks added") }, false);
        self.show_toast(
            if n == 1 { "Task added".into() } else { format!("{n} tasks added") },
            Some(Rc::new(move |app: &Rc<App>| app.store.borrow_mut().remove(&ids))),
        );
    }

    // MARK: Task actions

    pub fn toggle_task(self: &Rc<Self>, id: &str) {
        let Some(t) = self.store.borrow().get(id) else { return };
        let mut u = t.clone();
        u.done = !u.done;
        u.done_at = u.done.then(Utc::now);
        self.store.borrow_mut().upsert(u.clone());
        if u.done {
            self.show_toast("Completed".into(), Some(Rc::new(move |app: &Rc<App>| app.store.borrow_mut().upsert(t.clone()))));
        } else {
            self.render();
        }
    }

    pub fn delete_task(self: &Rc<Self>, id: &str) {
        let Some(t) = self.store.borrow().get(id) else { return };
        self.store.borrow_mut().remove(&[id.to_string()]);
        self.show_toast("Deleted".into(), Some(Rc::new(move |app: &Rc<App>| app.store.borrow_mut().upsert(t.clone()))));
    }

    pub fn begin_edit(self: &Rc<Self>, id: &str) {
        let mut u = self.ui.borrow_mut();
        u.editing = Some(id.to_string());
        u.selected = Some(id.to_string());
        drop(u);
        self.render();
    }

    pub fn commit_edit(self: &Rc<Self>, title: &str) {
        let Some(id) = self.ui.borrow_mut().editing.take() else { return };
        let v = title.trim();
        // Read first, in its own statement: an `if let` would keep the store borrowed through the block,
        // and saving below would then panic (and abort Jot, since it runs in a GTK callback).
        let current = self.store.borrow().get(&id);
        if let Some(mut t) = current {
            if !v.is_empty() && v != t.title {
                t.title = v.chars().take(200).collect();
                self.store.borrow_mut().upsert(t);
            }
        }
        self.render();
    }

    pub fn clear_completed(self: &Rc<Self>) {
        let gone: Vec<TaskItem> = self.store.borrow().tasks.iter().filter(|t| t.done).cloned().collect();
        if gone.is_empty() {
            return;
        }
        let ids: Vec<String> = gone.iter().map(|t| t.id.clone()).collect();
        self.store.borrow_mut().remove(&ids);
        self.show_toast(
            format!("Cleared {}", gone.len()),
            Some(Rc::new(move |app: &Rc<App>| app.store.borrow_mut().upsert_all(gone.clone()))),
        );
    }

    pub fn show_toast(self: &Rc<Self>, message: String, undo: Option<Rc<dyn Fn(&Rc<App>)>>) {
        let id = self.next_id();
        *self.toast.borrow_mut() = Some(Toast { id, message, undo });
        self.render();
        let app = self.clone();
        glib::timeout_add_local_once(Duration::from_secs(5), move || {
            if app.toast.borrow().as_ref().is_some_and(|t| t.id == id) {
                *app.toast.borrow_mut() = None;
                app.render();
            }
        });
    }

    pub fn undo_toast(self: &Rc<Self>) {
        let toast = self.toast.borrow_mut().take();
        if let Some(undo) = toast.and_then(|t| t.undo) {
            undo(self);
        }
        self.render();
    }

    /// IDs of the tasks currently on screen, top to bottom.
    pub fn visible_ids(&self) -> Vec<String> {
        let u = self.ui.borrow();
        let filter = if self.settings.borrow().show_done { u.filter } else { Filter::Pending };
        let query = if u.searching { u.query.clone() } else { String::new() };
        self.store
            .borrow()
            .groups(filter, &query)
            .into_iter()
            .flat_map(|g| g.items.into_iter().map(|t| t.id))
            .collect()
    }

    // MARK: Updates

    /// Looks for a newer release. `manual` (from Settings) checks even when automatic checks are off,
    /// and reports the outcome there.
    pub fn check_for_updates(self: &Rc<Self>, manual: bool) {
        if self.ui.borrow().updating || (!manual && self.ui.borrow().checking_update) {
            return;
        }
        if !manual {
            let s = self.settings.borrow();
            let since = Utc::now().timestamp() - s.last_update_check;
            // (A clock set back makes `since` negative: check then rather than wait.)
            if !s.check_updates || (0..UPDATE_INTERVAL.as_secs() as i64).contains(&since) {
                return;
            }
        }
        self.ui.borrow_mut().checking_update = true;
        if manual {
            self.ui.borrow_mut().update_status = Some(("Checking for updates…".into(), false));
            self.render();
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let event = match update::check() {
                Ok(release) => UpdateEvent::Found { release, manual },
                Err(error) => UpdateEvent::CheckFailed { error, manual },
            };
            let _ = tx.try_send(Msg::Update(event));
        });
    }

    /// Downloads and installs the newer release, then restarts Jot as it.
    pub fn install_update(self: &Rc<Self>) {
        let release = {
            let u = self.ui.borrow();
            if u.updating {
                return;
            }
            let Some(r) = u.update.clone() else { return };
            r
        };
        if release.bundle.is_none() || !update::can_install_in_place() {
            // Can't update this copy itself (no Linux download, or run from a build folder): show the release.
            let _ = gtk::show_uri_on_window(Some(&self.w.window), &release.page, gtk::current_event_time());
            return;
        }
        {
            let mut u = self.ui.borrow_mut();
            u.updating = true;
            u.update_status = Some((format!("Downloading Jot {}…", release.version), false));
        }
        self.render();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let installed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                update::install(&release, |p| {
                    let _ = tx2.try_send(Msg::Update(UpdateEvent::Progress(p)));
                })
            }))
            .unwrap_or_else(|_| Err("The update failed. Try again.".into()));
            let _ = tx.try_send(Msg::Update(match installed {
                Ok(path) => UpdateEvent::Installed(path),
                Err(e) => UpdateEvent::Failed(e),
            }));
        });
    }

    fn on_update(self: &Rc<Self>, event: UpdateEvent) {
        match event {
            UpdateEvent::Found { release, manual } => {
                {
                    let mut s = self.settings.borrow_mut();
                    s.last_update_check = Utc::now().timestamp();
                    s.save();
                }
                self.ui.borrow_mut().checking_update = false;
                let announce = release.as_ref().map(|r| r.version.clone()).filter(|v| {
                    let s = self.settings.borrow();
                    !manual && s.update_notified != *v
                });
                {
                    let mut u = self.ui.borrow_mut();
                    if manual {
                        u.update_status = release.is_none().then(|| ("Jot is up to date.".to_string(), false));
                    }
                    u.update = release;
                }
                if let Some(version) = announce {
                    {
                        let mut s = self.settings.borrow_mut();
                        s.update_notified = version.clone();
                        s.save();
                    }
                    update::notify(&version, self.tx.clone());
                }
            }
            UpdateEvent::CheckFailed { error, manual } => {
                // Not counted as a check: offline now, so try again on the next chance.
                self.ui.borrow_mut().checking_update = false;
                eprintln!("jot: update check failed: {error}");
                if manual {
                    let mut e = error;
                    if let Some(first) = e.get(..1) {
                        e = first.to_uppercase() + &e[1..];
                    }
                    self.ui.borrow_mut().update_status = Some((format!("Couldn't check for updates: {e}."), true));
                }
            }
            UpdateEvent::Progress(p) => {
                let mut u = self.ui.borrow_mut();
                let version = u.update.as_ref().map(|r| r.version.clone()).unwrap_or_default();
                u.update_status = Some((format!("Downloading Jot {version}… {p}%"), false));
            }
            UpdateEvent::Installed(path) => {
                eprintln!("jot: installed the update; restarting");
                match update::relaunch_after_exit(&path) {
                    Ok(()) => {
                        self.quit();
                        return;
                    }
                    Err(e) => {
                        eprintln!("jot: couldn't restart: {e}");
                        let mut u = self.ui.borrow_mut();
                        u.updating = false;
                        u.update = None;
                        u.update_status = Some(("Updated. Quit Jot and open it again to finish.".into(), false));
                    }
                }
            }
            UpdateEvent::Failed(e) => {
                eprintln!("jot: update failed: {e}");
                let mut u = self.ui.borrow_mut();
                u.updating = false;
                u.update_status = Some((e, true));
            }
            UpdateEvent::Install => {
                // Start first, and show Settings rather than the list, so opening doesn't start listening.
                self.install_update();
                self.open_window(true);
            }
        }
        self.render();
    }

    // MARK: Daily reminder

    fn check_reminder(&self) {
        let (enabled, minutes, last) = {
            let s = self.settings.borrow();
            (s.daily_reminder, s.reminder_minutes, s.last_reminder_day.clone())
        };
        let now = Local::now();
        let today = now.format("%Y-%m-%d").to_string();
        let mins = now.hour() * 60 + now.minute();
        // Fire once a day, within an hour of the chosen time (so a late login doesn't nag).
        if !enabled || last == today || mins < minutes || mins >= minutes.saturating_add(60) {
            return;
        }
        let pending = self.store.borrow().pending_titles();
        if pending.is_empty() {
            return;
        }
        {
            let mut s = self.settings.borrow_mut();
            s.last_reminder_day = today;
            s.save();
        }
        crate::reminders::notify(&pending, self.tx.clone());
    }
}

fn twelve_hour_clock() -> bool {
    use gtk::gio::prelude::*;
    let Some(source) = gtk::gio::SettingsSchemaSource::default() else { return false };
    if source.lookup("org.gnome.desktop.interface", true).is_none() {
        return false;
    }
    gtk::gio::Settings::new("org.gnome.desktop.interface").string("clock-format") == "12h"
}
