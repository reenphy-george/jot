//! Settings, saved to ~/.config/jot/settings.json, readable only by you (it holds API keys).

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use crate::paths;

pub const PROVIDERS: [&str; 3] = ["Groq", "Grok (xAI)", "Claude"];
pub const SPEECH_ENGINES: [&str; 2] = ["Local", "Groq"];

/// Whisper models: (file stem, label).
pub const WHISPER_MODELS: [(&str, &str); 4] = [
    ("base.en-q5_1", "Fast"),
    ("small.en-q5_1", "Balanced"),
    ("medium.en-q5_0", "Accurate"),
    ("large-v3-turbo-q5_0", "Multilingual"),
];

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// One of PROVIDERS. With no key saved, simple splitting is used.
    pub provider: String,
    pub groq_api_key: String,
    pub groq_model: String,
    pub grok_api_key: String,
    pub grok_model: String,
    pub claude_api_key: String,
    /// "Local" (Whisper on this computer) or "Groq" (Groq's hosted Whisper; needs the Groq key).
    pub speech_engine: String,
    pub whisper_model: String,
    pub show_done: bool,
    pub stop_on_pause: bool,
    pub show_menu_count: bool,
    pub daily_reminder: bool,
    /// Minutes after midnight; 15:00 by default.
    pub reminder_minutes: u32,
    pub review_before_adding: bool,
    pub auto_listen: bool,
    /// GTK accelerator syntax, e.g. "<Control><Alt>space".
    pub hotkey: String,
    pub login_default_applied: bool,
    pub last_reminder_day: String,
    /// Look for a newer Jot on GitHub, by itself at most every 2 hours (see `last_update_check`).
    pub check_updates: bool,
    /// Unix time of the last check GitHub answered, so automatic checks wait 2 hours, across restarts too.
    pub last_update_check: i64,
    /// The newest version already announced with a notification, so each one is announced once.
    pub update_notified: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            provider: "Groq".into(),
            groq_api_key: String::new(),
            groq_model: "openai/gpt-oss-120b".into(),
            grok_api_key: String::new(),
            grok_model: "grok-4.3".into(),
            claude_api_key: String::new(),
            speech_engine: "Local".into(),
            whisper_model: "small.en-q5_1".into(),
            show_done: false,
            stop_on_pause: true,
            show_menu_count: false,
            daily_reminder: true,
            reminder_minutes: 15 * 60,
            review_before_adding: false,
            auto_listen: true,
            hotkey: "<Control><Alt>space".into(),
            login_default_applied: false,
            last_reminder_day: String::new(),
            check_updates: true,
            last_update_check: 0,
            update_notified: String::new(),
        }
    }
}

impl Settings {
    fn file() -> std::path::PathBuf {
        paths::config_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        let mut s: Settings = std::fs::read_to_string(Self::file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if !PROVIDERS.contains(&s.provider.as_str()) {
            s.provider = "Groq".into();
        }
        if !SPEECH_ENGINES.contains(&s.speech_engine.as_str()) {
            s.speech_engine = "Local".into();
        }
        if !WHISPER_MODELS.iter().any(|(m, _)| *m == s.whisper_model) {
            s.whisper_model = "small.en-q5_1".into();
        }
        s
    }

    pub fn save(&self) {
        let file = Self::file();
        let tmp = file.with_extension("tmp");
        let result = (|| -> std::io::Result<()> {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
            std::fs::rename(&tmp, &file)
        })();
        if let Err(e) = result {
            eprintln!("jot: couldn't save settings: {e}");
        }
    }

    /// The pause (seconds of silence) that ends listening, or None to keep listening.
    pub fn pause_to_finish(&self) -> Option<f64> {
        self.stop_on_pause.then_some(1.6)
    }
}
