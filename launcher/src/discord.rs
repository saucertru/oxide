//! Finds the copies of Discord Phoenix on this PC.

use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Discord {
    /// What to call it: "Discord PTB".
    pub name: String,
    /// The folder the installer made, which stays the same across updates.
    pub root: PathBuf,
    /// The folder holding the program.
    pub app: PathBuf,
    pub exe: PathBuf,
    pub version: Option<Version>,
    /// Where this copy keeps its data, and so where its plugins go.
    pub data: PathBuf,
}

/// A dotted version, compared number by number.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(Vec<u32>);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let parts: Option<Vec<u32>> = text.trim().split('.').map(|part| part.parse().ok()).collect();
        parts.filter(|parts| parts.len() > 1).map(Self)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<String> = self.0.iter().map(u32::to_string).collect();
        f.write_str(&parts.join("."))
    }
}

/// Every copy under `local` (`%LOCALAPPDATA%`), the standalone one first.
pub fn find(local: &Path) -> Vec<Discord> {
    let mut found: Vec<Discord> = [local.to_owned(), local.join("Programs")]
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("Discord"))
        .filter_map(|entry| at(local, &entry.path()))
        .collect();
    found.sort_by_key(|discord| (discord.root != standalone(local), discord.name.clone()));
    found
}

/// The folder our own "get the supported Discord" button installs into.
pub fn standalone(local: &Path) -> PathBuf {
    local.join("DiscordPhoenix")
}

/// The copy of Phoenix installed in `root`, when there is one.
pub fn at(local: &Path, root: &Path) -> Option<Discord> {
    let managed = root.join("Update.exe").is_file();
    let (app, named) = if managed {
        // Discord's updater adds a `phoenix-<version>` folder per build and
        // starts the newest.
        fs::read_dir(root)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let version = Version::parse(name.strip_prefix("phoenix-")?)?;
                program(&entry.path())?;
                Some((entry.path(), Some(version)))
            })
            .max_by(|a, b| a.1.cmp(&b.1))?
    } else {
        let app = [root.join("app"), root.to_owned()]
            .into_iter()
            .find(|dir| program(dir).is_some())?;
        (app, None)
    };
    let exe = program(&app)?;
    Some(Discord {
        name: title(root),
        version: named.or_else(|| crate::win::file_version(&exe).and_then(|v| Version::parse(&v))),
        data: if managed { managed_data(root) } else { standalone(local) },
        root: root.to_owned(),
        app,
        exe,
    })
}

/// The program in `app` when it is Phoenix. The older Electron Discord shares
/// its file name but ships neither of these two files.
fn program(app: &Path) -> Option<PathBuf> {
    let phoenix = ["discord_media.exe", "discord-packaging.json"]
        .iter()
        .any(|file| app.join(file).is_file());
    if !phoenix {
        return None;
    }
    let stem = ["Discord", "DiscordPTB", "DiscordCanary", "DiscordDevelopment"];
    let mut programs: Vec<PathBuf> = stem
        .iter()
        .map(|name| app.join(format!("{name}.exe")))
        .filter(|exe| exe.is_file())
        .collect();
    // An update can leave the old name behind, so the last one written wins.
    programs.sort_by_key(|exe| fs::metadata(exe).and_then(|meta| meta.modified()).ok());
    programs.pop()
}

/// Builds from December 2026 on keep their data beside the install folder,
/// earlier ones inside it.
fn managed_data(root: &Path) -> PathBuf {
    let mut beside = root.as_os_str().to_owned();
    beside.push("-PhoenixData");
    let beside = PathBuf::from(beside);
    if beside.is_dir() { beside } else { root.join("phoenix") }
}

fn title(root: &Path) -> String {
    let folder = root.file_name().unwrap_or_default().to_string_lossy();
    match folder.as_ref() {
        "Discord" => "Discord".into(),
        "DiscordPTB" => "Discord PTB".into(),
        "DiscordCanary" => "Discord Canary".into(),
        "DiscordDevelopment" => "Discord Development".into(),
        "DiscordPhoenix" => "Discord Phoenix".into(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }

    #[test]
    fn orders_versions_by_number() {
        let version = |text| Version::parse(text).unwrap();
        assert!(version("2.0.101321") > version("2.0.99999"));
        assert_eq!(version("2.0.101321").to_string(), "2.0.101321");
        assert_eq!(Version::parse("app"), None);
    }

    #[test]
    fn finds_each_kind_of_install() {
        let local = std::env::temp_dir().join(format!("rustcordia-find-{}", std::process::id()));
        let _ = fs::remove_dir_all(&local);
        touch(local.join("DiscordPhoenix/app/Discord.exe"));
        touch(local.join("DiscordPhoenix/app/discord_media.exe"));
        for build in ["2.0.101321", "2.0.99999"] {
            touch(local.join(format!("DiscordPTB/phoenix-{build}/DiscordPTB.exe")));
            touch(local.join(format!("DiscordPTB/phoenix-{build}/discord-packaging.json")));
        }
        touch(local.join("DiscordPTB/Update.exe"));
        fs::create_dir_all(local.join("DiscordPTB-PhoenixData")).unwrap();
        // The Electron app is not ours to start.
        touch(local.join("Discord/Update.exe"));
        touch(local.join("Discord/app-1.0.9200/Discord.exe"));

        let found = find(&local);

        let names: Vec<_> = found.iter().map(|discord| discord.name.as_str()).collect();
        assert_eq!(names, ["Discord Phoenix", "Discord PTB"]);
        assert_eq!(found[0].data, local.join("DiscordPhoenix"));
        assert_eq!(found[1].version, Version::parse("2.0.101321"));
        assert_eq!(found[1].data, local.join("DiscordPTB-PhoenixData"));
        let _ = fs::remove_dir_all(&local);
    }
}
