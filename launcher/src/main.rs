#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Rustcordia's launcher.
//!
//! `rustcordia.exe` shows the window, unless it is told to skip it.
//!
//! - `--window` always shows it.
//! - `--no-runtime` starts Discord without the mod.
//! - `--discord <folder>` picks the Discord to start.
//! - `--wait-pid <id>` waits for that process to close first.
//! - `--install` installs from the folder it is in, for the setup program.
//! - `--uninstall` removes Rustcordia.
//! - Everything else, or everything after `--`, goes to Discord, and starts it
//!   without the window.

mod discord;
mod home;
mod launch;
mod net;
mod setup;
mod ui;
mod win;

use std::{ffi::OsString, path::PathBuf, time::Duration};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Default, PartialEq)]
struct Args {
    window: bool,
    no_mod: bool,
    install: bool,
    uninstall: bool,
    discord: Option<PathBuf>,
    wait: Option<u32>,
    /// For Discord. `None` when nothing asked for a start without the window.
    pass: Option<Vec<OsString>>,
}

impl Args {
    fn parse(args: impl IntoIterator<Item = OsString>) -> Self {
        let mut parsed = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--window") => parsed.window = true,
                Some("--no-runtime") => parsed.no_mod = true,
                Some("--install") => parsed.install = true,
                Some("--uninstall") => parsed.uninstall = true,
                Some("--discord") => parsed.discord = args.next().map(PathBuf::from),
                Some("--wait-pid") => {
                    parsed.wait = args.next().and_then(|pid| pid.to_str()?.parse().ok());
                }
                Some("--") => {
                    parsed.pass = Some(args.collect());
                    break;
                }
                _ => {
                    parsed.pass = Some(std::iter::once(arg).chain(args).collect());
                    break;
                }
            }
        }
        parsed
    }
}

fn main() {
    if let Err(err) = run() {
        win::alert(&err.to_string());
        // The setup program looks at this.
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args = Args::parse(std::env::args_os().skip(1));
    if let Some(pid) = args.wait {
        win::wait_for(pid, Duration::from_secs(20));
    }
    let home = home::Home::locate()?;
    let me = std::env::current_exe()?;
    if setup::packed(&me).is_some() {
        // RustcordiaSetup.exe. `--install` or `/S` installs without the window.
        if args.install || std::env::args_os().any(|arg| arg == "/S") {
            return setup::install(&home, &me, &|_| {});
        }
        return ui::setup::show(home, me);
    }
    let mut settings = home.settings();
    if args.uninstall {
        if win::ask("Uninstall Rustcordia? Discord itself stays, and so do your plugin settings.") {
            launch::uninstall(&home, launch::choose(&home, &settings, args.discord.as_ref()).as_ref())?;
            win::inform("Rustcordia is uninstalled. Discord itself wasn't changed.");
        }
        return Ok(());
    }
    let fresh = home.install_from(&me)?;
    if fresh {
        win::add_shortcuts(&home.exe())?;
        win::register(&home.exe())?;
        // Earlier versions took over Discord's own shortcuts. This one doesn't.
        win::release_discord(&home.exe(), launch::choose(&home, &settings, None).map(|discord| discord.exe).as_deref());
    }
    if args.install {
        return Ok(());
    }
    let discord = launch::choose(&home, &settings, args.discord.as_ref());
    if let (Some(_), Some(discord)) = (&args.discord, &discord) {
        settings.discord = Some(discord.root.clone());
        home.save(&settings)?;
    }
    let quiet = !args.window && (args.pass.is_some() || args.no_mod || args.wait.is_some() || (settings.skip_window && !fresh));
    if quiet && let Some(discord) = &discord {
        let start = launch::Start { args: args.pass.unwrap_or_default(), plugins: !args.no_mod };
        return launch::quietly(&home, discord, &start);
    }
    ui::show(home, settings, discord, fresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Args {
        Args::parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn reads_what_the_mod_and_windows_pass() {
        assert_eq!(parse(""), Args::default());
        let restart = parse("--wait-pid 42 -- --relaunched");
        assert_eq!(restart.wait, Some(42));
        assert_eq!(restart.pass, Some(vec!["--relaunched".into()]));
        assert_eq!(parse("--").pass, Some(vec![]));
        let link = parse("-- --url -- discord://x");
        assert_eq!(link.pass.unwrap().len(), 3);
        assert_eq!(parse("--start-minimized").pass, Some(vec!["--start-minimized".into()]));
        // Nothing meant for Discord can reach our own options.
        assert!(!parse("-- --uninstall").uninstall);
    }
}
