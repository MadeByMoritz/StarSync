// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! Files that arrive from the phone. A name from the other side never
//! steers where something is written, nothing that exists is overwritten,
//! and what did not arrive whole is removed again.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::identity::hex;

/// Files announced as larger than this are not taken.
pub const SIZE_LIMIT: i64 = 16 * 1024 * 1024 * 1024;

/// Only the last part of a path, without anything that steers.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim().trim_start_matches('.').trim();
    let mut out: String = clean.chars().take(120).collect();
    if out.is_empty() {
        out = "Datei".to_owned();
    }
    out
}

/// `name`, or `name (2)`, `name (3)` … before the extension.
fn numbered(name: &str, n: u32) -> String {
    if n < 2 {
        return name.to_owned();
    }
    match name.rfind('.').filter(|i| *i > 0) {
        Some(dot) => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        None => format!("{name} ({n})"),
    }
}

/// A file on its way in.
pub struct Arriving {
    file: Option<File>,
    part: PathBuf,
    dir: PathBuf,
    name: String,
    digest: Sha256,
    /// Bytes still expected; `None` when the size was not announced.
    left: Option<u64>,
    taken: u64,
}

impl Arriving {
    pub fn start(dir: &Path, name: &str, size: i64) -> io::Result<Self> {
        if size > SIZE_LIMIT {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "too large"));
        }
        fs::create_dir_all(dir)?;
        let name = safe_name(name);
        // The name while it arrives cannot collide with a finished file of
        // another transfer, and `create_new` never follows a link.
        let (part, file) = (0..10_000u32)
            .find_map(|n| {
                let p = dir.join(format!(".{name}.{n}.teil"));
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&p)
                    .ok()
                    .map(|f| (p, f))
            })
            .ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "no free name"))?;
        Ok(Self {
            file: Some(file),
            part,
            dir: dir.to_owned(),
            name,
            digest: Sha256::new(),
            left: u64::try_from(size).ok(),
            taken: 0,
        })
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let n = data.len() as u64;
        if self.left.is_some_and(|l| n > l) || self.taken + n > SIZE_LIMIT as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "longer than announced",
            ));
        }
        if let Some(l) = &mut self.left {
            *l -= n;
        }
        self.taken += n;
        self.digest.update(data);
        match &mut self.file {
            Some(f) => f.write_all(data),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// Checks length and checksum and gives the file its name. Returns
    /// where it is now.
    pub fn finish(mut self, sha256: &str) -> io::Result<PathBuf> {
        let file = self.file.take().ok_or(io::ErrorKind::BrokenPipe)?;
        file.sync_all()?;
        drop(file);
        if self.left.is_some_and(|l| l != 0) {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "shorter than announced",
            ));
        }
        let sum = hex(&std::mem::take(&mut self.digest).finalize());
        if !sum.eq_ignore_ascii_case(sha256) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "checksum"));
        }
        for n in 1..10_000 {
            let to = self.dir.join(numbered(&self.name, n));
            // A hard link fails if the name is taken, so nothing is ever
            // overwritten, also when two files arrive at once.
            match fs::hard_link(&self.part, &to) {
                Ok(()) => {
                    let _ = fs::remove_file(&self.part);
                    self.part = PathBuf::new();
                    return Ok(to);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free name"))
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        if !self.part.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.part);
        }
    }
}

/// Checksum of a file as it is sent, in hexadecimal.
pub fn checksum(digest: Sha256) -> String {
    hex(&digest.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("starsync-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sum(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    #[test]
    fn names_cannot_steer() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\Users\\x\\bild.png"), "bild.png");
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name("..."), "Datei");
        assert_eq!(safe_name(""), "Datei");
        assert_eq!(safe_name("a\nb\u{0}c.txt"), "abc.txt");
        assert_eq!(safe_name("ordner/"), "Datei");
        assert_eq!(safe_name(&"ä".repeat(500)).chars().count(), 120);
        assert_eq!(numbered("bild.png", 2), "bild (2).png");
        assert_eq!(numbered("ohne", 3), "ohne (3)");
        assert_eq!(numbered("bild.png", 1), "bild.png");
    }

    #[test]
    fn a_file_arrives_and_nothing_is_overwritten() {
        let dir = scratch("arrive");
        fs::write(dir.join("foto.jpg"), b"schon da").unwrap();
        let mut a = Arriving::start(&dir, "/sdcard/DCIM/foto.jpg", 5).unwrap();
        a.write(b"hal").unwrap();
        a.write(b"lo").unwrap();
        let to = a.finish(&sum(b"hallo")).unwrap();
        assert_eq!(to, dir.join("foto (2).jpg"));
        assert_eq!(fs::read(&to).unwrap(), b"hallo");
        assert_eq!(fs::read(dir.join("foto.jpg")).unwrap(), b"schon da");
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "nothing is left over: {names:?}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_wrong_is_removed() {
        let dir = scratch("wrong");
        // Wrong checksum.
        let mut a = Arriving::start(&dir, "a.txt", 3).unwrap();
        a.write(b"abc").unwrap();
        assert!(a.finish(&sum(b"abd")).is_err());
        // Shorter than announced.
        let mut b = Arriving::start(&dir, "b.txt", 10).unwrap();
        b.write(b"abc").unwrap();
        assert!(b.finish(&sum(b"abc")).is_err());
        // Longer than announced.
        let mut c = Arriving::start(&dir, "c.txt", 2).unwrap();
        assert!(c.write(b"abc").is_err());
        drop(c);
        // Given up in the middle.
        let mut d = Arriving::start(&dir, "d.txt", 100).unwrap();
        d.write(b"abc").unwrap();
        drop(d);
        assert!(Arriving::start(&dir, "e.bin", SIZE_LIMIT + 1).is_err());
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            0,
            "everything is gone again"
        );
        // Without an announced size the checksum still decides.
        let mut f = Arriving::start(&dir, "f.txt", -1).unwrap();
        f.write(b"xyz").unwrap();
        assert!(f.finish(&sum(b"xyz")).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }
}
