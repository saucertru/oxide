//! Everything that talks to Windows.

#[cfg(windows)]
pub use real::*;
#[cfg(not(windows))]
pub use stub::*;

/// Enough to build and test the rest of the launcher on other systems.
#[cfg(not(windows))]
mod stub {
    use crate::Result;
    use std::path::Path;

    pub fn file_version(_: &Path) -> Option<String> { None }
    pub fn alert(text: &str) { eprintln!("{text}"); }
    pub fn inform(text: &str) { println!("{text}"); }
    pub fn register(_: &Path) -> Result<()> { Ok(()) }
    pub fn ask(_: &str) -> bool { false }
    pub fn running(_: &Path) -> Vec<u32> { Vec::new() }
    pub fn has_module(_: u32, _: &Path) -> bool { false }
    pub fn stop(_: &[u32]) {}
    pub fn wait_for(_: u32, _: std::time::Duration) {}
    pub fn start(_: &Path, _: Option<&Path>, _: &[std::ffi::OsString], _: &Path) -> Result<u32> { Err("Windows only".into()) }
    pub fn open(_: &Path) {}
    pub fn add_shortcuts(_: &Path) -> Result<()> { Ok(()) }
    pub fn release_discord(_: &Path, _: Option<&Path>) {}
    pub fn remove_shortcuts() {}
}

#[cfg(windows)]
mod real {
    use std::{
        ffi::{OsStr, OsString, c_void},
        fs,
        os::windows::{ffi::{OsStrExt, OsStringExt}, process::CommandExt},
        path::{Path, PathBuf},
        process::Command,
        time::{Duration, Instant},
    };

    use windows::{
        Win32::{
            Foundation::{CloseHandle, HANDLE, HWND, PAPCFUNC},
            Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
            System::{
                Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, STGM_READ},
                Diagnostics::{Debug::WriteProcessMemory, ToolHelp::*},
                LibraryLoader::{GetModuleHandleW, GetProcAddress},
                Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx},
                Threading::*,
            },
            UI::{
                Shell::{FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserPinned, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW, ShellLink},
                WindowsAndMessaging::*,
            },
        },
        core::{GUID, HSTRING, Interface, PCWSTR, s, w},
    };
    use winreg::{RegKey, enums::*};

    use crate::Result;

    /// Closes a handle when it goes out of scope.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: made from a handle this module opened, closed only here.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    fn until_nul(units: &[u16]) -> OsString {
        OsString::from_wide(units.split(|&unit| unit == 0).next().unwrap_or_default())
    }

    /// The `FileVersion` text in a program's details.
    pub fn file_version(exe: &Path) -> Option<String> {
        let name = wide(exe.as_os_str());
        // SAFETY: `name` ends in NUL, `data` is as big as Windows asked for, and
        // every value read points inside `data`, with its length from Windows.
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(name.as_ptr()), None);
            if size == 0 {
                return None;
            }
            let mut data = vec![0_u8; size as usize];
            GetFileVersionInfoW(PCWSTR(name.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;
            let query = |path: &str| -> Option<&[u16]> {
                let (mut at, mut len) = (std::ptr::null_mut::<c_void>(), 0);
                let found = VerQueryValueW(data.as_ptr().cast(), &HSTRING::from(path), &mut at, &mut len);
                (found.as_bool() && !at.is_null() && len > 0)
                    .then(|| std::slice::from_raw_parts(at.cast::<u16>(), len as usize))
            };
            let language = query(r"\VarFileInfo\Translation")
                .map_or((0x0409, 0x04B0), |pair| (pair[0], pair[1]));
            let text = query(&format!(r"\StringFileInfo\{:04x}{:04x}\FileVersion", language.0, language.1))?;
            until_nul(text).into_string().ok()
        }
    }

    fn message(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
        // SAFETY: plain strings, and no owner window.
        unsafe { MessageBoxW(None::<HWND>, &HSTRING::from(text), w!("Oxide"), style) }
    }

    pub fn alert(text: &str) {
        message(text, MB_OK | MB_ICONWARNING);
    }

    pub fn inform(text: &str) {
        message(text, MB_OK | MB_ICONINFORMATION);
    }

    pub fn ask(text: &str) -> bool {
        message(text, MB_YESNO | MB_ICONQUESTION) == IDYES
    }

    /// Every process running a program from the folder `app`.
    pub fn running(app: &Path) -> Vec<u32> {
        let want = app.to_string_lossy().to_lowercase();
        // SAFETY: the entry's size is set as Windows requires, and each handle
        // is closed by `Owned`.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Owned) else {
                return Vec::new();
            };
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut found = Vec::new();
            let mut more = Process32FirstW(snapshot.0, &mut entry);
            while more.is_ok() {
                let name = until_nul(&entry.szExeFile).to_string_lossy().to_lowercase();
                if name.starts_with("discord")
                    && program_of(entry.th32ProcessID)
                        .and_then(|exe| exe.parent().map(|dir| dir.to_string_lossy().to_lowercase()))
                        .is_some_and(|dir| dir == want)
                {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot.0, &mut entry);
            }
            found
        }
    }

    fn program_of(pid: u32) -> Option<PathBuf> {
        let mut path = [0_u16; 2048];
        let mut len = path.len() as u32;
        // SAFETY: `len` is the buffer's length, updated to what was written.
        unsafe {
            let process = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
            QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, windows::core::PWSTR(path.as_mut_ptr()), &mut len).ok()?;
        }
        Some(OsString::from_wide(&path[..len as usize]).into())
    }

    /// Whether process `pid` has loaded a DLL with the name of `dll`.
    pub fn has_module(pid: u32, dll: &Path) -> bool {
        let want = dll.file_name().unwrap_or_default();
        // SAFETY: as in `running`.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid).map(Owned) else {
                return false;
            };
            let mut entry = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
            let mut more = Module32FirstW(snapshot.0, &mut entry);
            while more.is_ok() {
                if until_nul(&entry.szModule).eq_ignore_ascii_case(want) {
                    return true;
                }
                more = Module32NextW(snapshot.0, &mut entry);
            }
        }
        false
    }

    pub fn stop(pids: &[u32]) {
        for &pid in pids {
            // SAFETY: the handle is checked and closed by `Owned`.
            unsafe {
                if let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid).map(Owned) {
                    let _ = TerminateProcess(process.0, 0);
                    WaitForSingleObject(process.0, 5000);
                }
            }
        }
    }

    pub fn wait_for(pid: u32, limit: Duration) {
        // SAFETY: as in `stop`. One already gone can't be opened.
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).map(Owned) {
                WaitForSingleObject(process.0, limit.as_millis() as u32);
            }
        }
    }

    /// Starts `exe`, with `dll` loaded before any of its own code runs. `launcher`
    /// is what the mod restarts Discord through.
    pub fn start(exe: &Path, dll: Option<&Path>, args: &[OsString], launcher: &Path) -> Result<u32> {
        let mut command = Command::new(exe);
        command.args(args).current_dir(exe.parent().unwrap_or(exe));
        // What a Discord that started us may have handed down.
        command.env_remove("OXIDE_RESTART_EXE").env_remove("OXIDE_RESTART_ARGS");
        let Some(dll) = dll else {
            return Ok(command.spawn()?.id());
        };
        command
            .env("OXIDE_RESTART_EXE", launcher)
            .env("OXIDE_RESTART_ARGS", "--")
            .creation_flags(CREATE_SUSPENDED.0);
        let mut child = command.spawn()?;
        let pid = child.id();
        if let Err(err) = load_first(pid, dll) {
            let _ = child.kill();
            return Err(format!("Couldn't load the mod into Discord: {err}").into());
        }
        // The mod stays on the list of loaded files once it is in.
        let limit = Instant::now() + Duration::from_secs(10);
        while Instant::now() < limit {
            if has_module(pid, dll) {
                return Ok(pid);
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("Discord closed as soon as it started ({status}).").into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("Discord started, but the mod didn't load. An antivirus may have blocked it.".into())
    }

    /// Has the paused process `pid` load `dll` first thing, then lets it run.
    fn load_first(pid: u32, dll: &Path) -> Result<()> {
        let path = wide(dll.as_os_str());
        let size = size_of_val(path.as_slice());
        // SAFETY: the process was just made by us and is paused. The path is
        // written into memory made for it there, and kernel32 has one address
        // in every process, so `LoadLibraryW` is the same function there.
        unsafe {
            let process = Owned(OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_WRITE, false, pid)?);
            let there = VirtualAllocEx(process.0, None, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            if there.is_null() {
                return Err(windows::core::Error::from_thread().into());
            }
            WriteProcessMemory(process.0, there, path.as_ptr().cast(), size, None)?;
            let load = GetProcAddress(GetModuleHandleW(w!("kernel32.dll"))?, s!("LoadLibraryW"));
            let load: PAPCFUNC = std::mem::transmute(load.ok_or("kernel32 has no LoadLibraryW")?);
            let thread = Owned(main_thread(pid)?);
            if QueueUserAPC(load, thread.0, there as usize) == 0 || ResumeThread(thread.0) == u32::MAX {
                return Err(windows::core::Error::from_thread().into());
            }
        }
        Ok(())
    }

    /// The only thread of a process that hasn't run yet.
    fn main_thread(pid: u32) -> Result<HANDLE> {
        // SAFETY: as in `running`.
        unsafe {
            let snapshot = Owned(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?);
            let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
            let mut more = Thread32First(snapshot.0, &mut entry);
            while more.is_ok() {
                if entry.th32OwnerProcessID == pid {
                    return Ok(OpenThread(THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, false, entry.th32ThreadID)?);
                }
                more = Thread32Next(snapshot.0, &mut entry);
            }
        }
        Err("the new process has no thread".into())
    }

    /// Opens a folder in Explorer.
    pub fn open(path: &Path) {
        // SAFETY: plain strings.
        unsafe {
            ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), None, None, SW_SHOWNORMAL);
        }
    }

    fn known(id: &GUID) -> Result<PathBuf> {
        // SAFETY: Windows allocates the path, freed once it is copied.
        unsafe {
            let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
            let copied = OsString::from_wide(path.as_wide());
            CoTaskMemFree(Some(path.as_ptr().cast()));
            Ok(copied.into())
        }
    }

    fn link() -> Result<IShellLinkW> {
        // SAFETY: starting COM again on a thread that has it is harmless.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            Ok(CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?)
        }
    }

    const MAIN: &str = "Oxide.lnk";
    const WINDOW: &str = "Oxide Launcher.lnk";
    /// What earlier versions made.
    const OLD: [&str; 3] = ["Rustcordia.lnk", "Rustcordia Launcher.lnk", "Rustcordia (no plugins).lnk"];

    pub fn add_shortcuts(launcher: &Path) -> Result<()> {
        let programs = known(&FOLDERID_Programs)?;
        let desktop = known(&FOLDERID_Desktop)?;
        for name in OLD {
            let _ = fs::remove_file(programs.join(name));
            let _ = fs::remove_file(desktop.join(name));
        }
        for (path, args, about) in [
            (desktop.join(MAIN), w!(""), w!("Discord with Oxide")),
            (programs.join(MAIN), w!(""), w!("Discord with Oxide")),
            (programs.join(WINDOW), w!("--window"), w!("Oxide's options")),
        ] {
            let link = link()?;
            // SAFETY: plain strings on a live COM object.
            unsafe {
                link.SetPath(&HSTRING::from(launcher.as_os_str()))?;
                link.SetArguments(args)?;
                link.SetDescription(about)?;
                link.SetIconLocation(&HSTRING::from(launcher.as_os_str()), 0)?;
                link.cast::<IPersistFile>()?.Save(&HSTRING::from(path.as_os_str()), true)?;
            }
        }
        Ok(())
    }

    pub fn remove_shortcuts() {
        for folder in [&FOLDERID_Programs, &FOLDERID_Desktop] {
            if let Ok(folder) = known(folder) {
                for name in [MAIN, WINDOW].into_iter().chain(OLD) {
                    let _ = fs::remove_file(folder.join(name));
                }
            }
        }
    }

    /// Gives back what opened Discord before and opens `launcher` now: Discord's
    /// own shortcuts and, with `discord`, its links and start at sign-in too.
    pub fn release_discord(launcher: &Path, discord: Option<&Path>) {
        if let Some(discord) = discord {
            point_shortcuts(launcher, discord);
        }
    }

    /// Has every shortcut to `from`, except our own to Oxide, open `to`.
    fn point_shortcuts(from: &Path, to: &Path) {
        let folders = [
            known(&FOLDERID_Programs),
            known(&FOLDERID_Desktop),
            known(&FOLDERID_UserPinned).map(|dir| dir.join("TaskBar")),
        ];
        for entry in folders.into_iter().flatten().filter_map(|dir| fs::read_dir(dir).ok()).flatten().flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with("Oxide") && Path::new(&name).extension().is_some_and(|ext| ext == "lnk") {
                let _ = retarget(&entry.path(), from, to);
            }
        }
    }

    fn retarget(path: &Path, from: &Path, to: &Path) -> Result<()> {
        let link = link()?;
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: as in `add_shortcuts`, and Windows ends `target` in NUL.
        unsafe {
            let file = link.cast::<IPersistFile>()?;
            file.Load(&path, STGM_READ)?;
            let mut target = [0_u16; 1024];
            link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
            if until_nul(&target).eq_ignore_ascii_case(from) {
                link.SetPath(&HSTRING::from(to.as_os_str()))?;
                file.Save(&path, true)?;
            }
        }
        Ok(())
    }

    const INSTALLED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Oxide";

    /// What was set up for `rustcordia.exe`, Oxide's name before, opens `launcher` from now on:
    /// pinned shortcuts, start at sign-in and Discord's links.
    fn adopt(launcher: &Path) {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let _ = user.delete_subkey_all(INSTALLED.replace("Oxide", crate::home::FORMER));
        let Some(local) = launcher.parent().and_then(Path::parent) else { return };
        let old = local.join(crate::home::FORMER).join("rustcordia.exe");
        point_shortcuts(&old, launcher);
        let (old, new) = (old.to_string_lossy().to_lowercase(), launcher.to_string_lossy());
        for path in [r"Software\Microsoft\Windows\CurrentVersion\Run", r"Software\Classes\discord\shell\open\command"] {
            let Ok(key) = user.open_subkey_with_flags(path, KEY_READ | KEY_WRITE) else { continue };
            let names: Vec<String> = key.enum_values().flatten().map(|(name, _)| name).collect();
            for name in names {
                let Ok(command) = key.get_value::<String, _>(&name) else { continue };
                // Lower case can change a letter's length outside ASCII; such a path stays as it is.
                let lower = command.to_lowercase();
                if lower.len() == command.len() && let Some(at) = lower.find(&old) && command.is_char_boundary(at) && command.is_char_boundary(at + old.len()) {
                    let _ = key.set_value(&name, &format!("{}{new}{}", &command[..at], &command[at + old.len()..]));
                }
            }
        }
    }

    /// Lists Oxide among Windows' installed apps.
    pub fn register(launcher: &Path) -> Result<()> {
        adopt(launcher);
        let (entry, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(INSTALLED)?;
        let exe = launcher.display().to_string();
        entry.set_value("DisplayName", &"Oxide")?;
        entry.set_value("DisplayIcon", &exe)?;
        entry.set_value("DisplayVersion", &env!("CARGO_PKG_VERSION"))?;
        entry.set_value("Publisher", &"saucertru")?;
        entry.set_value("URLInfoAbout", &"https://github.com/saucertru/rustcordia")?;
        entry.set_value("InstallLocation", &launcher.parent().unwrap_or(launcher).display().to_string())?;
        entry.set_value("UninstallString", &format!("\"{exe}\" --uninstall"))?;
        entry.set_value("NoModify", &1_u32)?;
        entry.set_value("NoRepair", &1_u32)?;
        Ok(())
    }

    /// Uninstalling: nothing in the registry may name `launcher` afterwards.
    pub fn release_registry(launcher: &Path, discord: Option<&Path>) {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let _ = user.delete_subkey_all(INSTALLED);
        let mine = launcher.to_string_lossy().to_lowercase();
        if let Ok(run) = user.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_READ | KEY_WRITE) {
            let names: Vec<String> = run
                .enum_values()
                .flatten()
                .filter(|(_, value)| value.to_string().to_lowercase().contains(&mine))
                .map(|(name, _)| name)
                .collect();
            for name in names {
                let _ = run.delete_value(name);
            }
        }
        if let Ok(open) = user.open_subkey_with_flags(r"Software\Classes\discord\shell\open\command", KEY_READ | KEY_WRITE)
            && open.get_value::<String, _>("").is_ok_and(|command| command.to_lowercase().contains(&mine))
            && let Some(discord) = discord
        {
            let _ = open.set_value("", &format!("\"{}\" --url -- \"%1\"", discord.display()));
        }
    }
}

#[cfg(not(windows))]
pub fn release_registry(_: &std::path::Path, _: Option<&std::path::Path>) {}
