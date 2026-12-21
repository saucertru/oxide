//! RustcordiaSetup.exe is this same program with the download's files packed onto its end, so the
//! installer is ours and looks like the rest of Rustcordia.
//!
//! The end of the file holds a brotli-compressed tar of the download folder, then its length as 8
//! little-endian bytes, then `TAIL`. `scripts/release.py` writes it.

use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
};

use crate::{Result, home::Home, launch, win};

const TAIL: &[u8; 8] = b"RCSETUP1";

/// Where the packed files start in `exe`, and how long they are.
pub fn packed(exe: &Path) -> Option<(u64, u64)> {
    let mut file = File::open(exe).ok()?;
    let size = file.metadata().ok()?.len();
    if size < 16 {
        return None;
    }
    file.seek(SeekFrom::Start(size - 16)).ok()?;
    let mut end = [0; 16];
    file.read_exact(&mut end).ok()?;
    if &end[8..] != TAIL {
        return None;
    }
    let len = u64::from_le_bytes(end[..8].try_into().ok()?);
    (len > 0 && len <= size - 16).then(|| (size - 16 - len, len))
}

/// Unpacks into a new folder and installs from it. `progress` goes from 0 to 1.
pub fn install(home: &Home, exe: &Path, progress: &dyn Fn(f32)) -> Result<()> {
    let (start, len) = packed(exe).ok_or("This installer is damaged. Download it again.")?;
    let work = std::env::temp_dir().join(format!("rustcordia-setup-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;
    let done = (|| -> Result<()> {
        let mut file = File::open(exe)?;
        file.seek(SeekFrom::Start(start))?;
        let counted = Counted { inner: file.take(len), read: 0, len, progress };
        unpack(brotli_decompressor::Decompressor::new(counted, 64 * 1024), &work)?;
        progress(0.92);
        let plain = work.join(crate::home::EXE);
        if crate::setup::packed(&plain).is_some() || !plain.is_file() {
            return Err("This installer is damaged. Download it again.".into());
        }
        home.install_from(&plain)?;
        win::add_shortcuts(&home.exe())?;
        win::register(&home.exe())?;
        let discord = launch::choose(home, &home.settings(), None);
        win::release_discord(&home.exe(), discord.map(|discord| discord.exe).as_deref());
        progress(1.0);
        Ok(())
    })();
    let _ = fs::remove_dir_all(&work);
    done
}

fn unpack(from: impl Read, to: &Path) -> Result<()> {
    let mut tar = tar::Archive::new(from);
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path: PathBuf = entry.path()?.into_owned();
        if !entry.header().entry_type().is_file() {
            continue;
        }
        if !path.components().all(|part| matches!(part, Component::Normal(_))) {
            return Err("This installer has a file with an unsafe path.".into());
        }
        let file = to.join(&path);
        fs::create_dir_all(file.parent().unwrap_or(to))?;
        std::io::copy(&mut entry, &mut File::create(file)?)?;
    }
    Ok(())
}

/// Reports how much of the packed files has been read.
struct Counted<'a, R> {
    inner: R,
    read: u64,
    len: u64,
    progress: &'a dyn Fn(f32),
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.read += read as u64;
        (self.progress)(self.read as f32 / self.len.max(1) as f32 * 0.9);
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_a_real_tail() {
        let dir = std::env::temp_dir().join(format!("rustcordia-setup-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("setup.exe");
        let mut bytes = b"MZ program".to_vec();
        bytes.extend_from_slice(b"PACKED");
        bytes.extend_from_slice(&6_u64.to_le_bytes());
        bytes.extend_from_slice(TAIL);
        fs::write(&exe, &bytes).unwrap();
        assert_eq!(packed(&exe), Some((10, 6)));
        fs::write(&exe, b"MZ just a program, nothing packed").unwrap();
        assert_eq!(packed(&exe), None);
        let mut lying = b"MZ".to_vec();
        lying.extend_from_slice(&999_u64.to_le_bytes());
        lying.extend_from_slice(TAIL);
        fs::write(&exe, &lying).unwrap();
        assert_eq!(packed(&exe), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
