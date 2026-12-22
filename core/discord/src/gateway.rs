//! Hearing, and changing, what Discord's gateway sends.

use std::{
   collections::VecDeque,
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      Mutex,
      atomic::{
         AtomicBool,
         Ordering::Relaxed,
      },
      OnceLock,
      PoisonError,
   },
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

/// Sees a message, and answers one to have Discord read instead, in the same
/// format, or `None` to leave it.
type Listener = Box<dyn Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync>;

/// How many of our messages stay in memory after Discord read them, in case what
/// it made of one still points into it.
const KEPT: usize = 32;

static CHANGED: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());

/// Keeps `message`, and answers how Discord wants to be handed it.
fn hand_over(message: Vec<u8>) -> Message {
   let handed = Message { start: message.as_ptr(), rest: message.len() };
   let mut kept = CHANGED.lock().unwrap_or_else(PoisonError::into_inner);
   if kept.len() == KEPT {
      kept.pop_front();
   }
   // Moving a `Vec` leaves its bytes where they are.
   kept.push_back(message);
   handed
}

static LISTENER: OnceLock<Listener> = OnceLock::new();
static ORIGINAL: OnceLock<Handle> = OnceLock::new();

/// What Discord's function answers when it can't read a message.
const UNREADABLE: u64 = 0x8000_0000_0000_0004;

/// Set when Discord turned down a message of ours. From then on it gets only its
/// own, as it starts a new connection after one it can't read.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether Discord turned down a message of ours.
#[must_use]
pub fn refused() -> bool {
   REFUSED.load(Relaxed)
}

/// Events waiting for the next message from the gateway.
static EXTRA: Mutex<VecDeque<(String, String)>> = Mutex::new(VecDeque::new());

/// How many of them may wait, and how many go along with one message.
const MOST_EXTRA: usize = 1024;
const AT_ONCE: usize = 64;

/// Has Discord read an event as if its gateway had sent it, right after the next
/// message that really comes. `data` is JSON. Answers whether it will.
pub fn deliver(name: &str, data: &str) -> bool {
   let mut extra = EXTRA.lock().unwrap_or_else(PoisonError::into_inner);
   let fits = LISTENER.get().is_some() && !refused() && extra.len() < MOST_EXTRA;
   if fits {
      extra.push_back((name.to_owned(), data.to_owned()));
   }
   fits
}

/// The waiting events, written the way `like` is.
fn extra(like: &[u8]) -> Vec<Vec<u8>> {
   let mut extra = EXTRA.lock().unwrap_or_else(PoisonError::into_inner);
   let count = extra.len().min(AT_ONCE);
   extra.drain(..count).filter_map(|(name, data)| crate::frame::event(like, &name, &data)).collect()
}

/// Has `listener` see each message before Discord does, on Discord's thread for
/// it, so Discord waits for it.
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
   let original = ORIGINAL.wait();
   // A mistake of ours must not end Discord's connection.
   let changed = catch_unwind(AssertUnwindSafe(|| {
      let listener = LISTENER.get().filter(|_| !message.is_null())?;
      // SAFETY: called with what Discord passed.
      let bytes = unsafe { (*message).bytes() };
      let first = bytes.first().copied();
      Some((listener(bytes).filter(|changed| !changed.is_empty() && !refused()).map(hand_over), first))
   }));
   let (changed, first) = changed.ok().flatten().unwrap_or((None, None));
   let given = changed.as_ref().map_or(message, std::ptr::from_ref);
   // SAFETY: Discord's own arguments, with a message laid out as its own are.
   let answer = unsafe { original(out, session, given, a, b, c) };
   // SAFETY: the function has written its answer there, 8 bytes at the least.
   let unreadable = || unsafe { out.cast::<u64>().read_unaligned() } == UNREADABLE;
   if unreadable() {
      if changed.is_some() {
         REFUSED.store(true, Relaxed);
      }
      return answer;
   }
   let extra = catch_unwind(|| first.map(|first| extra(&[first]))).ok().flatten().unwrap_or_default();
   for message in extra {
      // Where Discord writes what it makes of it, far more than it needs. For an
      // event that is only that all went well.
      let mut own = [0_u64; 256];
      let message = hand_over(message);
      // SAFETY: as above. The event goes in the same list, after the real one.
      unsafe { original(own.as_mut_ptr().cast(), session, &raw const message, a, b, c) };
      if own[0] == UNREADABLE {
         REFUSED.store(true, Relaxed);
         break;
      }
   }
   answer
}
