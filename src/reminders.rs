//! The daily reminder: a desktop notification listing every pending task.

use crate::app::Msg;

pub fn notify(pending: &[String], tx: async_channel::Sender<Msg>) {
    let title = if pending.len() == 1 { "1 pending task".to_string() } else { format!("{} pending tasks", pending.len()) };
    let mut lines: Vec<String> = pending.iter().take(6).map(|t| format!("• {t}")).collect();
    if pending.len() > 6 {
        lines.push(format!("+{} more", pending.len() - 6));
    }
    let body = lines.join("\n");
    std::thread::spawn(move || {
        let icon = crate::paths::icon_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "checkbox-checked-symbolic".into());
        let shown = notify_rust::Notification::new()
            .appname("Jot")
            .summary(&title)
            .body(&body)
            .icon(&icon)
            .action("default", "Open Jot")
            .show();
        match shown {
            Ok(handle) => handle.wait_for_action(|action| {
                if action == "default" {
                    let _ = tx.try_send(Msg::OpenFromNotification);
                }
            }),
            Err(e) => eprintln!("jot: couldn't show the reminder: {e}"),
        }
    });
}
