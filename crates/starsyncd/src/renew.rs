// SPDX-License-Identifier: LicenseRef-MOL-1.0
//! After an update of the package the program on disk is a newer one than
//! the one that runs, and the service would stay the old one until the next
//! sign-in. It notices that another file lies where it was started from and
//! starts that one in its own place, once nothing is being transferred.

use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How many looks in a row must find the other file before the service
/// gives way: the package manager writes several files, one after another.
pub const SETTLED: u32 = 5;

/// The program this process was started from.
pub struct Own {
    path: PathBuf,
    /// Device and file number, which a replaced file does not share.
    file: (u64, u64),
}

fn file_of(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    meta.is_file().then(|| (meta.dev(), meta.ino()))
}

impl Own {
    /// To be asked at the start: later the system names the old file as
    /// deleted.
    pub fn at_start() -> Option<Own> {
        Own::of(std::env::current_exe().ok()?)
    }

    fn of(path: PathBuf) -> Option<Own> {
        let file = file_of(&path)?;
        Some(Own { path, file })
    }

    /// Whether another program lies where this one was started from. A
    /// program that is gone (the package was removed) is not another one.
    pub fn replaced(&self) -> bool {
        file_of(&self.path).is_some_and(|now| now != self.file)
    }

    /// Starts the program on disk in place of this process. Returns only
    /// when that failed.
    pub fn start_again(&self) -> io::Error {
        Command::new(&self.path).exec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_program_is_noticed_and_a_removed_one_is_not() {
        let dir = std::env::temp_dir().join(format!("starsync-renew-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let program = dir.join("starsyncd");
        std::fs::write(&program, b"one").unwrap_or_else(|e| panic!("{e}"));
        let own = Own::of(program.clone()).unwrap_or_else(|| panic!("no file"));
        assert!(!own.replaced());
        // Written anew in place: the same file, as an editor would do it.
        std::fs::write(&program, b"same file").unwrap_or_else(|e| panic!("{e}"));
        assert!(!own.replaced());
        // The package manager writes beside it and renames.
        let fresh = dir.join("starsyncd.dpkg-new");
        std::fs::write(&fresh, b"two").unwrap_or_else(|e| panic!("{e}"));
        std::fs::rename(&fresh, &program).unwrap_or_else(|e| panic!("{e}"));
        assert!(own.replaced());
        std::fs::remove_file(&program).unwrap_or_else(|e| panic!("{e}"));
        assert!(!own.replaced());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
