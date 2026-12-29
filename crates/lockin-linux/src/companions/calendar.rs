//! Local Actuals calendar journal (JSON + ICS mirror) for Linux desktop parity.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalCalendarEntry {
    pub event_id: String,
    pub title: String,
    pub note: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub auto_logged: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LocalCalendarStore {
    json_path: PathBuf,
    ics_path: PathBuf,
}

impl LocalCalendarStore {
    #[must_use]
    pub fn open(state_dir: &Path) -> Self {
        let dir = state_dir.join("calendar");
        Self {
            json_path: dir.join("actuals.json"),
            ics_path: dir.join("actuals.ics"),
        }
    }

    #[must_use]
    pub fn entries_for_day(&self, now_unix_ms: i64) -> Vec<LocalCalendarEntry> {
        let day_start = now_unix_ms - (now_unix_ms.rem_euclid(86_400_000));
        let day_end = day_start + 86_400_000;
        self.load_all()
            .into_iter()
            .filter(|e| e.end_ms > day_start && e.start_ms < day_end)
            .collect()
    }

    /// Inserts or updates a manual Actuals entry and mirrors to `actuals.ics`.
    ///
    /// # Errors
    /// Returns an IO error if persisting the store fails.
    pub fn upsert_entry(
        &self,
        start_ms: i64,
        end_ms: i64,
        title: String,
        note: String,
        event_id: String,
    ) -> io::Result<()> {
        let mut all = self.load_all();
        let id = if event_id.is_empty() {
            format!("linux-{start_ms}-{}", all.len() + 1)
        } else {
            event_id
        };
        let entry = LocalCalendarEntry {
            event_id: id.clone(),
            title,
            note,
            start_ms,
            end_ms,
            auto_logged: false,
        };
        if let Some(slot) = all.iter_mut().find(|e| e.event_id == id) {
            *slot = entry;
        } else {
            all.push(entry);
        }
        all.sort_by_key(|e| e.start_ms);
        if let Some(parent) = self.json_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(&all).map_err(io::Error::other)?;
        fs::write(&self.json_path, json)?;
        fs::write(&self.ics_path, render_ics(&all))?;
        Ok(())
    }

    fn load_all(&self) -> Vec<LocalCalendarEntry> {
        fs::read_to_string(&self.json_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
}

fn render_ics(entries: &[LocalCalendarEntry]) -> String {
    let mut out =
        String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Lock-In//Linux Actuals//EN\r\n");
    for e in entries {
        out.push_str("BEGIN:VEVENT\r\n");
        out.push_str(&format!("UID:{}@lockin.local\r\n", e.event_id));
        out.push_str(&format!("SUMMARY:{}\r\n", e.title.replace('\n', " ")));
        if !e.note.is_empty() {
            out.push_str(&format!("DESCRIPTION:{}\r\n", e.note.replace('\n', "\\n")));
        }
        out.push_str("X-LOCKIN-SOURCE:desktop\r\n");
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}
