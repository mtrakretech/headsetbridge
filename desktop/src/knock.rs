//! What a second launch asks the running copy: show its window, or send files to a phone
//! (`hb-desktop --send FILE…`, e.g. from a file manager's "Send to phone").

use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub enum Knock {
    Show,
    Send(Vec<PathBuf>),
}

impl Knock {
    /// From the command line: `--send` followed by files.
    pub fn from_args(args: &[String]) -> Knock {
        match args.iter().position(|a| a == "--send") {
            Some(i) => Knock::Send(
                args[i + 1..].iter().filter(|a| !a.starts_with("--")).map(|a| std::path::absolute(a).unwrap_or_else(|_| PathBuf::from(a))).collect(),
            ),
            None => Knock::Show,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        match self {
            Knock::Show => b"show\n".to_vec(),
            Knock::Send(paths) => {
                let mut s = String::from("send\n");
                for p in paths {
                    s.push_str(&p.to_string_lossy());
                    s.push('\n');
                }
                s.into_bytes()
            }
        }
    }

    pub fn decode(b: &[u8]) -> Option<Knock> {
        let s = String::from_utf8_lossy(b);
        let mut lines = s.lines();
        match lines.next()? {
            "show" => Some(Knock::Show),
            "send" => Some(Knock::Send(lines.filter(|l| !l.is_empty()).map(PathBuf::from).collect())),
            _ => None,
        }
    }
}

/// Reads a whole knock (at most 64 KiB) from a local connection.
pub fn read(s: &mut impl std::io::Read) -> Option<Knock> {
    use std::io::Read;
    let mut buf = Vec::new();
    let _ = s.take(64 * 1024).read_to_end(&mut buf);
    Knock::decode(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let k = Knock::Send(vec!["/a b/c.mp3".into(), "/x/ك.txt".into()]);
        assert_eq!(Knock::decode(&k.encode()), Some(k));
        assert_eq!(Knock::decode(&Knock::Show.encode()), Some(Knock::Show));
        assert_eq!(Knock::decode(b"show"), Some(Knock::Show), "old copies send no newline… still fine");
        assert_eq!(Knock::decode(b"bogus"), None);
    }

    #[test]
    fn args() {
        let a: Vec<String> = ["hb", "--send", "/t/a.txt", "/t/b.txt"].iter().map(|s| s.to_string()).collect();
        assert_eq!(Knock::from_args(&a), Knock::Send(vec!["/t/a.txt".into(), "/t/b.txt".into()]));
        assert_eq!(Knock::from_args(&["hb".to_string()]), Knock::Show);
    }
}
