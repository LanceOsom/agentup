//! A byte-for-byte copy of a single-file program, taken before it is updated.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub fn backup_path(dir: &Path, id: &str, exe: &Path) -> PathBuf {
    dir.join(id).join(exe.file_name().unwrap_or_default())
}

/// True when both files can be read and hold the same bytes.
pub fn same(a: &Path, b: &Path) -> bool {
    let compare = || -> io::Result<bool> {
        let (mut a, mut b) = (File::open(a)?, File::open(b)?);
        let len = a.metadata()?.len();
        if len != b.metadata()?.len() {
            return Ok(false);
        }
        let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
        let mut left = len;
        while left > 0 {
            let n = left.min(x.len() as u64) as usize;
            a.read_exact(&mut x[..n])?;
            b.read_exact(&mut y[..n])?;
            if x[..n] != y[..n] {
                return Ok(false);
            }
            left -= n as u64;
        }
        Ok(true)
    };
    compare().unwrap_or(false)
}

fn verified_copy(from: &Path, to: &Path) -> io::Result<()> {
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::copy(from, &tmp)?;
    if !same(from, &tmp) {
        return Err(io::Error::other("copy does not match the original"));
    }
    fs::rename(&tmp, to)
}

pub fn save(exe: &Path, backup: &Path) -> io::Result<()> {
    if let Some(dir) = backup.parent() {
        fs::create_dir_all(dir)?;
    }
    verified_copy(exe, backup)
}

/// Puts the saved bytes back. A running or broken file is moved aside, not overwritten.
pub fn restore(exe: &Path, backup: &Path) -> io::Result<()> {
    if same(exe, backup) {
        return Ok(());
    }
    if !backup.is_file() {
        return Err(io::Error::other("the saved copy is missing"));
    }
    let mut aside = exe.as_os_str().to_owned();
    aside.push(".agentup-bad");
    let aside = PathBuf::from(aside);
    if exe.exists() {
        let _ = fs::remove_file(&aside);
        fs::rename(exe, &aside)?;
    }
    verified_copy(backup, exe)?;
    let _ = fs::remove_file(aside);
    Ok(())
}
