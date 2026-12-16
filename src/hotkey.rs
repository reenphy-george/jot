//! A system-wide hotkey on X11 with separate press and release events, for push-to-talk.
//! (Wayland doesn't let apps grab keys; there, bind `jot --listen` to a desktop shortcut.)

use x11rb::connection::Connection;
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, ModMask};
use x11rb::protocol::Event;

pub enum HotkeyEvent {
    Pressed,
    Released,
    /// The key couldn't be grabbed (another app or the desktop uses it).
    Failed(String),
}

/// Starts listening for `keysym` + `mods` (X modifier mask) on a background thread.
/// Returns a function that stops it.
pub fn start(keysym: u32, mods: u16, label: String, on_event: impl Fn(HotkeyEvent) + Send + 'static) -> Box<dyn Fn()> {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        if let Err(e) = run(keysym, mods, &label, &stop2, &on_event) {
            on_event(HotkeyEvent::Failed(e));
        }
    });
    Box::new(move || stop.store(true, std::sync::atomic::Ordering::SeqCst))
}

fn run(
    keysym: u32,
    mods: u16,
    label: &str,
    stop: &std::sync::atomic::AtomicBool,
    on_event: &impl Fn(HotkeyEvent),
) -> Result<(), String> {
    let (conn, screen) = x11rb::connect(None).map_err(|e| format!("Couldn't connect to X11: {e}"))?;
    let root = conn.setup().roots[screen].root;

    // Report key repeat as repeated presses, not release+press pairs.
    if conn.xkb_use_extension(1, 0).ok().and_then(|c| c.reply().ok()).is_some_and(|r| r.supported) {
        let flag = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
        let _ = conn
            .xkb_per_client_flags(
                xkb::ID::USE_CORE_KBD.into(),
                flag,
                flag,
                xkb::BoolCtrl::default(),
                xkb::BoolCtrl::default(),
                xkb::BoolCtrl::default(),
            )
            .map(|c| c.reply());
    }

    let keycode = keycode_for(&conn, keysym).ok_or_else(|| format!("{label} isn't on this keyboard."))?;

    // Grab with and without Caps Lock and Num Lock, which X counts as modifiers.
    let (lock, num) = (u16::from(ModMask::LOCK), u16::from(ModMask::M2));
    for extra in [0, lock, num, lock | num] {
        let cookie = conn
            .grab_key(true, root, ModMask::from(mods | extra), keycode, GrabMode::ASYNC, GrabMode::ASYNC)
            .map_err(|e| e.to_string())?;
        if cookie.check().is_err() {
            return Err(format!("{label} is already used by another app or by the desktop. Pick another shortcut in Settings."));
        }
    }
    conn.flush().map_err(|e| e.to_string())?;

    let mut down = false;
    let mut pending: Option<Event> = None;
    loop {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            for extra in [0, lock, num, lock | num] {
                let _ = conn.ungrab_key(keycode, root, ModMask::from(mods | extra));
            }
            let _ = conn.flush();
            return Ok(());
        }
        let event = match pending.take() {
            Some(e) => Some(e),
            None => conn.poll_for_event().map_err(|e| format!("Lost the X11 connection: {e}"))?,
        };
        match event {
            // Holding the key repeats it: only the first press counts.
            Some(Event::KeyPress(e)) if e.detail == keycode => {
                if !down {
                    down = true;
                    on_event(HotkeyEvent::Pressed);
                }
            }
            Some(Event::KeyRelease(e)) if e.detail == keycode => {
                // Without detectable auto-repeat, X sends a release and a press with the same
                // timestamp for each repeat. Treat that pair as the key still being held.
                std::thread::sleep(std::time::Duration::from_millis(8));
                let next = conn.poll_for_event().map_err(|e| format!("Lost the X11 connection: {e}"))?;
                if let Some(Event::KeyPress(p)) = &next {
                    if p.detail == keycode && p.time.wrapping_sub(e.time) <= 1 {
                        continue;
                    }
                }
                pending = next;
                if down {
                    down = false;
                    on_event(HotkeyEvent::Released);
                }
            }
            Some(_) => {}
            None => std::thread::sleep(std::time::Duration::from_millis(15)),
        }
    }
}

fn keycode_for(conn: &impl Connection, keysym: u32) -> Option<u8> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = conn.get_keyboard_mapping(min, max - min + 1).ok()?.reply().ok()?;
    let per = map.keysyms_per_keycode as usize;
    map.keysyms
        .chunks(per.max(1))
        .position(|syms| syms.contains(&keysym))
        .map(|i| min + i as u8)
}

/// Turns GDK modifier bits into the X modifier mask.
pub fn x_mods(gdk_mods: gdk::ModifierType) -> u16 {
    let mut m = 0u16;
    if gdk_mods.contains(gdk::ModifierType::SHIFT_MASK) {
        m |= u16::from(ModMask::SHIFT);
    }
    if gdk_mods.contains(gdk::ModifierType::CONTROL_MASK) {
        m |= u16::from(ModMask::CONTROL);
    }
    if gdk_mods.contains(gdk::ModifierType::MOD1_MASK) {
        m |= u16::from(ModMask::M1);
    }
    if gdk_mods.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::MOD4_MASK) {
        m |= u16::from(ModMask::M4);
    }
    m
}
