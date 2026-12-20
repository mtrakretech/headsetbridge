//! Recording a phone's stream to a WAV file (16-bit PCM), as heard after the equalizer.

use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub struct WavWriter {
    file: std::io::BufWriter<std::fs::File>,
    data_bytes: u32,
    pub path: PathBuf,
}

impl WavWriter {
    pub fn create(path: &Path, rate: u32, channels: u16) -> std::io::Result<WavWriter> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let block = channels * 2;
        file.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
        file.write_all(&16u32.to_le_bytes())?;
        file.write_all(&1u16.to_le_bytes())?; // PCM
        file.write_all(&channels.to_le_bytes())?;
        file.write_all(&rate.to_le_bytes())?;
        file.write_all(&(rate * block as u32).to_le_bytes())?;
        file.write_all(&block.to_le_bytes())?;
        file.write_all(&16u16.to_le_bytes())?;
        file.write_all(b"data\0\0\0\0")?;
        Ok(WavWriter { file, data_bytes: 0, path: path.to_path_buf() })
    }

    pub fn write(&mut self, pcm: &[i16]) -> std::io::Result<()> {
        // WAV sizes are 32-bit: stop growing just before 4 GiB (about 6 hours of stereo).
        if self.data_bytes as u64 + pcm.len() as u64 * 2 > u32::MAX as u64 - 64 {
            return Ok(());
        }
        for s in pcm {
            self.file.write_all(&s.to_le_bytes())?;
        }
        self.data_bytes += pcm.len() as u32 * 2;
        Ok(())
    }

    /// Writes the sizes into the header and closes the file.
    pub fn finish(mut self) -> std::io::Result<PathBuf> {
        self.file.seek(SeekFrom::Start(4))?;
        self.file.write_all(&(36 + self.data_bytes).to_le_bytes())?;
        self.file.seek(SeekFrom::Start(40))?;
        self.file.write_all(&self.data_bytes.to_le_bytes())?;
        self.file.flush()?;
        Ok(self.path)
    }
}

/// `~/Music/HeadsetBridge/<phone> <date time>.wav`
pub fn new_path(phone: &str) -> PathBuf {
    let dir = directories::UserDirs::new()
        .and_then(|u| u.audio_dir().map(Path::to_path_buf))
        .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join("Music")))
        .unwrap_or_else(std::env::temp_dir)
        .join("HeadsetBridge");
    let safe: String = phone.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    dir.join(format!("{} {}.wav", safe.trim(), chrono::Local::now().format("%Y-%m-%d %H.%M.%S")))
}

/// Shows a folder in the system's file manager.
pub fn open_folder(dir: &Path) {
    #[cfg(windows)]
    let cmd = "explorer";
    #[cfg(not(windows))]
    let cmd = "xdg-open";
    let _ = std::process::Command::new(cmd).arg(dir).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_and_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = WavWriter::create(&dir.path().join("a.wav"), 48_000, 2).unwrap();
        w.write(&[1, -1, 2, -2]).unwrap();
        let path = w.finish().unwrap();
        let b = std::fs::read(path).unwrap();
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 8);
        assert_eq!(b.len(), 44 + 8);
        assert_eq!(i16::from_le_bytes([b[46], b[47]]), -1);
    }

    #[test]
    fn file_name_is_safe() {
        let p = new_path("Ali's/Phone");
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("Ali_s_Phone ") && name.ends_with(".wav"), "{name}");
    }
}
