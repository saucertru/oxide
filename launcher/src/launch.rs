//! Starting Discord, from the window or without it.

use std::{ffi::OsString, path::PathBuf, sync::atomic::AtomicBool};

use crate::{
    Result,
    discord::{self, Discord},
    home::{self, Home, Settings},
    net::{self, Update},
    win,
};

pub struct Start {
    pub args: Vec<OsString>,
    pub plugins: bool,
}

/// What is already open, and so what starting would mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Open {
    No,
    /// With the mod, as asked.
    Ready,
    /// Open the other way round, or with an older Oxide, so it has to restart.
    Restart,
}

pub fn open_state(home: &Home, discord: &Discord, plugins: bool) -> Open {
    let pids = win::running(&discord.app);
    if pids.is_empty() {
        return Open::No;
    }
    let modded = pids.iter().any(|&pid| win::has_module(pid, &home.dll()));
    let current = !modded || home.is_current(|dll| pids.iter().any(|&pid| win::has_module(pid, dll)));
    if modded == plugins && current { Open::Ready } else { Open::Restart }
}

/// Starts `discord`, closing one that is open the wrong way first. The caller
/// has asked about that.
pub fn go(home: &Home, discord: &Discord, start: &Start) -> Result<()> {
    if open_state(home, discord, start.plugins) == Open::Ready {
        // A second start hands its arguments to the open one and shows it.
        win::start(&discord.exe, None, &start.args, &home.exe())?;
        return Ok(());
    }
    win::stop(&win::running(&discord.app));
    let updated = net::finish_discord_update(home, discord)?;
    let discord = if updated {
        discord::at(&home.local, &discord.root).ok_or("Discord went missing while updating.")?
    } else {
        discord.clone()
    };
    if !start.plugins {
        win::start(&discord.exe, None, &start.args, &home.exe())?;
        return Ok(());
    }
    if home.mod_version().is_none() {
        return Err("The mod isn't installed. Download Oxide again and run it from its folder.".into());
    }
    // Closing Discord can let go of its files a moment late.
    let mut moved = home::adopt_plugins(&discord);
    for _ in 0..15 {
        if moved.is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_millis(200));
        moved = home::adopt_plugins(&discord);
    }
    moved.map_err(|err| format!("Couldn't bring over your plugins from Rustcordia: {err}\n\nQuit Discord fully, then try again."))?;
    home.seed_plugins(&discord)?;
    win::start(&discord.exe, Some(&home.entry()), &start.args, &home.exe())?;
    Ok(())
}

/// The Discord to start: the one picked before, else the best one here.
pub fn choose(home: &Home, settings: &Settings, asked: Option<&PathBuf>) -> Option<Discord> {
    if let Some(asked) = asked {
        return discord::at(&home.local, asked);
    }
    if let Some(saved) = settings.discord.as_ref().and_then(|root| discord::at(&home.local, root)) {
        return Some(saved);
    }
    let supported = net::supported(false);
    let found = discord::find(&home.local);
    let works = |discord: &&Discord| {
        supported.as_ref().zip(discord.version.as_ref()).is_some_and(|(package, version)| package.supports(version))
    };
    found.iter().find(works).or_else(|| found.first()).cloned()
}

/// Without the window, for links, sign-in and restarts from inside Discord.
pub fn quietly(home: &Home, discord: &Discord, start: &Start) -> Result<()> {
    let _ = home::adopt_plugins(discord);
    let state = open_state(home, discord, start.plugins);
    if state == Open::Restart && !win::ask("Discord is already open, without Oxide or with an older version of it.\n\nRestart it with Oxide? This ends any call you're in.") {
        win::start(&discord.exe, None, &start.args, &home.exe())?;
        return Ok(());
    }
    if state != Open::Ready && start.plugins && home::conf(discord, "auto_update").as_deref() != Some("false") {
        // Never in the way of opening Discord.
        let prerelease = home::conf(discord, "channel").as_deref() == Some("prerelease");
        if matches!(net::update(home, prerelease, &|_| {}), Ok(Update::Launcher)) && std::env::var_os("OXIDE_UPDATED").is_none() {
            let args = std::env::args_os().skip(1);
            std::process::Command::new(home.exe()).args(args).env("OXIDE_UPDATED", "1").spawn()?;
            return Ok(());
        }
    }
    go(home, discord, start)
}

/// Removes everything of ours. Discord and its data stay.
pub fn uninstall(home: &Home, discord: Option<&Discord>) -> Result<()> {
    let exe = discord.map(|discord| discord.exe.as_path());
    if discord.is_some_and(|discord| win::running(&discord.app).iter().any(|&pid| win::has_module(pid, &home.dll()))) {
        return Err("Quit Discord first, then uninstall.".into());
    }
    win::release_discord(&home.exe(), exe);
    win::release_registry(&home.exe(), exe);
    win::remove_shortcuts();
    // A running program can't be deleted but can be moved, so it waits for
    // Windows to clear the temporary folder instead of holding ours open.
    let aside = std::env::temp_dir().join(format!("oxide-removed-{}.exe", std::process::id()));
    let _ = std::fs::rename(home.exe(), aside);
    for entry in std::fs::read_dir(&home.dir)?.flatten() {
        let path = entry.path();
        let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    }
    let _ = std::fs::remove_dir(&home.dir);
    Ok(())
}

pub static STOP: AtomicBool = AtomicBool::new(false);
