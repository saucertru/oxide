//! Updates from Rustcordia's GitHub releases, and Discord's own packages.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{
    Result,
    discord::{self, Version},
    home::{self, Home},
};

const RELEASES: &str = "https://github.com/saucertru/rustcordia/releases";
const LAUNCHER_FILE: &str = "rustcordia-windows-x86_64.exe";
const MOD_FILE: &str = "phoenix-windows-x86_64.dll";
const PLATFORM: &str = "windows-x86_64";
/// The Discord builds this version was made for, for when GitHub has no answer.
const BUNDLED: &str = include_str!("../../web/discord.json");

/// Tells the window how far along a download is, from 0 to 1.
pub type Progress<'a> = &'a dyn Fn(f32);

#[derive(Deserialize)]
struct Release {
    loader: String,
    /// SHA-256 of each file in the release.
    #[serde(default)]
    sha256: HashMap<String, String>,
}

#[derive(Debug, PartialEq)]
pub enum Update {
    Current,
    /// The mod is newer now.
    Mod(String),
    /// The launcher replaced itself and should start again.
    Launcher,
}

/// A Discord package on Discord's servers.
#[derive(Clone, Debug, Deserialize)]
pub struct Package {
    pub version: String,
    url: String,
    sha256: String,
    pub size: u64,
    previous: Option<Previous>,
}

#[derive(Clone, Debug, Deserialize)]
struct Previous {
    version: String,
}

impl Package {
    pub fn supports(&self, version: &Version) -> bool {
        std::iter::once(&self.version)
            .chain(self.previous.as_ref().map(|previous| &previous.version))
            .any(|known| Version::parse(known).as_ref() == Some(version))
    }
}

fn agent(whole: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build())
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .timeout_global(Some(whole))
        .user_agent("Rustcordia")
        .build()
        .into()
}

fn folder(prerelease: bool) -> String {
    // For testing against a server on this PC.
    if let Ok(site) = std::env::var("RUSTCORDIA_SITE")
        && site.starts_with("http://127.0.0.1:")
    {
        return site;
    }
    format!("{RELEASES}/{}", if prerelease { "download/prerelease" } else { "latest/download" })
}

fn text(url: &str) -> Result<String> {
    Ok(agent(Duration::from_secs(10)).get(url).call()?.body_mut().read_to_string()?)
}

/// Brings the mod, then the launcher, up to the newest release.
pub fn update(home: &Home, prerelease: bool, progress: Progress<'_>) -> Result<Update> {
    let folder = folder(prerelease);
    let release: Release = match text(&format!("{folder}/version.json")) {
        Ok(text) => serde_json::from_str(&text)?,
        Err(err) if err.to_string().contains("404") => {
            return Err("No Rustcordia release is published yet.".into());
        }
        Err(err) => return Err(format!("Couldn't check for updates: {err}").into()),
    };
    let have = home.mod_version().unwrap_or_default();
    // Versions start with their date, so they sort as text. A build made here
    // can be ahead of the newest release, and then nothing is replaced.
    if release.loader < have {
        return Ok(Update::Current);
    }
    let checked = |file: &str| -> Result<Vec<u8>> {
        let want = release.sha256.get(file).ok_or("The release lists no checksum.")?;
        let mut bytes = Vec::new();
        agent(Duration::from_secs(600))
            .get(format!("{folder}/{file}"))
            .call()
            .map_err(|err| err.to_string())
            .and_then(|mut response| {
                let size = response.body().content_length();
                copy(&mut response.body_mut().as_reader(), &mut bytes, size, progress, &AtomicBool::new(false))
                    .map_err(|err| err.to_string())
            })
            .map_err(|err| format!("Downloading {file} failed: {err}"))?;
        if hex(&Sha256::digest(&bytes)) != want.to_lowercase() {
            return Err(format!("{file} didn't match its checksum, so it wasn't installed.").into());
        }
        Ok(bytes)
    };
    let mut result = Update::Current;
    if release.loader > have {
        let dll = checked(MOD_FILE)?;
        let version = home::version_in(&dll).ok_or("The release's mod file is broken.")?;
        home.put_mod(&dll, &version)?;
        result = Update::Mod(version);
    }
    let mine = fs::read(home.exe()).map(|bytes| hex(&Sha256::digest(&bytes))).unwrap_or_default();
    if release.sha256.get(LAUNCHER_FILE).is_some_and(|want| want.to_lowercase() != mine) {
        home::put(&home.exe(), &checked(LAUNCHER_FILE)?)?;
        result = Update::Launcher;
    }
    Ok(result)
}

/// The Discord build to recommend.
pub fn supported(online: bool) -> Option<Package> {
    let read = |text: &str| -> Option<Package> {
        let pins: serde_json::Value = serde_json::from_str(text).ok()?;
        let package: Package = serde_json::from_value(pins["distros"][PLATFORM].clone()).ok()?;
        from_discord(&package.url).then_some(package)
    };
    online
        .then(|| text(&format!("{}/discord.json", folder(false))).ok())
        .flatten()
        .and_then(|text| read(&text))
        .or_else(|| read(BUNDLED))
}

/// Only Discord's own download servers, whatever the release says.
fn from_discord(url: &str) -> bool {
    url.strip_prefix("https://").and_then(|rest| rest.split_once('/')).is_some_and(|(host, path)| {
        host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
            && host.ends_with(".discordapp.net")
            && path.starts_with("distro/phoenix/")
    })
}

/// Downloads `package` and puts it in our standalone Discord folder, in place
/// of the one there.
pub fn install_discord(home: &Home, package: &Package, progress: Progress<'_>, stop: &AtomicBool) -> Result<PathBuf> {
    let root = discord::standalone(&home.local);
    let work = root.join("installing");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;
    let done = (|| {
        let file = work.join("package");
        let mut response = agent(Duration::from_secs(3600)).get(&package.url).call()?;
        copy(&mut response.body_mut().as_reader(), &mut File::create(&file)?, Some(package.size), &|part| progress(part * 0.85), stop)?;
        let mut hash = Sha256::new();
        std::io::copy(&mut File::open(&file)?, &mut HashWriter(&mut hash))?;
        if hex(&hash.finalize()) != package.sha256.to_lowercase() {
            return Err("Discord's download didn't match its checksum, so it wasn't installed.".into());
        }
        progress(0.9);
        unpack(File::open(&file)?, &work.join("app"), stop)?;
        replace_app(&root, &work.join("app"))
    })();
    let _ = fs::remove_dir_all(&work);
    done.map(|()| root)
}

/// A build that the mod's Updater page downloaded while Discord was open, in
/// `discord\<version>`, or `discord\manual` for one the user picked by hand.
pub fn finish_discord_update(home: &Home, discord: &discord::Discord) -> Result<bool> {
    if discord.root != discord::standalone(&home.local) {
        return Ok(false);
    }
    let waiting = home.dir.join("discord");
    let picked = waiting.join("manual");
    let staged = if picked.is_dir() {
        Some(picked)
    } else {
        fs::read_dir(&waiting)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| Some((Version::parse(entry.file_name().to_str()?)?, entry.path())))
            .max()
            .filter(|(version, _)| discord.version.as_ref().is_some_and(|have| version > have))
            .map(|(_, path)| path)
    };
    let Some(staged) = staged else {
        return Ok(false);
    };
    replace_app(&discord.root, &staged)?;
    let _ = fs::remove_dir_all(&waiting);
    Ok(true)
}

/// Swaps `new` in as `root\app`, putting the old one back if that fails.
fn replace_app(root: &Path, new: &Path) -> Result<()> {
    if discord::at(root.parent().unwrap_or(root), new).is_none() {
        return Err("The download doesn't hold Discord Phoenix.".into());
    }
    let (app, old) = (root.join("app"), root.join("app.old"));
    let _ = fs::remove_dir_all(&old);
    let had = app.exists();
    if had {
        fs::rename(&app, &old).map_err(|_| "Discord is still running. Quit it, then try again.")?;
    }
    if let Err(err) = fs::rename(new, &app) {
        if had {
            let _ = fs::rename(&old, &app);
        }
        return Err(err.into());
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

/// Discord packages are brotli-compressed tar files with the app in `files/`.
fn unpack(package: impl Read, to: &Path, stop: &AtomicBool) -> Result<()> {
    let mut tar = tar::Archive::new(brotli_decompressor::Decompressor::new(package, 64 * 1024));
    for entry in tar.entries()? {
        stopped(stop)?;
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let mut parts = path.components();
        if parts.next() != Some(Component::Normal("files".as_ref())) || !entry.header().entry_type().is_file() {
            continue;
        }
        let inside = parts.as_path();
        // Never outside `to`, whatever the archive says.
        if inside.as_os_str().is_empty() || !inside.components().all(|part| matches!(part, Component::Normal(_))) {
            return Err("Discord's download has a file with an unsafe path.".into());
        }
        let file = to.join(inside);
        fs::create_dir_all(file.parent().unwrap_or(to))?;
        std::io::copy(&mut entry, &mut File::create(file)?)?;
    }
    Ok(())
}

fn copy(from: &mut impl Read, to: &mut impl Write, size: Option<u64>, progress: Progress<'_>, stop: &AtomicBool) -> Result<()> {
    let mut buffer = vec![0; 128 * 1024];
    let mut done = 0_u64;
    loop {
        stopped(stop)?;
        let read = from.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        to.write_all(&buffer[..read])?;
        done += read as u64;
        if let Some(size) = size.filter(|&size| size > 0) {
            if done > size {
                return Err("The download is bigger than it should be.".into());
            }
            progress((done as f64 / size as f64) as f32);
        }
    }
    if size.is_some_and(|size| done != size) {
        return Err("The download stopped partway.".into());
    }
    Ok(to.flush()?)
}

fn stopped(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) { Err("Cancelled.".into()) } else { Ok(()) }
}

struct HashWriter<'a>(&'a mut Sha256);

impl Write for HashWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_supported_discord() {
        let package = supported(false).expect("the bundled list has a Windows build");
        assert!(package.supports(&Version::parse(&package.version).unwrap()));
        assert!(!package.supports(&Version::parse("9.9.9").unwrap()));
    }

    #[test]
    fn downloads_discord_only_from_discord() {
        assert!(from_discord("https://stable.dl2.discordapp.net/distro/phoenix/x"));
        for bad in [
            "http://stable.dl2.discordapp.net/distro/phoenix/x",
            "https://evil.example/distro/phoenix/x",
            "https://evil.example?.discordapp.net/distro/phoenix/x",
            "https://a@evil.example#.discordapp.net/distro/phoenix/x",
        ] {
            assert!(!from_discord(bad), "{bad}");
        }
    }

    /// Made by scripts/make-test-package.py: a program in `files/`, and a note
    /// outside it that must not be unpacked.
    const PACKAGE: &[u8] = include_bytes!("../assets/test-package.br");

    fn home(name: &str) -> Home {
        let local = std::env::temp_dir().join(format!("rustcordia-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&local);
        fs::create_dir_all(&local).unwrap();
        Home { dir: local.join("Rustcordia"), local }
    }

    #[test]
    fn unpacks_discord_and_replaces_the_old_one() {
        let home = home("package");
        let root = discord::standalone(&home.local);
        fs::create_dir_all(root.join("app")).unwrap();
        fs::write(root.join("app/old.txt"), b"old").unwrap();
        let new = root.join("installing/app");

        unpack(PACKAGE, &new, &AtomicBool::new(false)).unwrap();
        assert!(!new.join("note.txt").exists());
        replace_app(&root, &new).unwrap();

        let found = discord::at(&home.local, &root).expect("Discord is there");
        assert_eq!(fs::read(&found.exe).unwrap(), b"MZ new");
        assert!(root.join("app/locales/en.txt").is_file());
        assert!(!root.join("app/old.txt").exists() && !root.join("app.old").exists());

        // Something else never takes Discord's place.
        fs::create_dir_all(root.join("wrong")).unwrap();
        assert!(replace_app(&root, &root.join("wrong")).is_err());
        assert!(discord::at(&home.local, &root).is_some());
        assert!(unpack(PACKAGE, &new, &AtomicBool::new(true)).is_err(), "cancel is ignored");
        let _ = fs::remove_dir_all(&home.local);
    }

    #[test]
    fn puts_in_the_discord_the_mod_downloaded() {
        let home = home("staged");
        let root = discord::standalone(&home.local);
        unpack(PACKAGE, &root.join("app"), &AtomicBool::new(false)).unwrap();
        let mut discord = discord::at(&home.local, &root).unwrap();
        discord.version = Version::parse("2.0.101321");
        let staged = home.dir.join("discord");
        for version in ["2.0.102000", "2.0.103000.partial", "2.0.99999"] {
            unpack(PACKAGE, &staged.join(version), &AtomicBool::new(false)).unwrap();
            fs::write(staged.join(version).join("which.txt"), version).unwrap();
        }

        assert!(finish_discord_update(&home, &discord).unwrap());
        assert_eq!(fs::read_to_string(root.join("app/which.txt")).unwrap(), "2.0.102000");
        assert!(!finish_discord_update(&home, &discord).unwrap(), "it went in twice");
        let _ = fs::remove_dir_all(&home.local);
    }

    #[test]
    fn stops_on_a_short_or_long_download() {
        let run = |size| copy(&mut &b"12345"[..], &mut Vec::new(), Some(size), &|_| {}, &AtomicBool::new(false));
        assert!(run(5).is_ok());
        assert!(run(6).is_err());
        assert!(run(4).is_err());
    }
}
