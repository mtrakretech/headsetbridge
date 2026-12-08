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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(b: u8) -> Fingerprint {
        Fingerprint([b; 32])
    }

    fn note(f: u8, id: &str, title: &str) -> Note {
        Note { fp: fp(f), phone: "P".into(), id: id.into(), app: "A".into(), title: title.into(), text: String::new(), call: false, at: Instant::now() }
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
