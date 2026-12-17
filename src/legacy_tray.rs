//! A one-click top-bar icon for GNOME on X11.
//!
//! GNOME's AppIndicator extension only activates an indicator on a double-click: a single click waits out
//! the double-click time and then opens the indicator's menu. It passes clicks on legacy (XEmbed) tray icons
//! straight to the app, though. So on GNOME/X11 Jot uses one: a click opens Jot at once, right-click shows
//! the menu, middle-click starts or stops listening. Elsewhere Jot uses the indicator (tray.rs).
//!
//! JOT_TRAY=sni or JOT_TRAY=legacy overrides the choice.

use gtk::glib;
use gtk::glib::translate::FromGlib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::app::App;
use crate::paths;
use crate::tray;

#[derive(Clone, PartialEq, Default)]
pub struct State {
    pub pending: usize,
    pub listening: bool,
    pub show_count: bool,
    pub update: Option<String>,
}

pub struct LegacyTray {
    icon: glib::Object,
    inner: Rc<Inner>,
}

struct Inner {
    size: Cell<i32>,
    state: RefCell<State>,
    /// What the icon shows now, to redraw only when it changes.
    drawn: RefCell<Option<(State, i32)>>,
}

/// Whether to use the legacy icon: GNOME on X11, unless JOT_TRAY says otherwise.
pub fn wanted() -> bool {
    match std::env::var("JOT_TRAY").as_deref() {
        Ok("legacy") => return true,
        Ok("sni") => return false,
        _ => {}
    }
    !paths::is_wayland()
        && std::env::var("XDG_CURRENT_DESKTOP")
            .map(|d| d.split(':').any(|p| p.eq_ignore_ascii_case("GNOME")))
            .unwrap_or(false)
}

impl LegacyTray {
    pub fn new(app: &Rc<App>) -> LegacyTray {
        // GtkStatusIcon is deprecated and gtk-rs no longer wraps it, but it's GTK 3's only XEmbed tray icon.
        // Everything else goes through its GObject properties and signals.
        // Safety: gtk_status_icon_get_type only registers and returns the type; GTK is initialised by now.
        let ty = unsafe { glib::Type::from_glib(gtk::ffi::gtk_status_icon_get_type()) };
        let icon = glib::Object::with_type(ty);
        icon.set_property("title", "Jot");
        let inner = Rc::new(Inner { size: Cell::new(22), state: RefCell::new(State::default()), drawn: RefCell::new(None) });

        // Left click (GTK emits this on the first press, so a click is enough).
        let weak = Rc::downgrade(app);
        icon.connect_local("activate", false, move |_| {
            if let Some(app) = weak.upgrade() {
                app.toggle_window();
            }
            None
        });

        // Middle click. (Must return a bool: GTK expects one from this signal.)
        let weak = Rc::downgrade(app);
        icon.connect_local("button-press-event", false, move |args| {
            let middle = args
                .get(1)
                .and_then(|v| v.get::<gtk::gdk::Event>().ok())
                .is_some_and(|e| e.button() == Some(2) && e.event_type() == gtk::gdk::EventType::ButtonPress);
            if middle {
                if let Some(app) = weak.upgrade() {
                    app.toggle_hands_free();
                }
            }
            Some(middle.to_value())
        });

        // Right click.
        let weak = Rc::downgrade(app);
        let state = inner.clone();
        icon.connect_local("popup-menu", false, move |args| {
            let button = args.get(1).and_then(|v| v.get::<u32>().ok()).unwrap_or(3);
            let time = args.get(2).and_then(|v| v.get::<u32>().ok()).unwrap_or(0);
            if let Some(app) = weak.upgrade() {
                let s = state.state.borrow().clone();
                show_menu(&app, &s, button, time);
            }
            None
        });

        // The tray tells us how big to draw. (Must return a bool.)
        let weak = Rc::downgrade(app);
        let sized = inner.clone();
        icon.connect_local("size-changed", false, move |args| {
            if let Some(size) = args.get(1).and_then(|v| v.get::<i32>().ok()).filter(|s| *s > 0) {
                sized.size.set(size);
                if let Some(app) = weak.upgrade() {
                    app.update_tray();
                }
            }
            Some(true.to_value())
        });

        let tray = LegacyTray { icon, inner };
        tray.update(State::default());
        tray
    }

    /// Whether a tray took the icon (a top bar with a legacy tray is running).
    pub fn embedded(&self) -> bool {
        self.icon.property::<bool>("embedded")
    }

    pub fn hide(&self) {
        self.icon.set_property("visible", false);
    }

    pub fn update(&self, state: State) {
        let size = self.inner.size.get();
        *self.inner.state.borrow_mut() = state.clone();
        if self.inner.drawn.borrow().as_ref() == Some(&(state.clone(), size)) {
            return;
        }
        let dot = state.pending > 0 && !state.show_count;
        let badge = state.show_count.then_some(state.pending);
        let surface = tray::draw(size, state.listening, dot, badge);
        if let Some(pixbuf) = gtk::gdk::pixbuf_get_from_surface(&surface, 0, 0, size, size) {
            self.icon.set_property("pixbuf", &pixbuf);
        }
        let tip = match (state.listening, state.pending) {
            (true, _) => "Jot: listening".to_string(),
            (false, 0) => "Jot: all clear".to_string(),
            (false, 1) => "Jot: 1 pending task".to_string(),
            (false, n) => format!("Jot: {n} pending tasks"),
        };
        self.icon.set_property("tooltip-text", tip);
        *self.inner.drawn.borrow_mut() = Some((state, size));
    }
}

fn show_menu(app: &Rc<App>, state: &State, button: u32, time: u32) {
    let menu = gtk::Menu::new();
    let add = |label: &str, action: Box<dyn Fn(&Rc<App>)>| {
        let item = gtk::MenuItem::with_label(label);
        let weak = Rc::downgrade(app);
        item.connect_activate(move |_| {
            if let Some(app) = weak.upgrade() {
                action(&app);
            }
        });
        menu.append(&item);
    };
    if let Some(v) = &state.update {
        add(&format!("Update to Jot {v}…"), Box::new(|app| app.install_update()));
        menu.append(&gtk::SeparatorMenuItem::new());
    }
    add("Open Jot", Box::new(|app| app.open_window(false)));
    add(
        if state.listening { "Stop Listening" } else { "Start Listening" },
        Box::new(|app| app.toggle_hands_free()),
    );
    menu.append(&gtk::SeparatorMenuItem::new());
    add("Settings…", Box::new(|app| app.open_window(true)));
    add("Quit Jot", Box::new(|app| app.quit()));

    menu.connect_deactivate(|m| {
        let m = m.clone();
        // Let the clicked item run first, then free the menu (GTK keeps popup menus until destroyed).
        glib::timeout_add_local_once(Duration::from_millis(100), move || {
            // Safety: nothing uses this menu after it closes.
            unsafe { m.destroy() };
        });
    });
    menu.show_all();
    menu.popup_easy(button, time);
}
