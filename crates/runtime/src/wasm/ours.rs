//! Hands plugins over to Oxide's own engine in `oxide.dll`, as far as that runs
//! them. A plugin stays here too, for its settings page, but hears no more events
//! while Oxide's engine has it. This goes when all of this crate does.

use std::{
   path::Path,
   sync::OnceLock,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Passed {
   start: *const u8,
   len:   usize,
}

impl From<&[u8]> for Passed {
   fn from(bytes: &[u8]) -> Self {
      Self { start: bytes.as_ptr(), len: bytes.len() }
   }
}

impl From<&str> for Passed {
   fn from(text: &str) -> Self {
      text.as_bytes().into()
   }
}

struct Oxide {
   offer: unsafe extern "C" fn(Passed, Passed, Passed, Passed) -> bool,
   set:   unsafe extern "C" fn(Passed, Passed, Passed),
   stop:  unsafe extern "C" fn(Passed),
   runs:  unsafe extern "C" fn(Passed) -> bool,
}

/// `oxide.dll`'s side, when it is loaded and new enough.
fn oxide() -> Option<&'static Oxide> {
   static OXIDE: OnceLock<Option<Oxide>> = OnceLock::new();
   OXIDE.get_or_init(find).as_ref()
}

#[cfg(not(windows))]
fn find() -> Option<Oxide> {
   None
}

#[cfg(windows)]
fn find() -> Option<Oxide> {
   use std::ffi::{
      CStr,
      c_char,
      c_void,
   };
   #[link(name = "kernel32")]
   unsafe extern "system" {
      fn GetModuleHandleA(name: *const c_char) -> *mut c_void;
      fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
   }
   // SAFETY: both only look. `oxide.dll` never unloads.
   let find = |name: &CStr| unsafe {
      let module = GetModuleHandleA(c"oxide.dll".as_ptr());
      let found = if module.is_null() { module } else { GetProcAddress(module, name.as_ptr()) };
      (!found.is_null()).then_some(found)
   };
   let (offer, set, stop, runs) = (find(c"oxide_offer")?, find(c"oxide_set")?, find(c"oxide_stop")?, find(c"oxide_runs")?);
   // SAFETY: `core/loader/src/plugins.rs` has them with these signatures.
   unsafe {
      Some(Oxide {
         offer: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Passed, Passed, Passed, Passed) -> bool>(offer),
         set:   std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Passed, Passed, Passed)>(set),
         stop:  std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Passed)>(stop),
         runs:  std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Passed) -> bool>(runs),
      })
   }
}

/// Plugin `name` starts, with `settings` as the user chose them.
pub fn offer(name: &str, bytes: &[u8], settings: &impl serde::Serialize, storage: &Path) {
   let (Some(oxide), Ok(settings)) = (oxide(), serde_json::to_string(settings)) else { return };
   let storage = storage.to_string_lossy();
   // SAFETY: all of it lives until the call returns.
   if unsafe { (oxide.offer)(name.into(), bytes.into(), settings.as_str().into(), storage.as_ref().into()) } {
      log::info!("[{name}] moves to Oxide's own engine");
   }
}

pub fn set(name: &str, key: &str, value: &impl serde::Serialize) {
   if let (Some(oxide), Ok(value)) = (oxide(), serde_json::to_string(value)) {
      // SAFETY: as above.
      unsafe { (oxide.set)(name.into(), key.into(), value.as_str().into()) };
   }
}

pub fn stop(name: &str) {
   if let Some(oxide) = oxide() {
      // SAFETY: as above.
      unsafe { (oxide.stop)(name.into()) };
   }
}

/// Whether plugin `name` runs there, so that it hears nothing here.
pub fn runs(name: &str) -> bool {
   // SAFETY: as above.
   oxide().is_some_and(|oxide| unsafe { (oxide.runs)(name.into()) })
}
