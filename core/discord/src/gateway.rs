//! Listening to what Discord's gateway sends.

use std::{
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::OnceLock,
};

use ox_hook::Hook;

/// Discord's function, found by [`crate::places::gateway_message`]. The fourth
/// argument on are passed along unread.
type Handle = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void, *const Message, *mut c_void, usize, usize) -> *mut c_void;

/// How Discord hands a message over: borrowed, as where it is and how long, or
/// owned, as null and the `Vec` that has it.
#[repr(C)]
struct Message {
   start: *const u8,
   rest:  usize,
}

/// A `Vec<u8>` as Discord's compiler laid it out.
#[repr(C)]
struct Bytes {
   _capacity: usize,
   start:     *const u8,
   len:       usize,
}

impl Message {
   /// # Safety
   ///
   /// This is a message Discord is handing over right now.
   unsafe fn bytes(&self) -> &[u8] {
      let (start, len) = if self.start.is_null() {
         // SAFETY: a null start means that the rest points to a `Vec`.
         let bytes = unsafe { &*(self.rest as *const Bytes) };
         (bytes.start, bytes.len)
      } else {
         (self.start, self.rest)
      };
      if start.is_null() || len > isize::MAX as usize {
         return &[];
      }
      // SAFETY: Discord reads the same bytes next.
      unsafe { std::slice::from_raw_parts(start, len) }
   }
}

type Listener = Box<dyn Fn(&[u8]) + Send + Sync>;

static LISTENER: OnceLock<Listener> = OnceLock::new();
static ORIGINAL: OnceLock<Handle> = OnceLock::new();

/// Has `listener` see each message before Discord does, on Discord's thread for
/// it, so it must be quick.
///
/// # Errors
///
/// When the function can't be hooked, or already is.
///
/// # Safety
///
/// `function`, `len` bytes long, is Discord's function that
/// [`crate::places::gateway_message`] finds, and no message has arrived yet.
pub unsafe fn listen(function: *const c_void, len: usize, listener: Listener) -> Result<(), ox_hook::Error> {
   if LISTENER.set(listener).is_err() {
      return Err(ox_hook::Error::Protected);
   }
   // SAFETY: the caller vouches for the function, and `handle` has its signature.
   let hook = unsafe { Hook::new(function, Some(len), handle as *const c_void) }?;
   // SAFETY: calling a hook's original is calling the function it replaced.
   let _ = ORIGINAL.set(unsafe { std::mem::transmute::<*const c_void, Handle>(hook.original()) });
   Ok(())
}

unsafe extern "C-unwind" fn handle(out: *mut c_void, session: *mut c_void, message: *const Message, a: *mut c_void, b: usize, c: usize) -> *mut c_void {
   // A mistake of ours must not end Discord's connection.
   let _ = catch_unwind(AssertUnwindSafe(|| {
      if let (Some(listener), false) = (LISTENER.get(), message.is_null()) {
         // SAFETY: called with what Discord passed.
         listener(unsafe { (*message).bytes() });
      }
   }));
   let original = ORIGINAL.wait();
   // SAFETY: Discord's own arguments.
   unsafe { original(out, session, message, a, b, c) }
}
