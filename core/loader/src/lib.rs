//! `rustcordia.dll`, Rustcordia's own entry into Discord. The launcher loads it
//! into Discord before Discord's first instruction runs. It writes a line to
//! Rustcordia's core log and then has Discord's main thread load the parts of
//! Rustcordia that are not ours yet (`phoenix.dll`, from Sunbird) right after
//! it, so they still start before Discord does.
//!
//! As our own parts replace those, they move in here, and the last step drops
//! `phoenix.dll`.
//!
//! Set `RUSTCORDIA_CORE_ONLY=1` to start Discord with only this DLL, as a test
//! that ours loads on its own.

#![cfg(windows)]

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
      SystemTime,
      UNIX_EPOCH,
   },
};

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
pub static RUSTCORDIA_CORE: [u8; 32] = *b"rustcordia-core:0.1.0;\0\0\0\0\0\0\0\0\0\0";

/// The parts of Rustcordia still Sunbird's, beside this DLL.
const NOT_OURS_YET: &str = "phoenix.dll";

fn module_path(module: HMODULE) -> Option<PathBuf> {
   let mut buffer = vec![0u16; 1024];
   // SAFETY: the buffer is as long as we say.
   let len = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
   (len > 0 && len < buffer.len()).then(|| PathBuf::from(OsString::from_wide(&buffer[..len])))
}

fn log(line: &str) {
   let Some(local) = std::env::var_os("LOCALAPPDATA") else { return };
   let dir = Path::new(&local).join("Rustcordia").join("logs");
   let _ = std::fs::create_dir_all(&dir);
   let Ok(mut file) = OpenOptions::new().create(true).append(true).open(dir.join("core.log")) else {
      return;
   };
   let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
   // SAFETY: no arguments.
   let pid = unsafe { GetCurrentProcessId() };
   let _ = writeln!(file, "{seconds} pid {pid}: {line}");
}

/// Has this thread load `dll` as soon as the current APC returns, which on
/// Discord's main thread is still before Discord's own code runs.
fn load_next(dll: &Path) -> bool {
   let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
   // Kept for the life of the process: the APC reads it later.
   let path = Box::leak(wide.into_boxed_slice());
   // SAFETY: kernel32 is loaded in every process, and `LoadLibraryW` takes one
   // pointer-sized argument the way an APC routine does.
   unsafe {
      let kernel32: Vec<u16> = "kernel32.dll".encode_utf16().chain([0]).collect();
      let Some(load) = GetProcAddress(GetModuleHandleW(kernel32.as_ptr()), c"LoadLibraryW".as_ptr().cast())
      else {
         return false;
      };
      let routine: unsafe extern "system" fn(usize) = std::mem::transmute(load);
      QueueUserAPC(Some(routine), GetCurrentThread(), path.as_ptr() as usize) != 0
   }
}

fn start(module: HMODULE) {
   let Some(me) = module_path(module) else { return };
   let exe = module_path(std::ptr::null_mut()).unwrap_or_default();
   log(&format!("rustcordia.dll 0.1.0 started in {}", exe.display()));
   if std::env::var_os("RUSTCORDIA_CORE_ONLY").is_some_and(|value| value == "1") {
      log("RUSTCORDIA_CORE_ONLY is set: running without phoenix.dll");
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
