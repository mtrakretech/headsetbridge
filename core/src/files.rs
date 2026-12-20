//! File transfer between a phone and the PC over the control stream: an offer, chunks in
//! order, then done (or cancel). The receiving side writes `<name>.part` and renames it when
//! complete; names are cleaned so a sender can never write outside the target folder.

use crate::proto::ControlMsg;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Bytes per chunk: a chunk message must stay under the 64 KiB frame limit.
pub const CHUNK: usize = 48 * 1024;
/// Largest file accepted.
pub const MAX_SIZE: u64 = 4 * 1024 * 1024 * 1024;

/// A file name safe to create inside a folder: no folders, no hidden or empty names.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars().map(|c| if c.is_control() || ":*?\"<>|".contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    let cleaned: String = cleaned.chars().take(150).collect();
    if cleaned.is_empty() { "file".into() } else { cleaned }
}

/// `dir/name`, or `dir/name (2)` and so on if that exists.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap()
}

/// Whether `m` belongs to a file transfer (`Incoming::handle` returns None both for other
/// messages and for chunks that need no progress report).
pub fn is_file_msg(m: &ControlMsg) -> bool {
    matches!(m, ControlMsg::FileOffer { .. } | ControlMsg::FileChunk { .. } | ControlMsg::FileDone { .. } | ControlMsg::FileCancel { .. })
}

/// What happened to an incoming file.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Started { id: u64, name: String, size: u64 },
    Progress { id: u64, received: u64, size: u64 },
    Saved { id: u64, path: PathBuf },
    Failed { id: u64, name: String, reason: String },
}

struct Part {
    name: String,
    size: u64,
    got: u64,
    tmp: PathBuf,
    file: std::io::BufWriter<std::fs::File>,
}

/// Receives files into one folder.
pub struct Incoming {
    dir: PathBuf,
    parts: HashMap<u64, Part>,
}

impl Incoming {
    pub fn new(dir: PathBuf) -> Incoming {
        Incoming { dir, parts: HashMap::new() }
    }

    /// Handles a file message; other messages are ignored (returns None).
    pub fn handle(&mut self, m: &ControlMsg) -> Option<Event> {
        match m {
            ControlMsg::FileOffer { id, name, size } => {
                let name = safe_name(name);
                if *size > MAX_SIZE {
                    return Some(Event::Failed { id: *id, name, reason: "too large".into() });
                }
                let opened = std::fs::create_dir_all(&self.dir).and_then(|_| {
                    let tmp = self.dir.join(format!(".{name}.{id}.part"));
                    std::fs::File::create(&tmp).map(|f| (tmp, f))
                });
                match opened {
                    Ok((tmp, f)) => {
                        self.parts.insert(*id, Part { name: name.clone(), size: *size, got: 0, tmp, file: std::io::BufWriter::new(f) });
                        Some(Event::Started { id: *id, name, size: *size })
                    }
                    Err(e) => Some(Event::Failed { id: *id, name, reason: e.to_string() }),
                }
            }
            ControlMsg::FileChunk { id, data } => {
                let p = self.parts.get_mut(id)?;
                p.got += data.len() as u64;
                if p.got > p.size || p.file.write_all(data).is_err() {
                    return self.fail(*id, "write failed or too much data");
                }
                // Report about every 1 MiB, not every chunk.
                (p.got % (1024 * 1024) < data.len() as u64 || p.got == p.size).then_some(Event::Progress { id: *id, received: p.got, size: p.size })
            }
            ControlMsg::FileDone { id } => {
                let mut p = self.parts.remove(id)?;
                if p.got != p.size || p.file.flush().is_err() {
                    let _ = std::fs::remove_file(&p.tmp);
                    return Some(Event::Failed { id: *id, name: p.name, reason: format!("incomplete ({} of {} bytes)", p.got, p.size) });
                }
                drop(p.file);
                let path = free_path(&self.dir, &p.name);
                match std::fs::rename(&p.tmp, &path) {
                    Ok(()) => Some(Event::Saved { id: *id, path }),
                    Err(e) => Some(Event::Failed { id: *id, name: p.name, reason: e.to_string() }),
                }
            }
            ControlMsg::FileCancel { id } => self.fail(*id, "cancelled"),
            _ => None,
        }
    }

    fn fail(&mut self, id: u64, reason: &str) -> Option<Event> {
        let p = self.parts.remove(&id)?;
        drop(p.file);
        let _ = std::fs::remove_file(&p.tmp);
        Some(Event::Failed { id, name: p.name, reason: reason.into() })
    }

    /// Drops every unfinished file (the connection ended).
    pub fn abort_all(&mut self) -> Vec<Event> {
        let ids: Vec<u64> = self.parts.keys().copied().collect();
        ids.into_iter().filter_map(|id| self.fail(id, "connection lost")).collect()
    }
}

/// A new transfer id, unique within this run (clock plus a counter).
pub fn new_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    t ^ (N.fetch_add(1, Ordering::Relaxed) << 48)
}

/// Reads `path` and calls `send` with the offer, every chunk and done. `send` returning false
/// stops the transfer (a cancel is sent). Returns the bytes sent.
pub fn send_file(path: &Path, id: u64, mut send: impl FnMut(ControlMsg) -> bool) -> std::io::Result<u64> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    send_reader(&mut f, &name, size, id, &mut send)
}

/// Like `send_file`, from any reader of known size.
pub fn send_reader(r: &mut impl Read, name: &str, size: u64, id: u64, send: &mut impl FnMut(ControlMsg) -> bool) -> std::io::Result<u64> {
    if !send(ControlMsg::FileOffer { id, name: safe_name(name), size }) {
        return Ok(0);
    }
    let mut buf = vec![0u8; CHUNK];
    let mut sent = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sent += n as u64;
        if !send(ControlMsg::FileChunk { id, data: buf[..n].to_vec() }) {
            send(ControlMsg::FileCancel { id });
            return Ok(sent);
        }
    }
    send(if sent == size { ControlMsg::FileDone { id } } else { ControlMsg::FileCancel { id } });
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_the_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\\\Users\\\\a\\\\photo.jpg"), "photo.jpg");
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name(""), "file");
        assert_eq!(safe_name(".."), "file");
        assert_eq!(safe_name("a:b?.txt"), "a_b_.txt");
    }

    #[test]
    fn round_trip_and_name_clash() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..CHUNK * 3 + 123).map(|i| (i % 251) as u8).collect();
        let path = src.path().join("song.mp3");
        std::fs::write(&path, &data).unwrap();
        std::fs::write(dst.path().join("song.mp3"), b"old").unwrap();
        let mut inc = Incoming::new(dst.path().to_path_buf());
        let mut events = Vec::new();
        let sent = send_file(&path, 7, |m| {
            events.extend(inc.handle(&m));
            true
        })
        .unwrap();
        assert_eq!(sent, data.len() as u64);
        let Some(Event::Saved { path: out, .. }) = events.last().cloned() else { panic!("{events:?}") };
        assert_eq!(out.file_name().unwrap(), "song (2).mp3");
        assert_eq!(std::fs::read(out).unwrap(), data);
        assert_eq!(std::fs::read(dst.path().join("song.mp3")).unwrap(), b"old");
    }

    #[test]
    fn short_or_cancelled_transfers_leave_nothing() {
        let dst = tempfile::tempdir().unwrap();
        let mut inc = Incoming::new(dst.path().to_path_buf());
        inc.handle(&ControlMsg::FileOffer { id: 1, name: "a.bin".into(), size: 10 });
        inc.handle(&ControlMsg::FileChunk { id: 1, data: vec![1; 4] });
        assert!(matches!(inc.handle(&ControlMsg::FileDone { id: 1 }), Some(Event::Failed { .. })));
        inc.handle(&ControlMsg::FileOffer { id: 2, name: "b.bin".into(), size: 10 });
        assert!(matches!(inc.handle(&ControlMsg::FileChunk { id: 2, data: vec![0; 11] }), Some(Event::Failed { .. })));
        inc.handle(&ControlMsg::FileOffer { id: 3, name: "c.bin".into(), size: 10 });
        assert_eq!(inc.abort_all().len(), 1);
        assert_eq!(std::fs::read_dir(dst.path()).unwrap().count(), 0, "no files or .part left");
        assert!(matches!(inc.handle(&ControlMsg::FileOffer { id: 4, name: "x".into(), size: MAX_SIZE + 1 }), Some(Event::Failed { .. })));
    }

    #[test]
    fn chunk_fits_a_frame() {
        let m = ControlMsg::FileChunk { id: u64::MAX, data: vec![0xff; CHUNK] };
        assert!(postcard::to_allocvec(&m).unwrap().len() < crate::proto::MAX_CTRL_FRAME - 64);
    }
}
