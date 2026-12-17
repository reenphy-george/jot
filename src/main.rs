//! Jot: a voice task inbox for Linux.
//!
//!   jot               start Jot (or open it, if it's already running)
//!   jot --background  start without opening the window (used at login)
//!   jot --listen      start or stop hands-free listening (bind this to a shortcut on Wayland)
//!   jot --settings    open Settings
//!   jot --quit        quit the running Jot

mod app;
mod audio;
mod hotkey;
mod legacy_tray;
mod parser;
mod paths;
mod reminders;
mod settings;
mod store;
mod transcribe;
mod tray;
mod ui;
mod update;

use gtk::gio::prelude::*;
use std::cell::RefCell;

const KNOWN: [&str; 4] = ["--background", "--listen", "--settings", "--quit"];
use std::rc::Rc;

const HELP: &str = "Jot: a voice task inbox

Usage: jot [--background | --listen | --settings | --quit]

  (no option)    start Jot, or open it if it's already running
  --background   start without opening the window
  --listen       start or stop hands-free listening
  --settings     open Settings
  --quit         quit Jot
";

thread_local! {
    static APP: RefCell<Option<Rc<app::App>>> = const { RefCell::new(None) };
}

fn main() -> gtk::glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return gtk::glib::ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version") {
        println!("jot {}", env!("CARGO_PKG_VERSION"));
        return gtk::glib::ExitCode::SUCCESS;
    }
    if let Some(bad) = args.iter().skip(1).find(|a| !KNOWN.contains(&a.as_str())) {
        eprint!("jot: unknown option {bad}\n\n{HELP}");
        return gtk::glib::ExitCode::from(2);
    }
    // Quiet whisper.cpp's console output.
    whisper_rs::install_logging_hooks();

    let application = gtk::Application::new(Some(paths::APP_ID), gtk::gio::ApplicationFlags::HANDLES_COMMAND_LINE);

    application.connect_command_line(|gapp, cmd| {
        let args: Vec<String> = cmd.arguments().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let flag = args.iter().skip(1).find(|a| KNOWN.contains(&a.as_str())).cloned().unwrap_or_default();
        let first_start = APP.with(|a| a.borrow().is_none());
        if first_start {
            if flag == "--quit" {
                return 0;
            }
            let app = app::App::new(gapp);
            APP.with(|a| *a.borrow_mut() = Some(app));
        }
        let app = APP.with(|a| a.borrow().clone()).unwrap();
        match flag.as_str() {
            "--background" => {}
            "--listen" => app.toggle_hands_free(),
            "--settings" => app.open_window(true),
            "--quit" => app.quit(),
            _ => app.open_window(false),
        }
        0
    });

    application.run()
}
