//! Windows: one HeadsetBridge per user. The running copy listens on a fixed localhost port;
//! a second launch knocks there (the running copy shows its window) and exits.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PORT: u16 = 47829;

pub fn socket_path() -> PathBuf {
    PathBuf::from(format!("127.0.0.1:{PORT}"))
}

pub enum Claim {
    First(TcpListener),
    AlreadyRunning,
}

pub fn claim(_path: &Path, wait: Duration) -> std::io::Result<Claim> {
    let deadline = Instant::now() + wait;
    loop {
        match TcpListener::bind(("127.0.0.1", PORT)) {
            Ok(l) => return Ok(Claim::First(l)),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {}
            Err(e) => return Err(e),
        }
        if Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        if let Ok(mut s) = TcpStream::connect_timeout(&([127, 0, 0, 1], PORT).into(), Duration::from_secs(1)) {
            let _ = s.write_all(b"show\n");
        }
        return Ok(Claim::AlreadyRunning);
    }
}

pub fn listen(l: TcpListener, show: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for mut s in l.incoming().flatten() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let mut buf = [0u8; 8];
                if s.read(&mut buf).is_ok_and(|n| buf[..n].starts_with(b"show")) {
                    show();
                }
            }
        })
        .expect("spawn single-instance thread");
}
