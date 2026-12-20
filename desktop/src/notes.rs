//! Recent phone notifications shown on the PC (newest first, at most 50).

use hb_core::identity::Fingerprint;
use std::time::Instant;

const MAX: usize = 50;

#[derive(Clone, Debug)]
pub struct Note {
    pub fp: Fingerprint,
    /// Phone name, for display.
    pub phone: String,
    pub id: String,
    pub app: String,
    pub title: String,
    pub text: String,
    pub call: bool,
    pub at: Instant,
    /// The phone said this one can be answered from the PC.
    pub can_reply: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Notes {
    items: Vec<Note>,
}

impl Notes {
    /// Adds a note, replacing an earlier one from the same phone with the same id.
    pub fn push(&mut self, n: Note) {
        self.remove(n.fp, &n.id);
        self.items.insert(0, n);
        self.items.truncate(MAX);
    }

    pub fn remove(&mut self, fp: Fingerprint, id: &str) {
        self.items.retain(|x| !(x.fp == fp && x.id == id));
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn list(&self) -> &[Note] {
        &self.items
    }

    pub fn set_can_reply(&mut self, fp: Fingerprint, id: &str, can: bool) {
        for n in self.items.iter_mut().filter(|n| n.fp == fp && n.id == id) {
            n.can_reply = can;
        }
    }
}

/// One past notification, kept on disk for "History".
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Past {
    pub phone: String,
    pub app: String,
    pub title: String,
    pub text: String,
    pub call: bool,
    /// Seconds since 1970 (UTC).
    pub at: i64,
}

/// Notification history (newest first), pruned by age and count, saved as JSON.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub items: Vec<Past>,
}

const HISTORY_MAX: usize = 3000;

impl History {
    pub fn load(path: &std::path::Path) -> History {
        let items = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        History { items }
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&self.items).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, path)
    }

    /// Adds `p` (an update of the same message replaces the previous copy) and drops entries
    /// older than `days` (0 keeps nothing).
    pub fn add(&mut self, p: Past, days: u32, now: i64) {
        self.items.retain(|x| !(x.phone == p.phone && x.app == p.app && x.title == p.title && x.text == p.text));
        self.items.insert(0, p);
        self.prune(days, now);
    }

    pub fn prune(&mut self, days: u32, now: i64) {
        let oldest = now - days as i64 * 86_400;
        self.items.retain(|x| x.at > oldest);
        self.items.truncate(HISTORY_MAX);
    }

    /// Entries whose app, title, text or phone contain `q` (case ignored); all when empty.
    pub fn search(&self, q: &str) -> Vec<&Past> {
        let q = q.trim().to_lowercase();
        self.items.iter().filter(|x| q.is_empty() || [&x.app, &x.title, &x.text, &x.phone].iter().any(|f| f.to_lowercase().contains(&q))).collect()
    }
}

/// Quiet hours: start and end as minutes after midnight; the span may cross midnight.
pub fn in_quiet_hours(start: u16, end: u16, now_min: u16) -> bool {
    match start.cmp(&end) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Less => now_min >= start && now_min < end,
        std::cmp::Ordering::Greater => now_min >= start || now_min < end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(b: u8) -> Fingerprint {
        Fingerprint([b; 32])
    }

    fn note(f: u8, id: &str, title: &str) -> Note {
        Note {
            fp: fp(f),
            phone: "P".into(),
            id: id.into(),
            app: "A".into(),
            title: title.into(),
            text: String::new(),
            call: false,
            at: Instant::now(),
            can_reply: false,
        }
    }

    #[test]
    fn update_replaces_and_moves_to_top() {
        let mut n = Notes::default();
        n.push(note(1, "a", "first"));
        n.push(note(1, "b", "second"));
        n.push(note(1, "a", "first, edited"));
        let titles: Vec<_> = n.list().iter().map(|x| x.title.as_str()).collect();
        assert_eq!(titles, ["first, edited", "second"]);
    }

    #[test]
    fn same_id_from_two_phones_kept_apart() {
        let mut n = Notes::default();
        n.push(note(1, "a", "x"));
        n.push(note(2, "a", "y"));
        assert_eq!(n.list().len(), 2);
        n.remove(fp(2), "a");
        assert_eq!(n.list()[0].title, "x");
    }

    fn past(app: &str, title: &str, at: i64) -> Past {
        Past { phone: "P".into(), app: app.into(), title: title.into(), text: String::new(), call: false, at }
    }

    #[test]
    fn history_prunes_by_age_and_dedupes() {
        let mut h = History::default();
        let day = 86_400;
        h.add(past("WhatsApp", "old", 0), 7, 0);
        h.add(past("WhatsApp", "hi", 9 * day), 7, 9 * day);
        assert_eq!(h.items.len(), 1, "8-day-old entry dropped");
        h.add(past("WhatsApp", "hi", 9 * day + 5), 7, 9 * day + 5);
        assert_eq!(h.items.len(), 1, "same message not listed twice");
        h.add(past("Telegram", "Lunch?", 9 * day + 9), 7, 9 * day + 9);
        assert_eq!(h.search("lunch").len(), 1);
        assert_eq!(h.search("WHATS").len(), 1);
        assert_eq!(h.search("").len(), 2);
        h.prune(0, 9 * day + 10);
        assert!(h.items.is_empty(), "0 days keeps nothing");
    }

    #[test]
    fn history_saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.json");
        let mut h = History::default();
        h.add(past("SMS", "code 1234", 100), 30, 100);
        h.save(&path).unwrap();
        assert_eq!(History::load(&path).items, h.items);
    }

    #[test]
    fn quiet_hours_cross_midnight() {
        assert!(in_quiet_hours(22 * 60, 7 * 60, 23 * 60));
        assert!(in_quiet_hours(22 * 60, 7 * 60, 60));
        assert!(!in_quiet_hours(22 * 60, 7 * 60, 12 * 60));
        assert!(in_quiet_hours(13 * 60, 14 * 60, 13 * 60 + 30));
        assert!(!in_quiet_hours(13 * 60, 14 * 60, 14 * 60));
        assert!(!in_quiet_hours(600, 600, 600), "same start and end = off");
    }

    #[test]
    fn keeps_at_most_fifty() {
        let mut n = Notes::default();
        for i in 0..60 {
            n.push(note(1, &i.to_string(), &i.to_string()));
        }
        assert_eq!(n.list().len(), 50);
        assert_eq!(n.list()[0].title, "59");
    }
}
