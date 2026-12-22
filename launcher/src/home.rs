//! Oxide's own folder, `%LOCALAPPDATA%\Oxide`, and what it remembers.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Result, discord::Discord};

pub const EXE: &str = "oxide.exe";
pub const DLL: &str = "phoenix.dll";
/// Oxide's own loader, which Discord runs first and which loads [`DLL`].
pub const CORE: &str = "oxide.dll";
/// What Oxide's folder was called before, and in lower case its folder in Discord's data.
pub const FORMER: &str = "Rustcordia";
const CORE_BYTES: &[u8] = include_bytes!("../assets/oxide.dll");

#[derive(Clone)]
pub struct Home {
    pub local: PathBuf,
    pub dir: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The install folder of the Discord to start.
    pub discord: Option<PathBuf>,
    /// Start Discord straight away instead of showing the window.
    pub skip_window: bool,
}

impl Home {
    pub fn locate() -> Result<Self> {
        let local = std::env::var_os("LOCALAPPDATA")
            .filter(|dir| !dir.is_empty())
            .ok_or("Windows didn't say where your AppData folder is.")?;
        let local = PathBuf::from(local);
        Ok(Self { dir: local.join("Oxide"), local })
    }

    /// Takes over the folder of an install from when Oxide was called Rustcordia. True when there
    /// was one.
    pub fn adopt(&self) -> bool {
        let old = self.local.join(FORMER);
        if !old.is_dir() {
            return false;
        }
        if self.dir.exists() {
            // Settled in already; what's left there is only the old program.
            let _ = fs::remove_dir_all(&old);
        } else if fs::rename(&old, &self.dir).is_ok() {
            for name in ["rustcordia.exe", "rustcordia.exe.old", "rustcordia.dll"] {
                let _ = fs::remove_file(self.dir.join(name));
            }
        } else if fs::create_dir_all(&self.dir).is_ok() {
            // A Discord still open with the old mod holds the folder. A later start clears it.
            let _ = fs::copy(old.join("settings.json"), self.dir.join("settings.json"));
        }
        true
    }

    pub fn exe(&self) -> PathBuf {
        self.dir.join(EXE)
    }

    pub fn dll(&self) -> PathBuf {
        self.dir.join(DLL)
    }

    /// The installed mod's version. The mod itself also reads this file.
    pub fn mod_version(&self) -> Option<String> {
        let version = fs::read_to_string(self.dir.join("version.txt")).ok()?;
        let version = version.trim();
        (self.dll().is_file() && !version.is_empty()).then(|| version.to_owned())
    }

    pub fn settings(&self) -> Settings {
        fs::read(self.dir.join("settings.json"))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        let text = serde_json::to_vec_pretty(settings)?;
        Ok(put(&self.dir.join("settings.json"), &text)?)
    }

    /// Installs what lies beside a launcher that was started from its download
    /// folder. True when this was such a start.
    pub fn install_from(&self, me: &Path) -> Result<bool> {
        self.adopt();
        if same(me, &self.exe()) {
            let _ = fs::remove_file(self.dir.join("oxide.exe.old"));
            return Ok(false);
        }
        fs::create_dir_all(&self.dir)?;
        put(&self.exe(), &fs::read(me)?)?;
        let from = me.parent().unwrap_or(me);
        if let Ok(dll) = fs::read(from.join(DLL)) {
            let version = version_in(&dll).ok_or("The phoenix.dll beside this app isn't Oxide's.")?;
            self.put_mod(&dll, &version)?;
            self.entry();
        }
        if let Ok(entries) = fs::read_dir(from.join("plugins")) {
            let seeds = self.dir.join("starter-plugins");
            fs::create_dir_all(&seeds)?;
            for entry in entries.flatten().filter(|entry| is_plugin(&entry.path())) {
                fs::copy(entry.path(), seeds.join(entry.file_name()))?;
            }
        }
        // Not installed, only kept at hand for installing from a file.
        if let Ok(entries) = fs::read_dir(from.join("more-plugins")) {
            fs::create_dir_all(self.more_plugins())?;
            for entry in entries.flatten().filter(|entry| is_plugin(&entry.path())) {
                fs::copy(entry.path(), self.more_plugins().join(entry.file_name()))?;
            }
        }
        for text in ["README.txt", "LICENSE.txt"] {
            let _ = fs::copy(from.join(text), self.dir.join(text));
        }
        Ok(true)
    }

    pub fn more_plugins(&self) -> PathBuf {
        self.dir.join("more-plugins")
    }

    /// The DLL Discord loads first: our loader, brought up to date beside the mod.
    /// Should it be missing and can't be written, the mod's DLL on its own.
    pub fn entry(&self) -> PathBuf {
        let core = self.dir.join(CORE);
        if fs::read(&core).ok().as_deref() != Some(CORE_BYTES) {
            // A Discord still running holds the old one; it is fine for now.
            let _ = put(&core, CORE_BYTES);
        }
        if core.is_file() { core } else { self.dll() }
    }

    /// Whether an open Discord with the mod in it has the files that are here now. `loaded` says
    /// whether it has a DLL of that name.
    pub fn is_current(&self, loaded: impl Fn(&Path) -> bool) -> bool {
        let core = self.dir.join(CORE);
        // A replaced DLL steps aside as `.old`, and stays for as long as a Discord uses it.
        let replaced = [DLL, CORE].iter().any(|name| {
            let old = self.dir.join(format!("{name}.old"));
            old.exists() && fs::remove_file(old).is_err()
        });
        !replaced && (!core.is_file() || loaded(&core))
    }

    pub fn put_mod(&self, dll: &[u8], version: &str) -> Result<()> {
        // Without a version the next start reinstalls, so a crash between
        // these steps never leaves a version naming the wrong file.
        let stamp = self.dir.join("version.txt");
        let _ = fs::remove_file(&stamp);
        put(&self.dll(), dll)?;
        Ok(put(&stamp, version.as_bytes())?)
    }

    /// Gives `discord` each starter plugin once. One the user removes stays
    /// removed, and one they already have is left alone.
    pub fn seed_plugins(&self, discord: &Discord) -> Result<()> {
        let data = plugin_home(discord);
        let given_path = data.join("starter-plugins.txt");
        let mut given = fs::read_to_string(&given_path).unwrap_or_default();
        let Ok(entries) = fs::read_dir(self.dir.join("starter-plugins")) else {
            return Ok(());
        };
        for entry in entries.flatten().filter(|entry| is_plugin(&entry.path())) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if given.lines().any(|line| line == name) {
                continue;
            }
            let to = data.join("plugins").join(&name);
            fs::create_dir_all(data.join("plugins"))?;
            if !to.exists() {
                fs::copy(entry.path(), to)?;
            }
            given.push_str(&name);
            given.push('\n');
            put(&given_path, given.as_bytes())?;
        }
        Ok(())
    }
}

/// Where the mod keeps its files for `discord`.
pub fn plugin_home(discord: &Discord) -> PathBuf {
    discord.data.join("oxide")
}

/// Moves `discord`'s plugins and their settings over from when Oxide was called Rustcordia. Fails
/// while a Discord with the old mod is still open and holds them.
pub fn adopt_plugins(discord: &Discord) -> io::Result<()> {
    let (old, new) = (discord.data.join(FORMER.to_lowercase()), plugin_home(discord));
    if old.is_dir() && !new.exists() { fs::rename(old, new) } else { Ok(()) }
}

/// A line of `launcher.conf`, which the mod's settings inside Discord write.
pub fn conf(discord: &Discord, key: &str) -> Option<String> {
    let text = fs::read_to_string(plugin_home(discord).join("launcher.conf")).ok()?;
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(name, _)| name.trim() == key)
        .last()
        .map(|(_, value)| value.trim().to_owned())
}

fn is_plugin(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "wasm" || ext == "js")
}

/// The version built into the mod's DLL as `phoenix-version:<version>;`.
pub fn version_in(dll: &[u8]) -> Option<String> {
    const TAG: &[u8] = b"phoenix-version:";
    if !dll.starts_with(b"MZ") {
        return None;
    }
    let mut rest = dll;
    while let Some(at) = rest.windows(TAG.len()).position(|bytes| bytes == TAG) {
        rest = &rest[at + TAG.len()..];
        let text: Vec<u8> = rest.iter().copied().take(80).take_while(|&byte| byte != b';').collect();
        let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b".-_".contains(byte);
        if (2..80).contains(&text.len()) && text.iter().all(plain) {
            return String::from_utf8(text).ok();
        }
    }
    None
}

pub fn same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Writes `path` whole or not at all. Windows won't overwrite a program that is
/// running but lets it be renamed, so the old one steps aside first.
pub fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let named = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    let (new, old) = (named(".new"), named(".old"));
    fs::write(&new, bytes)?;
    let _ = fs::remove_file(&old);
    let had = fs::rename(path, &old).is_ok();
    if let Err(err) = fs::rename(&new, path) {
        if had {
            let _ = fs::rename(&old, path);
        }
        let _ = fs::remove_file(&new);
        return Err(err);
    }
    let _ = fs::remove_file(&old);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOD: &[u8] = b"MZ..phoenix-version:\0..phoenix-version:2026.12.21.0100-abc1234;..";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_the_mods_version() {
        assert_eq!(version_in(MOD).as_deref(), Some("2026.12.21.0100-abc1234"));
        assert_eq!(version_in(b"<html>phoenix-version:1.2;"), None);
        assert_eq!(version_in(b"MZ phoenix-version:"), None);
    }

    #[test]
    fn installs_a_download_and_gives_plugins_once() {
        let dir = scratch("install");
        let home = Home { local: dir.clone(), dir: dir.join("Oxide") };
        let zip = dir.join("zip");
        fs::create_dir_all(zip.join("plugins")).unwrap();
        fs::write(zip.join(EXE), b"MZ launcher").unwrap();
        fs::write(zip.join(DLL), MOD).unwrap();
        fs::write(zip.join("plugins/mock-text.wasm"), b"plugin").unwrap();

        assert!(home.install_from(&zip.join(EXE)).unwrap());
        assert_eq!(home.mod_version().as_deref(), Some("2026.12.21.0100-abc1234"));
        assert!(!home.install_from(&home.exe()).unwrap());

        let discord = Discord {
            name: String::new(),
            root: dir.clone(),
            app: dir.clone(),
            exe: dir.clone(),
            version: None,
            data: dir.join("data"),
        };
        let plugin = dir.join("data/oxide/plugins/mock-text.wasm");
        home.seed_plugins(&discord).unwrap();
        assert_eq!(fs::read(&plugin).unwrap(), b"plugin");
        fs::remove_file(&plugin).unwrap();
        home.seed_plugins(&discord).unwrap();
        assert!(!plugin.exists(), "a removed plugin came back");

        fs::write(plugin_home(&discord).join("launcher.conf"), "auto_update=false\nchannel=stable\n").unwrap();
        assert_eq!(conf(&discord, "auto_update").as_deref(), Some("false"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn carries_over_a_rustcordia_install() {
        let dir = scratch("adopt");
        let home = Home { local: dir.clone(), dir: dir.join("Oxide") };
        let old = dir.join(FORMER);
        fs::create_dir_all(old.join("more-plugins")).unwrap();
        for (file, text) in [("settings.json", "{\"skip_window\":true}"), ("rustcordia.exe", "MZ"), ("more-plugins/a.wasm", "a")] {
            fs::write(old.join(file), text).unwrap();
        }
        assert!(home.adopt());
        assert!(home.settings().skip_window);
        assert!(home.more_plugins().join("a.wasm").is_file());
        assert!(!old.exists() && !home.dir.join("rustcordia.exe").exists());
        assert!(!home.adopt());

        let discord = Discord { name: String::new(), root: dir.clone(), app: dir.clone(), exe: dir.clone(), version: None, data: dir.join("data") };
        fs::create_dir_all(dir.join("data/rustcordia/plugins")).unwrap();
        fs::write(dir.join("data/rustcordia/plugins/mine.wasm"), "mine").unwrap();
        adopt_plugins(&discord).unwrap();
        assert_eq!(fs::read(plugin_home(&discord).join("plugins/mine.wasm")).unwrap(), b"mine");
        // Never over what is already there.
        fs::create_dir_all(dir.join("data/rustcordia")).unwrap();
        adopt_plugins(&discord).unwrap();
        assert!(plugin_home(&discord).join("plugins/mine.wasm").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remembers_settings_and_survives_broken_ones() {
        let dir = scratch("settings");
        let home = Home { local: dir.clone(), dir: dir.clone() };
        let settings = Settings { discord: Some("x".into()), skip_window: true };
        home.save(&settings).unwrap();
        assert_eq!(home.settings(), settings);
        fs::write(dir.join("settings.json"), b"{oops").unwrap();
        assert_eq!(home.settings(), Settings::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn notices_a_discord_left_open_with_an_older_mod() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = scratch("current");
        let home = Home { dir: dir.clone(), local: dir.clone() };
        fs::create_dir_all(&dir).unwrap();
        fs::write(home.dll(), MOD).unwrap();
        // From before there was an oxide.dll, as long as none is here.
        assert!(home.is_current(|_| false));
        home.entry();
        assert!(!home.is_current(|_| false));
        assert!(home.is_current(|_| true));
        // Held open the way Windows holds a loaded DLL: it may be renamed, not deleted.
        let old = dir.join("phoenix.dll.old");
        fs::write(&old, b"old").unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(&old).unwrap();
        assert!(!home.is_current(|_| true));
        drop(held);
        assert!(home.is_current(|_| true));
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
