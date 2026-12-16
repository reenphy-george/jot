//! Where Jot keeps things (XDG base directories).

use std::path::PathBuf;

pub const APP_ID: &str = "local.jot.Jot";

fn ensure(p: PathBuf) -> PathBuf {
    let _ = std::fs::create_dir_all(&p);
    p
}

/// ~/.local/share/jot
pub fn data_dir() -> PathBuf {
    ensure(dirs::data_dir().unwrap_or_else(|| home().join(".local/share")).join("jot"))
}

/// ~/.config/jot
pub fn config_dir() -> PathBuf {
    ensure(dirs::config_dir().unwrap_or_else(|| home().join(".config")).join("jot"))
}

/// ~/.local/share/jot/models
pub fn models_dir() -> PathBuf {
    ensure(data_dir().join("models"))
}

pub fn autostart_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| home().join(".config")).join("autostart/jot.desktop")
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn is_wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").map(|v| v == "wayland").unwrap_or(false)
        || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// The installed app icon, if `install.sh` put one there.
pub fn icon_path() -> Option<PathBuf> {
    let p = dirs::data_dir()?.join("icons/hicolor/512x512/apps/jot.png");
    p.exists().then_some(p)
}

// Open at login: a .desktop file in ~/.config/autostart.

pub fn autostart_enabled() -> bool {
    autostart_file().exists()
}

pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let f = autostart_file();
    if !on {
        return match std::fs::remove_file(&f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = f.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let exe = std::env::current_exe()?;
    std::fs::write(
        &f,
        format!(
            "[Desktop Entry]\nType=Application\nName=Jot\nComment=Voice task inbox\nExec=\"{}\" --background\nIcon=jot\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        ),
    )
}
