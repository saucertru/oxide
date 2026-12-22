//! `oxide.dll`, Oxide's own entry into Discord. The launcher loads it
//! into Discord before Discord's first instruction runs. Discord's main thread
//! then runs [`begin`], which puts in our hooks, and loads the parts of Oxide
//! that are not ours yet (`phoenix.dll`, from Sunbird), all before Discord's own
//! code starts.
//!
//! As our own parts replace those, they move in here, and the last step drops
//! `phoenix.dll`.
//!
//! Set `OXIDE_CORE_ONLY=1` to start Discord with only this DLL, as a test
//! that ours loads on its own.

#![cfg(windows)]

mod events;
mod plugins;
mod state;

use std::{
   ffi::OsString,
   fs::OpenOptions,
   io::Write,
   os::windows::ffi::{
      OsStrExt,
      OsStringExt,
   },
   path::{
      Path,
      PathBuf,
   },
   time::{
      Instant,
      SystemTime,
      UNIX_EPOCH,
   },
};

use ox_scan::Image;
use state::State;
use windows_sys::Win32::{
   Foundation::HMODULE,
   System::{
      LibraryLoader::{
         GetModuleFileNameW,
         GetModuleHandleW,
         GetProcAddress,
      },
      SystemServices::DLL_PROCESS_ATTACH,
      Threading::{
         GetCurrentProcessId,
         GetCurrentThread,
         QueueUserAPC,
      },
   },
};

/// The launcher reads this to tell which loader a file is.
#[used]
#[unsafe(no_mangle)]
pub static OXIDE_CORE: [u8; 32] = *b"oxide-core:0.3.0;\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

/// The parts of Oxide still Sunbird's, beside this DLL.
const NOT_OURS_YET: &str = "phoenix.dll";

fn module_path(module: HMODULE) -> Option<PathBuf> {
   let mut buffer = vec![0u16; 1024];
   // SAFETY: the buffer is as long as we say.
   let len = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
   (len > 0 && len < buffer.len()).then(|| PathBuf::from(OsString::from_wide(&buffer[..len])))
}

/// Oxide's folder, `%LOCALAPPDATA%\Oxide`.
fn home() -> Option<PathBuf> {
   std::env::var_os("LOCALAPPDATA").map(|local| Path::new(&local).join("Oxide"))
}

fn log(line: &str) {
   let Some(dir) = home().map(|home| home.join("logs")) else { return };
   let _ = std::fs::create_dir_all(&dir);
   let Ok(mut file) = OpenOptions::new().create(true).append(true).open(dir.join("core.log")) else {
      return;
   };
   let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
   // SAFETY: no arguments.
   let pid = unsafe { GetCurrentProcessId() };
   let _ = writeln!(file, "{seconds} pid {pid}: {line}");
}

/// A log larger than this starts afresh, and the old one is kept once.
const LONGEST_LOG: u64 = 1 << 20;

fn tidy_logs() {
   let Some(dir) = home().map(|home| home.join("logs")) else { return };
   for name in ["core.log", "plugins.log"] {
      let log = dir.join(name);
      if std::fs::metadata(&log).is_ok_and(|log| log.len() > LONGEST_LOG) {
         let _ = std::fs::rename(&log, log.with_extension("old.log"));
      }
   }
}

/// Notes where our own code failed. Not what it said, which could have something
/// of a message in it. Only for this DLL: Discord's code has its own.
fn note_failures() {
   std::panic::set_hook(Box::new(|failure| {
      let place = failure.location().map_or_else(|| "somewhere".into(), ToString::to_string);
      log(&format!("a mistake of ours at {place}, in thread {:?}", std::thread::current().name().unwrap_or("Discord's")));
   }));
}

/// Has this thread run `routine` once Windows is done loading this DLL, which on
/// Discord's main thread is still before Discord's own code runs. They run in
/// the order they were added.
fn run_next(routine: unsafe extern "system" fn(usize), data: usize) -> bool {
   // SAFETY: a function that stays loaded, on this very thread.
   unsafe { QueueUserAPC(Some(routine), GetCurrentThread(), data) != 0 }
}

/// Has this thread load `dll` then.
fn load_next(dll: &Path) -> bool {
   let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
   // Kept for the life of the process: it is read later.
   let path = Box::leak(wide.into_boxed_slice());
   // SAFETY: kernel32 is loaded in every process, and `LoadLibraryW` takes one
   // pointer-sized argument the way such a routine does.
   let routine: unsafe extern "system" fn(usize) = unsafe {
      let kernel32: Vec<u16> = "kernel32.dll".encode_utf16().chain([0]).collect();
      let Some(load) = GetProcAddress(GetModuleHandleW(kernel32.as_ptr()), c"LoadLibraryW".as_ptr().cast())
      else {
         return false;
      };
      std::mem::transmute(load)
   };
   run_next(routine, path.as_ptr() as usize)
}

/// Puts in our hooks. Nothing here may stop Discord from starting.
unsafe extern "system" fn begin(_: usize) {
   if std::panic::catch_unwind(hook_discord).is_err() {
      log("our hooks failed to start; Discord goes on without them");
   }
}

fn hook_discord() {
   if std::env::var_os("OXIDE_NO_HOOKS").is_some_and(|value| value == "1") {
      log("OXIDE_NO_HOOKS is set: no hooks of ours");
      return;
   }
   // SAFETY: the program this process runs. Its headers fill at least a page,
   // and say how much of it Windows mapped after them.
   let (base, image) = unsafe {
      let base = GetModuleHandleW(std::ptr::null()).cast::<u8>().cast_const();
      let headers = std::slice::from_raw_parts(base, 0x1000);
      let Some(size) = Image::loaded_size(headers) else { return };
      let Ok(image) = Image::loaded(std::slice::from_raw_parts(base, size)) else { return };
      (base, image)
   };
   let Some(build) = image.build() else { return };
   let started = Instant::now();
   let mut state = State::load(&build);
   let place = state.place(&image);
   let Some(place) = place else {
      log(&format!("Discord build {build}: the gateway wasn't found"));
      return;
   };
   log(&format!("Discord build {build}: gateway at {:#x}, found in {:.0?}", place.start, started.elapsed()));
   if !state.may_try() {
      log("the last 3 starts ended early, so this one goes without our hooks; the next one tries again");
      return;
   }
   if let Some(home) = home() {
      plugins::start(&home);
   }
   let listener = events::start(state);
   // SAFETY: the place it is for, and Discord's code hasn't started.
   match unsafe { ox_discord::gateway::listen(base.add(place.start as usize).cast(), (place.end - place.start) as usize, listener) } {
      Ok(()) => log("listening to the gateway"),
      Err(err) => log(&format!("couldn't hook the gateway: {err}")),
   }
}

fn start(module: HMODULE) {
   let Some(me) = module_path(module) else { return };
   let exe = module_path(std::ptr::null_mut()).unwrap_or_default();
   tidy_logs();
   note_failures();
   log(&format!("oxide.dll {} started in {}", env!("CARGO_PKG_VERSION"), exe.display()));
   if !run_next(begin, 0) {
      log("couldn't queue our hooks");
   }
   if std::env::var_os("OXIDE_CORE_ONLY").is_some_and(|value| value == "1") {
      log("OXIDE_CORE_ONLY is set: running without phoenix.dll");
      return;
   }
   let rest = me.with_file_name(NOT_OURS_YET);
   if !rest.is_file() {
      log(&format!("{} is missing", rest.display()));
   } else if load_next(&rest) {
      log("phoenix.dll comes next");
   } else {
      log("couldn't queue phoenix.dll");
   }
}

/// # Safety
///
/// Called by Windows' loader only.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut core::ffi::c_void) -> i32 {
   if reason == DLL_PROCESS_ATTACH {
      // Nothing here may load another DLL directly: Windows' loader lock is held.
      start(module);
   }
   1
}
