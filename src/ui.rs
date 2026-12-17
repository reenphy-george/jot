//! The window that drops down from the top bar, its settings page, and the push-to-talk bar.

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use crate::app::App;
use crate::paths;
use crate::settings::{PROVIDERS, WHISPER_MODELS};
use crate::store::{row_time, Filter, TaskItem};
use crate::update;

const PANEL_W: i32 = 380;
const PANEL_H: i32 = 640;
const SHADOW: i32 = 12;

pub fn load_css() {
    let css = gtk::CssProvider::new();
    if let Err(e) = css.load_from_data(include_str!("style.css").as_bytes()) {
        eprintln!("jot: stylesheet error: {e}");
    }
    if let Some(screen) = gdk::Screen::default() {
        gtk::StyleContext::add_provider_for_screen(&screen, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

// MARK: Widgets

pub struct Widgets {
    pub window: gtk::Window,
    frame: gtk::Box,
    title: gtk::Label,
    subtitle: gtk::Label,
    search_btn: gtk::Button,
    search_icon: gtk::Image,
    gear_btn: gtk::Button,
    gear_icon: gtk::Image,
    update_bar: gtk::Box,
    update_label: gtk::Label,
    update_btn: gtk::Button,
    pages: gtk::Stack,
    top: gtk::Stack,
    typed: gtk::Entry,
    mic_btn: gtk::Button,
    error_row: gtk::Box,
    error_label: gtk::Label,
    error_retry: gtk::Button,
    listen_stop: gtk::Button,
    listen_stop_stack: gtk::Stack,
    pub waveform: gtk::DrawingArea,
    clock: gtk::Label,
    transcript: gtk::Label,
    review_view: gtk::TextView,
    review_add: gtk::Button,
    review_cancel: gtk::Button,
    search_entry: gtk::Entry,
    tabs: gtk::Box,
    tab_buttons: Vec<gtk::Button>,
    list_stack: gtk::Stack,
    scroller: gtk::ScrolledWindow,
    list_box: gtk::Box,
    empty_icon: gtk::Image,
    empty_title: gtk::Label,
    toast_revealer: gtk::Revealer,
    toast_label: gtk::Label,
    toast_undo: gtk::Button,
    s: SettingsWidgets,
    settings_scroller: gtk::ScrolledWindow,
    /// What the list shows, to skip rebuilding it when nothing changed.
    list_signature: RefCell<String>,
    rows: RefCell<Vec<(String, gtk::EventBox)>>,
}

struct SettingsWidgets {
    auto_listen: gtk::Switch,
    stop_on_pause: gtk::Switch,
    review: gtk::Switch,
    show_done: gtk::Switch,
    show_count: gtk::Switch,
    hotkey_btn: gtk::Button,
    hotkey_note: gtk::Label,
    reminder: gtk::Switch,
    hour: gtk::SpinButton,
    minute: gtk::SpinButton,
    login: gtk::Switch,
    login_error: gtk::Label,
    engine: gtk::ComboBoxText,
    model: gtk::ComboBoxText,
    model_row: gtk::Box,
    model_status: gtk::Label,
    speech_note: gtk::Label,
    provider: gtk::ComboBoxText,
    groq_rows: gtk::Box,
    groq_key: gtk::Entry,
    groq_model: gtk::Entry,
    grok_rows: gtk::Box,
    grok_key: gtk::Entry,
    grok_model: gtk::Entry,
    claude_rows: gtk::Box,
    claude_key: gtk::Entry,
    key_link: gtk::Button,
    check_updates: gtk::Switch,
    check_now: gtk::Button,
    update_note: gtk::Label,
    show_file: gtk::Button,
    quit: gtk::Button,
}

pub struct Hud {
    pub window: gtk::Window,
    frame: gtk::Box,
    pub waveform: gtk::DrawingArea,
    top: gtk::Stack,
    stop: gtk::Button,
    stop_stack: gtk::Stack,
    cancel: gtk::Button,
    msg_icon: gtk::Image,
    msg_label: gtk::Label,
    bottom: gtk::Stack,
    transcript: gtk::Label,
    review_view: gtk::TextView,
    review_add: gtk::Button,
    review_cancel: gtk::Button,
}

// MARK: Small builders

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    for c in classes {
        l.style_context().add_class(c);
    }
    l
}

fn icon(name: &str, px: i32) -> gtk::Image {
    let i = gtk::Image::from_icon_name(Some(name), gtk::IconSize::Button);
    i.set_pixel_size(px);
    i
}

fn icon_button(name: &str, px: i32, w: i32, h: i32, tip: &str) -> (gtk::Button, gtk::Image) {
    let b = gtk::Button::new();
    let i = icon(name, px);
    b.add(&i);
    b.set_size_request(w, h);
    b.set_valign(gtk::Align::Center);
    b.set_tooltip_text(Some(tip));
    b.set_can_focus(false);
    (b, i)
}

fn add_class(w: &impl IsA<gtk::Widget>, c: &str) {
    w.style_context().add_class(c);
}

fn set_class(w: &impl IsA<gtk::Widget>, c: &str, on: bool) {
    let sc = w.style_context();
    if on { sc.add_class(c) } else { sc.remove_class(c) }
}

fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn clear(container: &gtk::Box) {
    for c in container.children() {
        container.remove(&c);
    }
}

fn transparent_window(app: &gtk::Application, title: &str) -> gtk::Window {
    let w = gtk::Window::new(gtk::WindowType::Toplevel);
    w.set_application(Some(app));
    w.set_title(title);
    w.set_decorated(false);
    w.set_resizable(false);
    w.set_skip_taskbar_hint(true);
    w.set_skip_pager_hint(true);
    w.set_keep_above(true);
    w.set_type_hint(gdk::WindowTypeHint::Utility);
    w.set_icon_name(Some("jot"));
    add_class(&w, "jot-window");
    add_class(&w, "jot");
    if let Some(visual) = WidgetExt::screen(&w).and_then(|s| s.rgba_visual()) {
        w.set_visual(Some(&visual));
    }
    w.set_app_paintable(true);
    w
}

fn stop_square(px: i32) -> gtk::Box {
    let sq = hbox(0);
    add_class(&sq, "stop-square");
    sq.set_size_request(px, px);
    sq.set_halign(gtk::Align::Center);
    sq.set_valign(gtk::Align::Center);
    sq
}

fn stop_button(size: i32, square: i32) -> (gtk::Button, gtk::Stack) {
    let b = gtk::Button::new();
    add_class(&b, "accent");
    b.set_size_request(size, size);
    b.set_valign(gtk::Align::Center);
    b.set_can_focus(false);
    let stack = gtk::Stack::new();
    stack.add_named(&stop_square(square), "stop");
    let spinner = gtk::Spinner::new();
    spinner.start();
    stack.add_named(&spinner, "busy");
    b.add(&stack);
    (b, stack)
}

fn review_editor() -> (gtk::Box, gtk::TextView, gtk::Button, gtk::Button) {
    let col = vbox(8);
    let field = vbox(0);
    add_class(&field, "field");
    add_class(&field, "active");
    let view = gtk::TextView::new();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_accepts_tab(false);
    view.set_margin_top(10);
    view.set_margin_bottom(10);
    view.set_margin_start(10);
    view.set_margin_end(10);
    view.set_size_request(-1, 44);
    field.add(&view);
    col.add(&field);
    let actions = hbox(8);
    actions.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label("Cancel");
    add_class(&cancel, "quiet");
    cancel.set_size_request(-1, 28);
    let add = gtk::Button::with_label("Add");
    add_class(&add, "accent");
    add.set_size_request(56, 28);
    add.style_context().add_class("small-accent");
    actions.add(&cancel);
    actions.add(&add);
    col.add(&actions);
    (col, view, add, cancel)
}

fn draw_wave(levels: &[f32], cr: &gtk::cairo::Context, height: f64) {
    const SLOTS: usize = 22;
    let offset = SLOTS.saturating_sub(levels.len());
    for i in 0..SLOTS {
        let live = i >= offset;
        let h = if live { (4.0 + levels[i - offset] as f64 * 24.0).clamp(4.0, 28.0) } else { 6.0 };
        let (r, g, b) = if live { (0.94, 0.47, 0.29) } else { (0.35, 0.36, 0.38) };
        cr.set_source_rgb(r, g, b);
        let x = i as f64 * 6.0;
        let y = (height - h) / 2.0;
        rounded_rect(cr, x, y, 3.0, h, 1.5);
        let _ = cr.fill();
    }
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

fn waveform(height: i32) -> gtk::DrawingArea {
    let d = gtk::DrawingArea::new();
    d.set_size_request(22 * 6, height);
    d.set_hexpand(true);
    d
}

// Settings building blocks

fn section(title: &str, rows: &[gtk::Widget], footer: Option<&gtk::Label>) -> gtk::Box {
    let col = vbox(6);
    if !title.is_empty() {
        let t = label(title, &["section-title"]);
        t.set_margin_start(4);
        col.add(&t);
    }
    let card = vbox(0);
    add_class(&card, "section");
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            card.add(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        card.add(r);
    }
    col.add(&card);
    if let Some(f) = footer {
        f.set_margin_start(4);
        f.set_line_wrap(true);
        f.set_max_width_chars(44);
        col.add(f);
    }
    col
}

fn row_with(title: &str, w: &impl IsA<gtk::Widget>) -> gtk::Box {
    let r = hbox(10);
    add_class(&r, "section-row");
    let l = label(title, &[]);
    l.set_hexpand(true);
    r.add(&l);
    w.as_ref().set_valign(gtk::Align::Center);
    r.add(w);
    r
}

fn switch_row(title: &str) -> (gtk::Box, gtk::Switch) {
    let s = gtk::Switch::new();
    s.set_can_focus(false);
    (row_with(title, &s), s)
}

fn combo(items: &[&str]) -> gtk::ComboBoxText {
    let c = gtk::ComboBoxText::new();
    for i in items {
        c.append(Some(i), i);
    }
    c.set_can_focus(false);
    c
}

/// A labelled text field; `secret` hides the text, with an eye icon to show it.
fn key_field(title: &str, secret: bool) -> (gtk::Box, gtk::Entry) {
    let col = vbox(6);
    add_class(&col, "section-row");
    col.add(&label(title, &["sub"]));
    let e = gtk::Entry::new();
    add_class(&e, "field-small");
    add_class(&e, "mono");
    e.set_size_request(-1, 32);
    if secret {
        e.set_visibility(false);
        e.set_icon_from_icon_name(gtk::EntryIconPosition::Secondary, Some("view-reveal-symbolic"));
        e.set_icon_tooltip_text(gtk::EntryIconPosition::Secondary, Some("Show"));
        e.connect_icon_press(|e, _, _| {
            let show = !EntryExt::is_visible(e);
            e.set_visibility(show);
            e.set_icon_from_icon_name(
                gtk::EntryIconPosition::Secondary,
                Some(if show { "view-conceal-symbolic" } else { "view-reveal-symbolic" }),
            );
            e.set_icon_tooltip_text(gtk::EntryIconPosition::Secondary, Some(if show { "Hide" } else { "Show" }));
        });
    }
    col.add(&e);
    (col, e)
}

fn row_button(text: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    add_class(&b, "row-button");
    if let Some(l) = b.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
        l.set_xalign(0.0);
    }
    b.set_can_focus(false);
    b
}

// MARK: Build

pub fn build_window(app: &gtk::Application) -> Widgets {
    let window = transparent_window(app, "Jot");
    window.set_default_size(PANEL_W + SHADOW * 2, PANEL_H + SHADOW * 2);
    window.set_size_request(PANEL_W + SHADOW * 2, PANEL_H + SHADOW * 2);

    let overlay = gtk::Overlay::new();
    overlay.set_margin_top(SHADOW);
    overlay.set_margin_bottom(SHADOW);
    overlay.set_margin_start(SHADOW);
    overlay.set_margin_end(SHADOW);
    window.add(&overlay);

    let frame = vbox(14);
    add_class(&frame, "jot-frame");
    frame.set_size_request(PANEL_W, PANEL_H);
    overlay.add(&frame);

    let inner = vbox(14);
    inner.set_margin_top(16);
    inner.set_margin_bottom(0);
    inner.set_margin_start(16);
    inner.set_margin_end(16);
    inner.set_vexpand(true);
    frame.add(&inner);

    // Header
    let header = hbox(0);
    let titles = vbox(2);
    let title = label("Jot", &["title"]);
    let subtitle = label("", &["sub"]);
    titles.add(&title);
    titles.add(&subtitle);
    titles.set_hexpand(true);
    header.add(&titles);
    let (search_btn, search_icon) = icon_button("system-search-symbolic", 15, 32, 36, "Search (Ctrl+F)");
    let (gear_btn, gear_icon) = icon_button("emblem-system-symbolic", 16, 36, 36, "Settings");
    header.add(&search_btn);
    header.add(&gear_btn);
    inner.add(&header);

    // "A new version is available": shown on every page until it's installed.
    let update_bar = hbox(8);
    add_class(&update_bar, "update-bar");
    let update_icon = icon("software-update-available-symbolic", 14);
    add_class(&update_icon, "orange-text");
    update_bar.add(&update_icon);
    let update_label = label("", &["small"]);
    update_label.set_hexpand(true);
    update_label.set_line_wrap(true);
    update_label.set_max_width_chars(34);
    update_bar.add(&update_label);
    let update_btn = gtk::Button::with_label("Update");
    add_class(&update_btn, "accent");
    update_btn.set_size_request(68, 28);
    update_btn.set_valign(gtk::Align::Center);
    update_btn.set_can_focus(false);
    update_bar.add(&update_btn);
    inner.add(&update_bar);

    let pages = gtk::Stack::new();
    pages.set_vexpand(true);
    pages.set_vhomogeneous(false);
    inner.add(&pages);

    // Main page
    let main = vbox(14);
    pages.add_named(&main, "main");

    let top = gtk::Stack::new();
    top.set_vhomogeneous(false);
    top.set_interpolate_size(true);
    main.add(&top);

    // Input bar
    let input = vbox(6);
    let bar = hbox(8);
    add_class(&bar, "field");
    let typed = gtk::Entry::new();
    typed.set_placeholder_text(Some("Jot it down…"));
    typed.set_hexpand(true);
    typed.set_margin_start(14);
    typed.set_size_request(-1, 32);
    bar.add(&typed);
    let mic_btn = gtk::Button::new();
    add_class(&mic_btn, "accent");
    mic_btn.add(&icon("audio-input-microphone-symbolic", 16));
    mic_btn.set_size_request(40, 40);
    mic_btn.set_margin_top(6);
    mic_btn.set_margin_bottom(6);
    mic_btn.set_margin_end(6);
    mic_btn.set_tooltip_text(Some("Start listening"));
    mic_btn.set_can_focus(false);
    bar.add(&mic_btn);
    input.add(&bar);
    let error_row = hbox(6);
    error_row.set_margin_start(4);
    let warn = icon("dialog-warning-symbolic", 12);
    add_class(&warn, "orange-text");
    error_row.add(&warn);
    let error_label = label("", &["error-text"]);
    error_label.set_line_wrap(true);
    error_label.set_max_width_chars(36);
    error_row.add(&error_label);
    let error_retry = gtk::Button::with_label("Try again");
    add_class(&error_retry, "plain-link");
    error_retry.set_can_focus(false);
    error_retry.set_valign(gtk::Align::Start);
    error_row.add(&error_retry);
    input.add(&error_row);
    top.add_named(&input, "input");

    // Listening card
    let listen_card = vbox(12);
    add_class(&listen_card, "field");
    add_class(&listen_card, "active");
    add_class(&listen_card, "glow");
    let lrow = hbox(12);
    lrow.set_margin_top(14);
    lrow.set_margin_start(14);
    lrow.set_margin_end(14);
    let (listen_stop, listen_stop_stack) = stop_button(40, 11);
    listen_stop.set_tooltip_text(Some("Stop and add (Return)"));
    lrow.add(&listen_stop);
    let waveform_main = waveform(28);
    lrow.add(&waveform_main);
    let clock = label("0:00", &["orange-text", "small"]);
    lrow.add(&clock);
    listen_card.add(&lrow);
    let transcript = label("Listening…", &[]);
    transcript.set_line_wrap(true);
    transcript.set_line_wrap_mode(gtk::pango::WrapMode::WordChar);
    transcript.set_max_width_chars(40);
    transcript.set_margin_start(14);
    transcript.set_margin_end(14);
    transcript.set_margin_bottom(14);
    add_class(&transcript, "listen-text");
    listen_card.add(&transcript);
    top.add_named(&listen_card, "listening");

    // Review before adding
    let (review_box, review_view, review_add, review_cancel) = review_editor();
    top.add_named(&review_box, "review");

    // Search
    let search_bar = hbox(8);
    add_class(&search_bar, "field");
    search_bar.set_size_request(-1, 44);
    let sicon = icon("system-search-symbolic", 13);
    add_class(&sicon, "faint");
    sicon.set_margin_start(14);
    search_bar.add(&sicon);
    let search_entry = gtk::Entry::new();
    search_entry.set_placeholder_text(Some("Search"));
    search_entry.set_hexpand(true);
    search_entry.set_margin_end(14);
    search_bar.add(&search_entry);
    top.add_named(&search_bar, "search");

    // Tabs
    let tabs = hbox(2);
    add_class(&tabs, "tabs");
    tabs.set_homogeneous(true);
    let mut tab_buttons = Vec::new();
    for _ in Filter::ALL {
        let b = gtk::Button::with_label("");
        b.set_can_focus(false);
        tabs.add(&b);
        tab_buttons.push(b);
    }
    main.add(&tabs);

    // List or empty state
    let list_stack = gtk::Stack::new();
    list_stack.set_vexpand(true);
    let scroller = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let list_box = vbox(14);
    list_box.set_margin_bottom(56);
    scroller.add(&list_box);
    list_stack.add_named(&scroller, "list");
    let empty = vbox(10);
    empty.set_valign(gtk::Align::Center);
    empty.set_halign(gtk::Align::Center);
    empty.set_margin_bottom(80);
    let badge = vbox(0);
    add_class(&badge, "empty-badge");
    badge.set_halign(gtk::Align::Center);
    let empty_icon = icon("object-select-symbolic", 20);
    empty_icon.set_valign(gtk::Align::Center);
    empty_icon.set_vexpand(true);
    badge.add(&empty_icon);
    empty.add(&badge);
    let empty_title = label("You're all caught up", &["empty-title"]);
    empty_title.set_xalign(0.5);
    empty.add(&empty_title);
    list_stack.add_named(&empty, "empty");
    main.add(&list_stack);

    // Settings page
    let (settings_page, s) = build_settings();
    pages.add_named(&settings_page, "settings");

    // Toast
    let toast_revealer = gtk::Revealer::new();
    toast_revealer.set_transition_type(gtk::RevealerTransitionType::SlideUp);
    toast_revealer.set_transition_duration(180);
    toast_revealer.set_halign(gtk::Align::Center);
    toast_revealer.set_valign(gtk::Align::End);
    toast_revealer.set_margin_bottom(14);
    let toast = hbox(12);
    add_class(&toast, "toast");
    let toast_label = label("", &[]);
    toast.add(&toast_label);
    let toast_undo = gtk::Button::with_label("Undo");
    toast_undo.set_can_focus(false);
    toast.add(&toast_undo);
    toast_revealer.add(&toast);
    overlay.add_overlay(&toast_revealer);

    overlay.show_all();

    Widgets {
        window,
        frame,
        title,
        subtitle,
        search_btn,
        search_icon,
        gear_btn,
        gear_icon,
        update_bar,
        update_label,
        update_btn,
        pages,
        top,
        typed,
        mic_btn,
        error_row,
        error_label,
        error_retry,
        listen_stop,
        listen_stop_stack,
        waveform: waveform_main,
        clock,
        transcript,
        review_view,
        review_add,
        review_cancel,
        search_entry,
        tabs,
        tab_buttons,
        list_stack,
        scroller,
        list_box,
        empty_icon,
        empty_title,
        toast_revealer,
        toast_label,
        toast_undo,
        s,
        settings_scroller: settings_page.clone(),
        list_signature: RefCell::new(String::new()),
        rows: RefCell::new(Vec::new()),
    }
}

fn build_settings() -> (gtk::ScrolledWindow, SettingsWidgets) {
    let scroller = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let col = vbox(18);
    col.set_margin_bottom(16);
    scroller.add(&col);

    // Listening
    let (r1, auto_listen) = switch_row("Listen when opened");
    let (r2, stop_on_pause) = switch_row("Stop when I pause");
    let (r3, review) = switch_row("Review before adding");
    let (r4, show_done) = switch_row("Show completed tasks");
    let (r5, show_count) = switch_row("Show count in top bar");
    let hotkey_btn = gtk::Button::with_label("Ctrl+Alt+Space");
    add_class(&hotkey_btn, "key-button");
    hotkey_btn.set_can_focus(false);
    let r6 = row_with("Push-to-talk shortcut", &hotkey_btn);
    let hotkey_note = label("", &["caption"]);
    col.add(&section("", &[r1.upcast(), r2.upcast(), r3.upcast(), r4.upcast(), r5.upcast(), r6.upcast()], Some(&hotkey_note)));

    // Daily reminder
    let (r7, reminder) = switch_row("Daily reminder");
    let time = hbox(4);
    let hour = gtk::SpinButton::with_range(0.0, 23.0, 1.0);
    let minute = gtk::SpinButton::with_range(0.0, 59.0, 1.0);
    for s in [&hour, &minute] {
        s.set_can_focus(false);
        s.set_wrap(true);
        s.set_numeric(true);
        s.set_width_chars(2);
    }
    minute.connect_output(|s| {
        s.set_text(&format!("{:02}", s.value() as i32));
        glib::Propagation::Stop
    });
    time.add(&hour);
    time.add(&label(":", &[]));
    time.add(&minute);
    let r8 = row_with("Time", &time);
    let reminder_note = label("Lists all pending tasks.", &["caption"]);
    col.add(&section("", &[r7.upcast(), r8.upcast()], Some(&reminder_note)));

    // Startup
    let (r9, login) = switch_row("Open at login");
    let login_error = label("", &["caption", "orange-text"]);
    login_error.set_no_show_all(true);
    col.add(&section("", &[r9.upcast()], Some(&login_error)));

    // Speech
    let engine = combo(&["On this computer", "Groq (cloud)"]);
    let r10 = row_with("Transcription", &engine);
    let model = combo(&WHISPER_MODELS.iter().map(|(_, l)| *l).collect::<Vec<_>>());
    let model_row = row_with("Model", &model);
    let model_status = label("", &["caption"]);
    model_status.set_no_show_all(true);
    let speech_note = label("", &["caption"]);
    let speech = section("Speech", &[r10.upcast(), model_row.clone().upcast()], Some(&speech_note));
    speech.add(&model_status);
    model_status.set_margin_start(4);
    col.add(&speech);

    // Task formatting
    let provider = combo(&PROVIDERS);
    let r11 = row_with("Provider", &provider);
    let groq_rows = vbox(0);
    let (k, groq_key) = key_field("API key", true);
    groq_rows.add(&k);
    let (m, groq_model) = key_field("Model", false);
    groq_rows.add(&m);
    let grok_rows = vbox(0);
    let (k, grok_key) = key_field("API key", true);
    grok_rows.add(&k);
    let (m, grok_model) = key_field("Model", false);
    grok_rows.add(&m);
    let claude_rows = vbox(0);
    let (k, claude_key) = key_field("API key", true);
    claude_rows.add(&k);
    let keys = vbox(0);
    keys.add(&groq_rows);
    keys.add(&grok_rows);
    keys.add(&claude_rows);
    let provider_note = label(
        "If this one fails, any other saved key is tried next. With no key saved, sentences are split simply.",
        &["caption"],
    );
    let formatting = section("Task formatting", &[r11.upcast(), keys.upcast()], Some(&provider_note));
    let key_link = gtk::Button::with_label("");
    add_class(&key_link, "plain-link");
    key_link.set_halign(gtk::Align::Start);
    key_link.set_margin_start(4);
    key_link.set_can_focus(false);
    formatting.add(&key_link);
    col.add(&formatting);

    // Updates
    let (r12, check_updates) = switch_row("Check for updates");
    let check_now = row_button("Check for Updates");
    let update_note = label("", &["caption"]);
    col.add(&section("Updates", &[r12.upcast(), check_now.clone().upcast()], Some(&update_note)));

    // Other
    let show_file = row_button("Show Tasks File");
    let quit = row_button("Quit Jot");
    add_class(&quit, "danger");
    let version = label(&format!("Version {}", env!("CARGO_PKG_VERSION")), &["caption"]);
    col.add(&section("", &[show_file.clone().upcast(), quit.clone().upcast()], Some(&version)));

    // GTK changes dropdowns and number fields when the mouse wheel passes over them.
    // Scroll the page instead, so settings never change by accident.
    let wheel_scrolls_page = |w: &gtk::Widget| {
        let adj = scroller.vadjustment();
        w.connect_scroll_event(move |_, ev| {
            let step = 48.0;
            let dy = match ev.direction() {
                gdk::ScrollDirection::Up => -step,
                gdk::ScrollDirection::Down => step,
                gdk::ScrollDirection::Smooth => ev.delta().1 * step,
                _ => 0.0,
            };
            // max/min rather than clamp: clamp panics (and aborts Jot) if the page is taller than its content.
            adj.set_value((adj.value() + dy).min(adj.upper() - adj.page_size()).max(adj.lower()));
            glib::Propagation::Stop
        });
    };
    for w in [engine.upcast_ref::<gtk::Widget>(), model.upcast_ref(), provider.upcast_ref(), hour.upcast_ref(), minute.upcast_ref()] {
        wheel_scrolls_page(w);
    }

    scroller.show_all();
    (
        scroller,
        SettingsWidgets {
            auto_listen,
            stop_on_pause,
            review,
            show_done,
            show_count,
            hotkey_btn,
            hotkey_note,
            reminder,
            hour,
            minute,
            login,
            login_error,
            engine,
            model,
            model_row,
            model_status,
            speech_note,
            provider,
            groq_rows,
            groq_key,
            groq_model,
            grok_rows,
            grok_key,
            grok_model,
            claude_rows,
            claude_key,
            key_link,
            check_updates,
            check_now,
            update_note,
            show_file,
            quit,
        },
    )
}

pub fn build_hud(app: &gtk::Application) -> Hud {
    let window = transparent_window(app, "Jot listening");
    window.set_accept_focus(false);
    window.set_type_hint(gdk::WindowTypeHint::Notification);

    let frame = vbox(10);
    add_class(&frame, "jot-frame");
    add_class(&frame, "hud-frame");
    frame.set_size_request(420, -1);
    frame.set_margin_top(8);
    frame.set_margin_bottom(SHADOW + 4);
    frame.set_margin_start(SHADOW + 8);
    frame.set_margin_end(SHADOW + 8);
    window.add(&frame);

    let top = gtk::Stack::new();
    top.set_vhomogeneous(false);
    let controls = hbox(12);
    let (stop, stop_stack) = stop_button(34, 10);
    stop.set_tooltip_text(Some("Stop and add"));
    controls.add(&stop);
    let wave = waveform(24);
    controls.add(&wave);
    let (cancel, _) = icon_button("window-close-symbolic", 12, 24, 24, "Cancel");
    add_class(&cancel, "faint");
    controls.add(&cancel);
    top.add_named(&controls, "controls");

    let message = hbox(12);
    let msg_icon = icon("object-select-symbolic", 18);
    message.add(&msg_icon);
    let msg_label = label("", &["hud-message"]);
    msg_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    msg_label.set_max_width_chars(44);
    msg_label.set_hexpand(true);
    message.add(&msg_label);
    top.add_named(&message, "message");

    let review_head = hbox(12);
    let pencil = icon("document-edit-symbolic", 13);
    add_class(&pencil, "orange-text");
    review_head.add(&pencil);
    review_head.add(&label("Check and fix, then press Return", &["sub"]));
    top.add_named(&review_head, "review");
    frame.add(&top);

    let bottom = gtk::Stack::new();
    bottom.set_vhomogeneous(false);
    let transcript = label("Listening…", &[]);
    transcript.set_lines(2);
    transcript.set_line_wrap(true);
    transcript.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    transcript.set_max_width_chars(48);
    bottom.add_named(&transcript, "transcript");
    let (review_box, review_view, review_add, review_cancel) = review_editor();
    bottom.add_named(&review_box, "review");
    bottom.add_named(&vbox(0), "none");
    frame.add(&bottom);

    frame.show_all();
    Hud { window, frame, waveform: wave, top, stop, stop_stack, cancel, msg_icon, msg_label, bottom, transcript, review_view, review_add, review_cancel }
}

// MARK: Signals

pub fn connect(app: &Rc<App>) {
    let w = &app.w;
    let wk = || Rc::downgrade(app);

    macro_rules! on {
        ($widget:expr, $signal:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {{
            let weak = wk();
            $widget.$signal(move |$($arg),*| {
                if let Some($app) = weak.upgrade() {
                    $body
                }
            });
        }};
    }

    // Waveforms
    for (area, hud) in [(&w.waveform, false), (&app.hud.waveform, true)] {
        let weak = wk();
        area.connect_draw(move |da, cr| {
            if let Some(app) = weak.upgrade() {
                let levels: Vec<f32> = app.speech.borrow().levels.iter().copied().collect();
                let _ = hud;
                draw_wave(&levels, cr, da.allocated_height() as f64);
            }
            glib::Propagation::Stop
        });
    }

    // Header
    on!(w.search_btn, connect_clicked, |app, _b| {
        let searching = {
            let mut u = app.ui.borrow_mut();
            u.searching = !u.searching;
            if !u.searching {
                u.query.clear();
            }
            u.searching
        };
        if searching {
            app.cancel_listening();
            app.w.search_entry.set_text("");
            app.render_now();
            app.w.search_entry.grab_focus();
        } else {
            app.render();
        }
    });
    on!(w.gear_btn, connect_clicked, |app, _b| {
        let open = {
            let mut u = app.ui.borrow_mut();
            u.showing_settings = !u.showing_settings;
            u.capturing_hotkey = false;
            u.showing_settings
        };
        if open {
            app.cancel_listening();
            sync_settings(&app);
        }
        app.render();
    });

    // Input
    on!(w.typed, connect_activate, |app, e| {
        let t = e.text().to_string();
        e.set_text("");
        app.convert(&t);
    });
    on!(w.mic_btn, connect_clicked, |app, _b| app.toggle_listening());
    on!(w.error_retry, connect_clicked, |app, _b| app.toggle_listening());
    on!(w.listen_stop, connect_clicked, |app, _b| {
        if !app.is_busy() {
            app.toggle_listening();
        }
    });
    on!(w.search_entry, connect_changed, |app, e| {
        app.ui.borrow_mut().query = e.text().to_string();
        app.render();
    });

    // Review (panel and bar)
    for (view, add, cancel) in [
        (&w.review_view, &w.review_add, &w.review_cancel),
        (&app.hud.review_view, &app.hud.review_add, &app.hud.review_cancel),
    ] {
        on!(add, connect_clicked, |app, _b| app.submit_draft());
        on!(cancel, connect_clicked, |app, _b| app.cancel_review());
        let weak = wk();
        view.connect_key_press_event(move |_, ev| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            let key = ev.keyval();
            if (key == gdk::keys::constants::Return || key == gdk::keys::constants::KP_Enter)
                && !ev.state().contains(gdk::ModifierType::SHIFT_MASK)
            {
                app.submit_draft();
                return glib::Propagation::Stop;
            }
            if key == gdk::keys::constants::Escape {
                app.cancel_review();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        let weak = wk();
        view.buffer().unwrap().connect_changed(move |b| {
            if let Some(app) = weak.upgrade() {
                let empty = b.char_count() == 0 || buffer_text(b).trim().is_empty();
                app.w.review_add.set_sensitive(!empty);
                app.hud.review_add.set_sensitive(!empty);
            }
        });
    }

    // Tabs
    for (i, b) in w.tab_buttons.iter().enumerate() {
        on!(b, connect_clicked, |app, _b| {
            app.ui.borrow_mut().filter = Filter::ALL[i];
            app.render();
        });
    }

    // Toast
    on!(w.toast_undo, connect_clicked, |app, _b| app.undo_toast());

    // Update banner
    on!(w.update_btn, connect_clicked, |app, _b| app.install_update());

    // Push-to-talk bar
    on!(app.hud.stop, connect_clicked, |app, _b| {
        if !app.is_busy() {
            app.hud_stop();
        }
    });
    on!(app.hud.cancel, connect_clicked, |app, _b| app.hud_cancel());

    // Hide when you click away, like a menu.
    {
        let weak = wk();
        w.window.connect_focus_out_event(move |win, _| {
            let Some(app) = weak.upgrade() else { return glib::Propagation::Proceed };
            let ignore = {
                let u = app.ui.borrow();
                u.menu_open || u.shown_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(400))
            };
            if !ignore {
                let win = win.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
                    if !win.is_active() && !app.ui.borrow().menu_open {
                        app.hide_window();
                    }
                });
            }
            glib::Propagation::Proceed
        });
    }

    // Keyboard
    {
        let weak = wk();
        w.window.connect_key_press_event(move |win, ev| match weak.upgrade() {
            Some(app) => handle_key(&app, win, ev),
            None => glib::Propagation::Proceed,
        });
    }

    connect_settings(app);
}

fn handle_key(app: &Rc<App>, win: &gtk::Window, ev: &gdk::EventKey) -> glib::Propagation {
    use gdk::keys::constants as k;
    let key = ev.keyval();
    let mods = ev.state()
        & (gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::MOD1_MASK
            | gdk::ModifierType::SHIFT_MASK
            | gdk::ModifierType::SUPER_MASK);

    // Choosing a new push-to-talk shortcut.
    if app.ui.borrow().capturing_hotkey {
        if key == k::Escape {
            app.ui.borrow_mut().capturing_hotkey = false;
        } else if !is_modifier(&key) {
            let wanted = mods - gdk::ModifierType::SHIFT_MASK;
            if wanted.is_empty() {
                app.ui.borrow_mut().hotkey_error = Some("Include Ctrl, Alt or Super in the shortcut.".into());
            } else {
                let name = gtk::accelerator_name(*key.to_lower(), mods).map(|s| s.to_string()).unwrap_or_default();
                {
                    let mut s = app.settings.borrow_mut();
                    s.hotkey = name;
                    s.save();
                }
                app.ui.borrow_mut().capturing_hotkey = false;
                app.start_hotkey();
            }
        }
        app.render();
        return glib::Propagation::Stop;
    }

    if mods == gdk::ModifierType::CONTROL_MASK && (key == k::f || key == k::F) {
        app.w.search_btn.clicked();
        return glib::Propagation::Stop;
    }

    if key == k::Escape {
        let (editing, reviewing, searching, settings) = {
            let u = app.ui.borrow();
            (u.editing.is_some(), u.reviewing, u.searching, u.showing_settings)
        };
        if app.is_listening() {
            app.cancel_listening();
        } else if editing {
            app.ui.borrow_mut().editing = None;
        } else if reviewing {
            app.cancel_review();
        } else if searching {
            app.w.search_btn.clicked();
        } else if settings {
            app.w.gear_btn.clicked();
        } else {
            app.hide_window();
        }
        app.render();
        return glib::Propagation::Stop;
    }

    let (reviewing, settings) = {
        let u = app.ui.borrow();
        (u.reviewing, u.showing_settings)
    };
    if settings || reviewing || app.is_busy() || !(mods.is_empty() || mods == gdk::ModifierType::SHIFT_MASK) {
        return glib::Propagation::Proceed;
    }
    if app.is_listening() {
        if key == k::Return || key == k::KP_Enter {
            app.stop_listening();
            return glib::Propagation::Stop;
        }
        return glib::Propagation::Proceed;
    }

    let typing = win.focused_widget()
        .is_some_and(|f| f.is::<gtk::Entry>() || f.is::<gtk::TextView>());
    let ids = app.visible_ids();
    let index = app.ui.borrow().selected.as_ref().and_then(|s| ids.iter().position(|i| i == s));

    if key == k::Down || key == k::Up {
        if ids.is_empty() {
            return glib::Propagation::Proceed;
        }
        if typing {
            win.set_focus(gtk::Widget::NONE);
        }
        let next = if key == k::Down {
            index.map_or(0, |i| (i + 1).min(ids.len() - 1))
        } else {
            index.map_or(ids.len() - 1, |i| i.saturating_sub(1))
        };
        select(app, Some(ids[next].clone()), true);
        return glib::Propagation::Stop;
    }
    if typing {
        return glib::Propagation::Proceed;
    }
    let Some(index) = index else { return glib::Propagation::Proceed };
    let id = ids[index].clone();
    if key == k::space {
        app.toggle_task(&id);
        reselect_near(app, index);
        glib::Propagation::Stop
    } else if (key == k::Return || key == k::KP_Enter) && app.ui.borrow().editing.is_none() {
        app.begin_edit(&id);
        glib::Propagation::Stop
    } else if key == k::Delete || key == k::BackSpace || key == k::KP_Delete {
        app.delete_task(&id);
        reselect_near(app, index);
        glib::Propagation::Stop
    } else {
        glib::Propagation::Proceed
    }
}

fn is_modifier(key: &gdk::keys::Key) -> bool {
    use gdk::keys::constants as k;
    [k::Control_L, k::Control_R, k::Alt_L, k::Alt_R, k::Shift_L, k::Shift_R, k::Super_L, k::Super_R, k::Meta_L, k::Meta_R, k::ISO_Level3_Shift]
        .contains(key)
}

fn reselect_near(app: &Rc<App>, index: usize) {
    let ids = app.visible_ids();
    select(app, if ids.is_empty() { None } else { Some(ids[index.min(ids.len() - 1)].clone()) }, true);
}

fn select(app: &Rc<App>, id: Option<String>, scroll: bool) {
    app.ui.borrow_mut().selected = id.clone();
    render_selection(app);
    if !scroll {
        return;
    }
    let Some(id) = id else { return };
    let app = app.clone();
    // Wait for layout, then bring the row into view.
    glib::timeout_add_local_once(std::time::Duration::from_millis(30), move || {
        let rows = app.w.rows.borrow();
        let Some((_, row)) = rows.iter().find(|(i, _)| *i == id) else { return };
        let Some((_, y)) = row.translate_coordinates(&app.w.list_box, 0, 0) else { return };
        let adj = app.w.scroller.vadjustment();
        let h = row.allocated_height() as f64;
        let (top, page) = (adj.value(), adj.page_size());
        if (y as f64) < top || y as f64 + h > top + page {
            adj.set_value((y as f64 + h / 2.0 - page / 2.0).min(adj.upper() - page).max(0.0));
        }
    });
}

fn connect_settings(app: &Rc<App>) {
    let s = &app.w.s;
    let wk = || Rc::downgrade(app);

    macro_rules! switch {
        ($sw:expr, |$app:ident, $on:ident| $body:expr) => {{
            let weak = wk();
            $sw.connect_active_notify(move |sw| {
                let Some($app) = weak.upgrade() else { return };
                if $app.syncing.get() {
                    return;
                }
                let $on = sw.is_active();
                $body;
                $app.settings.borrow().save();
                $app.render();
            });
        }};
    }

    switch!(s.auto_listen, |app, on| app.settings.borrow_mut().auto_listen = on);
    switch!(s.stop_on_pause, |app, on| {
        app.settings.borrow_mut().stop_on_pause = on;
    });
    switch!(s.review, |app, on| app.settings.borrow_mut().review_before_adding = on);
    switch!(s.show_done, |app, on| {
        app.settings.borrow_mut().show_done = on;
        if !on {
            app.ui.borrow_mut().filter = Filter::Pending;
        }
    });
    switch!(s.show_count, |app, on| app.settings.borrow_mut().show_menu_count = on);
    switch!(s.reminder, |app, on| app.settings.borrow_mut().daily_reminder = on);
    switch!(s.check_updates, |app, on| {
        app.settings.borrow_mut().check_updates = on;
        if on {
            app.check_for_updates(false);
        }
    });
    switch!(s.login, |app, on| {
        let err = paths::set_autostart(on).err().map(|e| format!("Couldn't change this: {e}"));
        app.w.s.login_error.set_text(err.as_deref().unwrap_or(""));
        app.w.s.login_error.set_visible(err.is_some());
    });

    for spin in [&s.hour, &s.minute] {
        let weak = wk();
        spin.connect_value_changed(move |_| {
            let Some(app) = weak.upgrade() else { return };
            if app.syncing.get() {
                return;
            }
            let m = app.w.s.hour.value_as_int() as u32 * 60 + app.w.s.minute.value_as_int() as u32;
            let mut st = app.settings.borrow_mut();
            st.reminder_minutes = m;
            st.save();
        });
    }

    {
        let weak = wk();
        s.hotkey_btn.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            {
                let mut u = app.ui.borrow_mut();
                u.capturing_hotkey = !u.capturing_hotkey;
                u.hotkey_error = None;
            }
            app.render();
        });
    }

    {
        let weak = wk();
        s.engine.connect_changed(move |c| {
            let Some(app) = weak.upgrade() else { return };
            if app.syncing.get() {
                return;
            }
            let engine = if c.active() == Some(1) { "Groq" } else { "Local" };
            {
                let mut st = app.settings.borrow_mut();
                st.speech_engine = engine.into();
                st.save();
            }
            app.prepare_model();
            app.render();
        });
    }
    {
        let weak = wk();
        s.model.connect_changed(move |c| {
            let Some(app) = weak.upgrade() else { return };
            if app.syncing.get() {
                return;
            }
            let Some(i) = c.active() else { return };
            {
                let mut st = app.settings.borrow_mut();
                st.whisper_model = WHISPER_MODELS[i as usize].0.into();
                st.save();
            }
            app.prepare_model();
            app.render();
        });
    }
    {
        let weak = wk();
        s.provider.connect_changed(move |c| {
            let Some(app) = weak.upgrade() else { return };
            if app.syncing.get() {
                return;
            }
            if let Some(id) = c.active_id() {
                let mut st = app.settings.borrow_mut();
                st.provider = id.to_string();
                st.save();
            }
            app.render();
        });
    }

    macro_rules! text_field {
        ($entry:expr, $field:ident) => {{
            let weak = wk();
            $entry.connect_changed(move |e| {
                let Some(app) = weak.upgrade() else { return };
                if app.syncing.get() {
                    return;
                }
                let mut st = app.settings.borrow_mut();
                st.$field = e.text().to_string();
                st.save();
            });
        }};
    }
    text_field!(s.groq_key, groq_api_key);
    text_field!(s.groq_model, groq_model);
    text_field!(s.grok_key, grok_api_key);
    text_field!(s.grok_model, grok_model);
    text_field!(s.claude_key, claude_api_key);

    {
        let weak = wk();
        s.key_link.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let url = match app.settings.borrow().provider.as_str() {
                "Groq" => "https://console.groq.com/keys",
                "Grok (xAI)" => "https://console.x.ai",
                _ => "https://console.anthropic.com/settings/keys",
            };
            let _ = gtk::show_uri_on_window(Some(&app.w.window), url, gtk::current_event_time());
        });
    }
    {
        let weak = wk();
        s.check_now.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            if app.ui.borrow().update.is_some() {
                app.install_update();
            } else {
                app.check_for_updates(true);
            }
        });
    }
    {
        let weak = wk();
        s.show_file.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                show_in_files(&app.store.borrow().file().clone());
            }
        });
    }
    {
        let weak = wk();
        s.quit.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.quit();
            }
        });
    }
}

/// Fills the settings page from the saved settings.
pub fn sync_settings(app: &Rc<App>) {
    let s = &app.w.s;
    let st = app.settings.borrow().clone();
    app.syncing.set(true);
    s.auto_listen.set_active(st.auto_listen);
    s.stop_on_pause.set_active(st.stop_on_pause);
    s.review.set_active(st.review_before_adding);
    s.show_done.set_active(st.show_done);
    s.show_count.set_active(st.show_menu_count);
    s.reminder.set_active(st.daily_reminder);
    s.check_updates.set_active(st.check_updates);
    s.hour.set_value((st.reminder_minutes / 60) as f64);
    s.minute.set_value((st.reminder_minutes % 60) as f64);
    s.login.set_active(paths::autostart_enabled());
    s.login_error.hide();
    s.engine.set_active(Some(if st.speech_engine == "Groq" { 1 } else { 0 }));
    s.model.set_active(WHISPER_MODELS.iter().position(|(m, _)| *m == st.whisper_model).map(|i| i as u32));
    s.provider.set_active_id(Some(&st.provider));
    s.groq_key.set_text(&st.groq_api_key);
    s.groq_model.set_text(&st.groq_model);
    s.grok_key.set_text(&st.grok_api_key);
    s.grok_model.set_text(&st.grok_model);
    s.claude_key.set_text(&st.claude_api_key);
    app.syncing.set(false);
    // Start at the top, with nothing focused (once the window has picked its initial focus).
    let (win, scroller) = (app.w.window.clone(), app.w.settings_scroller.clone());
    scroller.vadjustment().set_value(0.0);
    glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
        win.set_focus(gtk::Widget::NONE);
        scroller.vadjustment().set_value(0.0);
    });
}

fn show_in_files(file: &std::path::Path) {
    let uri = format!("file://{}", file.display());
    let shown = gtk::gio::bus_get_sync(gtk::gio::BusType::Session, gtk::gio::Cancellable::NONE).and_then(|bus| {
        bus.call_sync(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
            "ShowItems",
            Some(&(vec![uri.clone()], "").to_variant()),
            None,
            gtk::gio::DBusCallFlags::NONE,
            3000,
            gtk::gio::Cancellable::NONE,
        )
    });
    if shown.is_err() {
        if let Some(dir) = file.parent() {
            let _ = gtk::gio::AppInfo::launch_default_for_uri(
                &format!("file://{}", dir.display()),
                gtk::gio::AppLaunchContext::NONE,
            );
        }
    }
}

// MARK: Review draft

fn buffer_text(b: &gtk::TextBuffer) -> String {
    b.text(&b.start_iter(), &b.end_iter(), false).map(|s| s.to_string()).unwrap_or_default()
}

pub fn set_draft(app: &Rc<App>, text: &str) {
    for v in [&app.w.review_view, &app.hud.review_view] {
        v.buffer().unwrap().set_text(text);
    }
}

pub fn take_draft(app: &Rc<App>) -> String {
    let view = if app.ui.borrow().hud_active { &app.hud.review_view } else { &app.w.review_view };
    let text = buffer_text(&view.buffer().unwrap());
    for v in [&app.w.review_view, &app.hud.review_view] {
        v.buffer().unwrap().set_text("");
    }
    text
}

pub fn focus_review(app: &Rc<App>) {
    let view = app.w.review_view.clone();
    glib::idle_add_local_once(move || {
        view.grab_focus();
        let b = view.buffer().unwrap();
        b.place_cursor(&b.end_iter());
    });
}

// MARK: Showing windows

pub enum Placement {
    /// Under the top bar, near the pointer (the tray icon was just clicked).
    TopBar,
}

/// The work area of the monitor under the pointer, and the pointer's position.
/// None when no monitor is reported (for a moment while displays are plugged in or out).
fn workarea_near_pointer() -> Option<(gdk::Rectangle, i32, i32)> {
    let display = gdk::Display::default()?;
    let (px, py) = display
        .default_seat()
        .and_then(|s| s.pointer())
        .map(|p| {
            let (_, x, y) = p.position();
            (x, y)
        })
        .unwrap_or((0, 0));
    let monitor = display
        .monitor_at_point(px, py)
        .or_else(|| display.primary_monitor())
        .or_else(|| display.monitor(0))?;
    Some((monitor.workarea(), px, py))
}

fn x11_time(window: &gtk::Window) -> u32 {
    window
        .window()
        .and_then(|w| w.downcast::<gdkx11::X11Window>().ok())
        .map(|w| gdkx11::functions::x11_get_server_time(&w))
        .unwrap_or_else(gtk::current_event_time)
}

pub fn present_near_pointer(window: &gtk::Window, _p: Placement) {
    if let Some((area, px, py)) = workarea_near_pointer() {
        let (w, _) = window.size();
        // Centre on the pointer if it's up in the top bar; otherwise use the top-right corner.
        let near_bar = py < area.y() + 8;
        let x = if near_bar { px - w / 2 } else { area.x() + area.width() - w };
        let x = x.min(area.x() + area.width() - w).max(area.x());
        window.move_(x, area.y() - SHADOW + 6);
    }
    window.show();
    window.present_with_time(x11_time(window));
}

pub fn show_hud(hud: &Hud, take_focus: bool) {
    hud.window.resize(1, 1);
    if let Some((area, _, _)) = workarea_near_pointer() {
        let (w, _) = hud.window.size();
        hud.window.move_(area.x() + (area.width() - w.max(460)) / 2, area.y());
    }
    hud.window.set_accept_focus(take_focus);
    if take_focus {
        hud.window.show();
        hud.window.present_with_time(x11_time(&hud.window));
        let view = hud.review_view.clone();
        glib::idle_add_local_once(move || {
            view.grab_focus();
            let b = view.buffer().unwrap();
            b.place_cursor(&b.end_iter());
        });
    } else {
        hud.window.show();
    }
}

// MARK: Render

pub fn render(app: &Rc<App>) {
    let w = &app.w;
    let u = app.ui.borrow();
    let sp = app.speech.borrow();
    let st = app.settings.borrow();
    let store = app.store.borrow();

    // Header
    w.title.set_text(if u.showing_settings { "Settings" } else { "Jot" });
    let pending = store.pending_count();
    w.subtitle.set_text(&if pending == 0 {
        chrono::Local::now().format("%A %-d %B").to_string()
    } else {
        format!("{pending} pending")
    });
    w.subtitle.set_visible(!u.showing_settings);
    w.search_btn.set_visible(!u.showing_settings);
    w.search_icon.set_icon_name(Some(if u.searching { "window-close-symbolic" } else { "system-search-symbolic" }));
    w.gear_icon.set_icon_name(Some(if u.showing_settings { "window-close-symbolic" } else { "emblem-system-symbolic" }));
    w.gear_btn.set_tooltip_text(Some(if u.showing_settings { "Close" } else { "Settings" }));
    w.pages.set_visible_child_name(if u.showing_settings { "settings" } else { "main" });

    // Update banner
    let show_bar = u.update.is_some() || u.updating;
    w.update_bar.set_visible(show_bar);
    if show_bar {
        let (text, error) = match (&u.update_status, &u.update) {
            (Some((m, e)), _) if u.updating || *e => (m.clone(), *e),
            (_, Some(r)) => (format!("Jot {} is available.", r.version), false),
            _ => (String::new(), false),
        };
        w.update_label.set_text(&text);
        set_class(&w.update_label, "orange-text", error);
        w.update_btn.set_visible(!u.updating);
        w.update_btn.set_label(if error { "Try again" } else { "Update" });
    }

    // Top area
    let busy = u.busy || sp.transcribing;
    let top = if u.searching {
        "search"
    } else if u.reviewing && !u.hud_active {
        "review"
    } else if sp.listening || busy {
        "listening"
    } else {
        "input"
    };
    w.top.set_visible_child_name(top);
    let message = sp.error.clone().or_else(|| u.notice.clone());
    w.error_label.set_text(message.as_deref().unwrap_or(""));
    w.error_row.set_visible(message.is_some());
    w.listen_stop_stack.set_visible_child_name(if busy { "busy" } else { "stop" });
    w.listen_stop.set_sensitive(!busy);
    let shown_text = if sp.transcript.is_empty() {
        if u.busy || sp.transcribing { "Adding…" } else { "Listening…" }
    } else {
        sp.transcript.as_str()
    };
    w.transcript.set_text(shown_text);
    set_class(&w.transcript, "faint", sp.transcript.is_empty());
    w.clock.set_visible(sp.listening);

    // Tabs
    w.tabs.set_visible(st.show_done && !u.showing_settings);
    if st.show_done {
        let counts = [pending, store.done_count(), store.tasks.len()];
        for (i, b) in w.tab_buttons.iter().enumerate() {
            let f = Filter::ALL[i];
            if let Some(l) = b.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
                l.set_markup(&format!("{} <span foreground=\"#A1A1A8\">{}</span>", f.label(), counts[i]));
            }
            set_class(b, "on", u.filter == f);
        }
    }
    let shown = if st.show_done { u.filter } else { Filter::Pending };

    // List
    let query = if u.searching { u.query.clone() } else { String::new() };
    let groups = store.groups(shown, &query);
    let has_done = store.done_count() > 0;
    let signature = format!(
        "{:?}|{}|{:?}|{}|{}|{}",
        shown,
        query,
        u.editing,
        has_done,
        app.twelve_hour,
        groups
            .iter()
            .map(|g| format!(
                "{}:{}",
                g.title,
                g.items.iter().map(|t| format!("{}/{}/{}", t.id, t.title, t.done)).collect::<Vec<_>>().join(",")
            ))
            .collect::<Vec<_>>()
            .join(";")
    );
    if groups.is_empty() {
        let searching = u.searching && !u.query.trim().is_empty();
        w.empty_icon.set_icon_name(Some(if searching {
            "system-search-symbolic"
        } else if shown == Filter::Done {
            "emblem-ok-symbolic"
        } else {
            "object-select-symbolic"
        }));
        set_class(&w.empty_icon, "green-text", !searching && shown != Filter::Done);
        set_class(&w.empty_icon, "faint", searching || shown == Filter::Done);
        w.empty_title.set_text(if searching {
            "No matches"
        } else if shown == Filter::Done {
            "Nothing completed yet"
        } else {
            "You're all caught up"
        });
        w.list_stack.set_visible_child_name("empty");
    } else {
        w.list_stack.set_visible_child_name("list");
    }
    let rebuild = *w.list_signature.borrow() != signature;
    let editing = u.editing.clone();
    let twelve = app.twelve_hour;
    drop((u, sp, st, store));

    if rebuild {
        *w.list_signature.borrow_mut() = signature;
        clear(&w.list_box);
        let mut rows = Vec::new();
        for g in &groups {
            let col = vbox(2);
            let t = label(&g.title.to_uppercase(), &["group-title"]);
            t.set_margin_start(10);
            t.set_margin_bottom(4);
            col.add(&t);
            for item in &g.items {
                let row = build_row(app, item, editing.as_deref() == Some(item.id.as_str()), twelve);
                col.add(&row);
                rows.push((item.id.clone(), row));
            }
            w.list_box.add(&col);
        }
        if shown != Filter::Pending && has_done {
            let clear_btn = gtk::Button::with_label("Clear completed");
            add_class(&clear_btn, "quiet");
            clear_btn.set_halign(gtk::Align::Start);
            clear_btn.set_can_focus(false);
            let weak = Rc::downgrade(app);
            clear_btn.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.clear_completed();
                }
            });
            w.list_box.add(&clear_btn);
        }
        w.list_box.show_all();
        *w.rows.borrow_mut() = rows;
    }
    render_selection(app);
    render_settings(app);
    render_toast(app);
    render_hud(app);
    render_clock(app);
    w.frame.queue_draw();
}

fn render_selection(app: &Rc<App>) {
    let selected = app.ui.borrow().selected.clone();
    for (id, row) in app.w.rows.borrow().iter() {
        set_class(row, "selected", selected.as_deref() == Some(id.as_str()));
    }
}

fn build_row(app: &Rc<App>, t: &TaskItem, editing: bool, twelve: bool) -> gtk::EventBox {
    let ev = gtk::EventBox::new();
    add_class(&ev, "task-row");
    ev.add_events(gdk::EventMask::ENTER_NOTIFY_MASK | gdk::EventMask::LEAVE_NOTIFY_MASK | gdk::EventMask::BUTTON_PRESS_MASK);
    let overlay = gtk::Overlay::new();
    ev.add(&overlay);

    let row = hbox(10);
    row.set_margin_start(10);
    row.set_margin_end(10);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    overlay.add(&row);

    let check = gtk::Button::new();
    add_class(&check, "check");
    set_class(&check, "done", t.done);
    check.set_size_request(20, 20);
    check.set_valign(gtk::Align::Start);
    check.set_halign(gtk::Align::Start);
    check.set_margin_top(1);
    check.set_can_focus(false);
    check.set_tooltip_text(Some(if t.done { "Mark as pending" } else { "Mark as done" }));
    if t.done {
        check.add(&icon("object-select-symbolic", 10));
    }
    row.add(&check);

    let col = vbox(3);
    col.set_hexpand(true);
    if editing {
        let entry = gtk::Entry::new();
        add_class(&entry, "edit-entry");
        entry.set_text(&t.title);
        let weak = Rc::downgrade(app);
        entry.connect_activate(move |e| {
            if let Some(app) = weak.upgrade() {
                app.commit_edit(&e.text());
            }
        });
        col.add(&entry);
        glib::idle_add_local_once(move || {
            entry.grab_focus();
            entry.set_position(-1);
        });
    } else {
        let title = gtk::Label::new(None);
        let escaped = glib::markup_escape_text(&t.title);
        title.set_markup(&if t.done { format!("<s>{escaped}</s>") } else { escaped.to_string() });
        title.set_xalign(0.0);
        title.set_line_wrap(true);
        title.set_line_wrap_mode(gtk::pango::WrapMode::WordChar);
        title.set_max_width_chars(34);
        add_class(&title, "task-title");
        set_class(&title, "done", t.done);
        col.add(&title);
    }
    col.add(&label(&row_time(t, twelve), &["task-time"]));
    row.add(&col);

    // Edit and delete float over the row on hover, so the text keeps its full width.
    let actions = hbox(0);
    add_class(&actions, "row-actions");
    actions.set_halign(gtk::Align::End);
    actions.set_valign(gtk::Align::Start);
    actions.set_margin_top(5);
    actions.set_margin_end(6);
    let (edit_btn, _) = icon_button("document-edit-symbolic", 12, 28, 24, "Edit (Return)");
    let (del_btn, _) = icon_button("user-trash-symbolic", 12, 28, 24, "Delete");
    actions.add(&edit_btn);
    actions.add(&gtk::Separator::new(gtk::Orientation::Vertical));
    actions.add(&del_btn);
    actions.show_all();
    actions.set_no_show_all(true);
    actions.hide();
    overlay.add_overlay(&actions);

    let id = t.id.clone();
    let weak = Rc::downgrade(app);
    macro_rules! act {
        ($w:expr, |$app:ident, $id:ident| $body:expr) => {{
            let weak = weak.clone();
            let $id = id.clone();
            $w.connect_clicked(move |_| {
                if let Some($app) = weak.upgrade() {
                    $body
                }
            });
        }};
    }
    act!(check, |app, id| app.toggle_task(&id));
    act!(edit_btn, |app, id| app.begin_edit(&id));
    act!(del_btn, |app, id| app.delete_task(&id));

    if !editing {
        let a = actions.clone();
        ev.connect_enter_notify_event(move |_, _| {
            a.show();
            glib::Propagation::Proceed
        });
        let a = actions.clone();
        ev.connect_leave_notify_event(move |_, e| {
            if e.detail() != gdk::NotifyType::Inferior {
                a.hide();
            }
            glib::Propagation::Proceed
        });
    }

    let weak2 = weak.clone();
    let id2 = id.clone();
    let done = t.done;
    ev.connect_button_press_event(move |row, e| {
        let Some(app) = weak2.upgrade() else { return glib::Propagation::Proceed };
        match (e.button(), e.event_type()) {
            (1, gdk::EventType::DoubleButtonPress) => {
                app.begin_edit(&id2);
                glib::Propagation::Stop
            }
            (1, gdk::EventType::ButtonPress) => {
                select(&app, Some(id2.clone()), false);
                glib::Propagation::Proceed
            }
            (3, gdk::EventType::ButtonPress) => {
                select(&app, Some(id2.clone()), false);
                context_menu(&app, row, e, &id2, done);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    ev
}

fn context_menu(app: &Rc<App>, row: &gtk::EventBox, e: &gdk::EventButton, id: &str, done: bool) {
    let menu = gtk::Menu::new();
    let items: [(&str, u8); 3] = [("Edit", 0), (if done { "Mark as Pending" } else { "Mark as Done" }, 1), ("Delete", 2)];
    for (i, (text, action)) in items.into_iter().enumerate() {
        if i == 2 {
            menu.append(&gtk::SeparatorMenuItem::new());
        }
        let item = gtk::MenuItem::with_label(text);
        let weak = Rc::downgrade(app);
        let id = id.to_string();
        item.connect_activate(move |_| {
            let Some(app) = weak.upgrade() else { return };
            match action {
                0 => app.begin_edit(&id),
                1 => app.toggle_task(&id),
                _ => app.delete_task(&id),
            }
        });
        menu.append(&item);
    }
    menu.set_attach_widget(Some(row));
    app.ui.borrow_mut().menu_open = true;
    let weak = Rc::downgrade(app);
    menu.connect_deactivate(move |m| {
        let (app, m) = (weak.upgrade(), m.clone());
        // Let the clicked item run first.
        glib::timeout_add_local_once(std::time::Duration::from_millis(100), move || {
            if let Some(app) = app {
                app.ui.borrow_mut().menu_open = false;
            }
            // GTK keeps a popup menu alive until it's destroyed, so free it: one menu per right-click otherwise leaks.
            // Safety: nothing uses this menu after it closes.
            unsafe { m.destroy() };
        });
    });
    menu.show_all();
    menu.popup_at_pointer(Some(e));
}

fn render_settings(app: &Rc<App>) {
    let s = &app.w.s;
    let u = app.ui.borrow();
    let st = app.settings.borrow();
    let label = app.hotkey_label();
    if u.capturing_hotkey {
        s.hotkey_btn.set_label("Press keys…");
    } else {
        s.hotkey_btn.set_label(&label);
    }
    set_class(&s.hotkey_btn, "capturing", u.capturing_hotkey);
    let note = match &u.hotkey_error {
        Some(e) => e.clone(),
        None => format!("Hold {label} anywhere to talk, release to add. Tap it to talk hands-free."),
    };
    s.hotkey_note.set_text(&note);
    set_class(&s.hotkey_note, "orange-text", u.hotkey_error.is_some());

    let local = st.speech_engine != "Groq";
    s.model_row.set_visible(local);
    s.speech_note.set_text(if local {
        "Whisper runs on this computer. Nothing you say leaves it."
    } else {
        "Your audio is sent to Groq for transcription, using the Groq key below."
    });
    match (&u.model_status, local) {
        (Some((m, err)), true) => {
            s.model_status.set_text(m);
            set_class(&s.model_status, "orange-text", *err);
            s.model_status.show();
        }
        _ => s.model_status.hide(),
    }

    let action = match &u.update {
        Some(r) if !u.updating => format!("Update to Jot {}", r.version),
        _ => "Check for Updates".into(),
    };
    if let Some(l) = s.check_now.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
        l.set_text(&action); // keeps the row's left alignment, which set_label would reset
    }
    s.check_now.set_sensitive(!u.updating);
    let (note, error) = match (&u.update_status, &u.update) {
        (Some((m, e)), _) => (m.clone(), *e),
        (None, Some(r)) => (format!("Jot {} is available. You have {}.", r.version, update::current()), false),
        (None, None) => (format!("You have Jot {}. Checks GitHub every 2 hours.", update::current()), false),
    };
    s.update_note.set_text(&note);
    set_class(&s.update_note, "orange-text", error);

    s.groq_rows.set_visible(st.provider == "Groq");
    s.grok_rows.set_visible(st.provider == "Grok (xAI)");
    s.claude_rows.set_visible(st.provider == "Claude");
    s.key_link.set_label(match st.provider.as_str() {
        "Groq" => "Get a free Groq key",
        "Grok (xAI)" => "Get an xAI API key",
        _ => "Get a Claude API key",
    });
}

fn render_toast(app: &Rc<App>) {
    let w = &app.w;
    match app.toast.borrow().as_ref() {
        Some(t) => {
            w.toast_label.set_text(&t.message);
            w.toast_undo.set_visible(t.undo.is_some());
            w.toast_revealer.set_reveal_child(true);
        }
        None => w.toast_revealer.set_reveal_child(false),
    }
}

/// The listening clock; also called every 100 ms while listening.
pub fn render_clock(app: &Rc<App>) {
    if let Some(start) = app.speech.borrow().started_at {
        let s = start.elapsed().as_secs();
        app.w.clock.set_text(&format!("{}:{:02}", s / 60, s % 60));
    }
}

fn render_hud(app: &Rc<App>) {
    let h = &app.hud;
    let u = app.ui.borrow();
    let sp = app.speech.borrow();
    let busy = u.busy || sp.transcribing;
    set_class(&h.frame, "listening", sp.listening);
    if let Some((message, error)) = &u.hud_message {
        h.msg_label.set_text(message);
        h.msg_icon.set_icon_name(Some(if *error { "dialog-warning-symbolic" } else { "object-select-symbolic" }));
        set_class(&h.msg_icon, "orange-text", *error);
        set_class(&h.msg_icon, "green-text", !*error);
        h.top.set_visible_child_name("message");
        h.bottom.set_visible_child_name("none");
    } else if u.reviewing {
        h.top.set_visible_child_name("review");
        h.bottom.set_visible_child_name("review");
    } else {
        h.top.set_visible_child_name("controls");
        h.bottom.set_visible_child_name("transcript");
        h.stop_stack.set_visible_child_name(if busy { "busy" } else { "stop" });
        h.stop.set_sensitive(sp.listening);
        let text = if sp.transcript.is_empty() {
            if busy { "Adding…" } else { "Listening…" }
        } else {
            sp.transcript.as_str()
        };
        h.transcript.set_text(text);
        set_class(&h.transcript, "faint", sp.transcript.is_empty());
    }
    let visible = h.window.is_visible();
    drop((u, sp));
    if visible {
        h.window.resize(1, 1);
    }
}

