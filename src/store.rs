//! Tasks, saved as JSON in the same shape as the macOS app's tasks.json,
//! so the file can be copied between the two.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::PathBuf;

use crate::paths;

/// Dates are written like Swift's `.iso8601` (whole seconds, "Z"), which the Mac app can read.
mod iso {
    use super::*;
    pub fn ser<S: Serializer>(d: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
    }
    pub fn de<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
        let s = String::deserialize(d)?;
        DateTime::parse_from_rfc3339(&s)
            .map(|d| d.with_timezone(&Utc))
            .map_err(serde::de::Error::custom)
    }
    pub fn ser_opt<S: Serializer>(d: &Option<DateTime<Utc>>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(d) => ser(d, s),
            None => s.serialize_none(),
        }
    }
    pub fn de_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DateTime<Utc>>, D::Error> {
        let s: Option<String> = Option::deserialize(d)?;
        s.map(|s| {
            DateTime::parse_from_rfc3339(&s)
                .map(|d| d.with_timezone(&Utc))
                .map_err(serde::de::Error::custom)
        })
        .transpose()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskItem {
    pub id: String,
    pub title: String,
    /// Start of the day it belongs to (kept for the Mac app; always the day it was created).
    #[serde(serialize_with = "iso::ser", deserialize_with = "iso::de")]
    pub date: DateTime<Utc>,
    #[serde(default)]
    pub done: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "iso::ser_opt",
        deserialize_with = "iso::de_opt"
    )]
    pub done_at: Option<DateTime<Utc>>,
    #[serde(serialize_with = "iso::ser", deserialize_with = "iso::de")]
    pub created_at: DateTime<Utc>,
    /// What was actually said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoken: Option<String>,
}

impl TaskItem {
    pub fn new(title: &str, created_at: DateTime<Utc>, spoken: Option<String>) -> TaskItem {
        TaskItem {
            id: uuid::Uuid::new_v4().to_string().to_uppercase(),
            title: title.to_string(),
            date: start_of_local_day(created_at),
            done: false,
            done_at: None,
            created_at,
            spoken,
        }
    }

    pub fn local_day(&self) -> NaiveDate {
        self.created_at.with_timezone(&Local).date_naive()
    }
}

fn start_of_local_day(d: DateTime<Utc>) -> DateTime<Utc> {
    let day = d.with_timezone(&Local).date_naive();
    day.and_hms_opt(0, 0, 0)
        .and_then(|n| n.and_local_timezone(Local).earliest())
        .map(|l| l.with_timezone(&Utc))
        .unwrap_or(d)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    Pending,
    Done,
    All,
}

impl Filter {
    pub const ALL: [Filter; 3] = [Filter::Pending, Filter::Done, Filter::All];
    pub fn label(self) -> &'static str {
        match self {
            Filter::Pending => "Pending",
            Filter::Done => "Done",
            Filter::All => "All",
        }
    }
}

pub struct DayGroup {
    pub title: String,
    pub items: Vec<TaskItem>,
}

pub struct TaskStore {
    pub tasks: Vec<TaskItem>,
    file: PathBuf,
}

impl TaskStore {
    pub fn load() -> TaskStore {
        let file = paths::data_dir().join("tasks.json");
        let tasks = match std::fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<Vec<TaskItem>>(&text) {
                Ok(mut t) => {
                    // Every task belongs to the day it was created (as in the Mac app).
                    for task in &mut t {
                        task.date = start_of_local_day(task.created_at);
                    }
                    t
                }
                Err(e) => {
                    // Keep the unreadable file rather than overwrite it.
                    let backup = file.with_extension("broken.json");
                    let _ = std::fs::rename(&file, &backup);
                    eprintln!("jot: tasks.json couldn't be read ({e}); moved to {}", backup.display());
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        TaskStore { tasks, file }
    }

    pub fn file(&self) -> &PathBuf {
        &self.file
    }

    fn save(&self) {
        let tmp = self.file.with_extension("tmp");
        let result = serde_json::to_string_pretty(&self.tasks)
            .map_err(std::io::Error::other)
            .and_then(|json| std::fs::write(&tmp, json))
            .and_then(|_| std::fs::rename(&tmp, &self.file));
        if let Err(e) = result {
            eprintln!("jot: couldn't save tasks: {e}");
        }
    }

    // Changes

    pub fn add(&mut self, items: Vec<TaskItem>) {
        self.tasks.extend(items);
        self.save();
    }

    pub fn upsert(&mut self, item: TaskItem) {
        match self.tasks.iter_mut().find(|t| t.id == item.id) {
            Some(t) => *t = item,
            None => self.tasks.push(item),
        }
        self.save();
    }

    pub fn upsert_all(&mut self, items: Vec<TaskItem>) {
        for item in items {
            match self.tasks.iter_mut().find(|t| t.id == item.id) {
                Some(t) => *t = item,
                None => self.tasks.push(item),
            }
        }
        self.save();
    }

    pub fn remove(&mut self, ids: &[String]) {
        self.tasks.retain(|t| !ids.contains(&t.id));
        self.save();
    }

    pub fn get(&self, id: &str) -> Option<TaskItem> {
        self.tasks.iter().find(|t| t.id == id).cloned()
    }

    // Reading

    pub fn pending_count(&self) -> usize {
        self.tasks.iter().filter(|t| !t.done).count()
    }

    pub fn done_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.done).count()
    }

    pub fn pending_titles(&self) -> Vec<String> {
        let mut p: Vec<&TaskItem> = self.tasks.iter().filter(|t| !t.done).collect();
        p.sort_by_key(|t| t.created_at);
        p.into_iter().map(|t| t.title.clone()).collect()
    }

    /// Tasks grouped by the day they were created, newest day first.
    pub fn groups(&self, filter: Filter, query: &str) -> Vec<DayGroup> {
        let q = query.trim().to_lowercase();
        let today = Local::now().date_naive();
        let mut shown: Vec<(usize, &TaskItem)> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| match filter {
                Filter::All => true,
                Filter::Done => t.done,
                Filter::Pending => !t.done,
            })
            .filter(|(_, t)| q.is_empty() || t.title.to_lowercase().contains(&q))
            .collect();
        // Newest first; tasks added together keep a stable order.
        shown.sort_by(|a, b| b.1.created_at.cmp(&a.1.created_at).then(b.0.cmp(&a.0)));

        let mut groups: Vec<(NaiveDate, DayGroup)> = Vec::new();
        for (_, t) in shown {
            let day = t.local_day();
            match groups.iter_mut().find(|(d, _)| *d == day) {
                Some((_, g)) => g.items.push(t.clone()),
                None => groups.push((day, DayGroup { title: day_label(day, today), items: vec![t.clone()] })),
            }
        }
        groups.sort_by(|a, b| b.0.cmp(&a.0));
        groups.into_iter().map(|(_, g)| g).collect()
    }
}

pub fn short_date(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
}

fn day_label(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        "Today".into()
    } else if day == today + Duration::days(1) {
        "Tomorrow".into()
    } else if day == today - Duration::days(1) {
        "Yesterday".into()
    } else if day.year() != today.year() {
        format!("{} {}", short_date(day), day.year())
    } else {
        short_date(day)
    }
}

/// The time shown under a task: when it was created, in the desktop's clock format.
pub fn row_time(t: &TaskItem, twelve_hour: bool) -> String {
    let d = t.created_at.with_timezone(&Local);
    if twelve_hour {
        d.format("%-I:%M %p").to_string()
    } else {
        d.format("%H:%M").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mac_format_and_writes_it_back() {
        let mac = r#"[{"id":"0F8A4B0E-9C1D-4E57-A0A2-1B2C3D4E5F60","title":"Call the bank","date":"2026-12-15T18:30:00Z","done":false,"createdAt":"2026-12-16T04:12:09Z","spoken":"call the bank"}]"#;
        let t: Vec<TaskItem> = serde_json::from_str(mac).unwrap();
        assert_eq!(t[0].title, "Call the bank");
        assert!(t[0].done_at.is_none());
        let out = serde_json::to_string(&t).unwrap();
        assert!(out.contains(r#""createdAt":"2026-12-16T04:12:09Z""#));
        assert!(!out.contains("doneAt"));
    }
}
