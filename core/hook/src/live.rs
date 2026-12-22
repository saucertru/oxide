//! Changing the running program.

use std::{
   ffi::c_void,
   ptr,
   sync::{
      Mutex,
      PoisonError,
   },
};

use windows_sys::Win32::{
   Foundation::GetLastError,
   System::{
      Diagnostics::Debug::FlushInstructionCache,
      Memory::{
         MEM_COMMIT,
         MEM_FREE,
         MEM_RESERVE,
         MEMORY_BASIC_INFORMATION,
         PAGE_EXECUTE_READ,
         PAGE_EXECUTE_READWRITE,
         VirtualAlloc,
         VirtualProtect,
         VirtualQuery,
      },
      SystemInformation::{
         GetSystemInfo,
         SYSTEM_INFO,
      },
      Threading::GetCurrentProcess,
   },
};

use crate::{
   Error,
   JUMP,
   LOOK,
   far_jump,
   jump,
   plan,
};

/// The most one hook needs: a far jump to our function, then the moved
/// instructions at their longest with the jump back.
const SLOT: usize = 128;
/// How far apart code and what it jumps to may be, with room to spare.
const REACH: usize = 0x7000_0000;

/// A stretch of memory near Discord's code for hooks to live in.
struct Block {
   base: usize,
   size: usize,
   used: usize,
}

static BLOCKS: Mutex<Vec<Block>> = Mutex::new(Vec::new());

/// A function that runs ours instead. It stays hooked when this is dropped, as
/// Discord's threads may be inside it at any time.
#[derive(Debug)]
pub struct Hook {
   target:   usize,
   original: usize,
}

impl Hook {
   /// Has the function at `target` run `ours`. `len` is the function's length
   /// where it is known, from the program's function table.
   ///
   /// # Errors
   ///
   /// When the function can't be hooked safely. It is unchanged then.
   ///
   /// # Safety
   ///
   /// `target` is the start of a function, readable for `len` bytes; `ours`
   /// has the same signature and calling convention; and no thread is inside
   /// the function's first instructions, which holds before Discord's own code
   /// has started.
   pub unsafe fn new(target: *const c_void, len: Option<usize>, ours: *const c_void) -> Result<Self, Error> {
      let start = target as usize;
      // SAFETY: the caller vouches for `len`. Without one, code this close to a
      // function's start is in the same page or the next one of the program.
      let code = unsafe { std::slice::from_raw_parts(target.cast::<u8>(), len.unwrap_or(LOOK)) };
      let plan = plan(code, start as u64, len.is_some())?;

      let mut blocks = BLOCKS.lock().unwrap_or_else(PoisonError::into_inner);
      let slot = reserve(&mut blocks, start)?;
      let relay = far_jump(ours as u64);
      let original = slot + 16;
      let moved = plan.moved_to(original as u64)?;
      if 16 + moved.len() > SLOT {
         return Err(Error::TooFar);
      }
      let entry = jump(start as u64, slot as u64)?;
      write(slot, &relay)?;
      write(original, &moved)?;
      write(start, &entry)?;
      Ok(Self { target: start, original })
   }

   /// What to call for the original function, with its own signature.
   #[must_use]
   pub fn original(&self) -> *const c_void {
      self.original as *const c_void
   }

   /// The hooked function.
   #[must_use]
   pub fn target(&self) -> *const c_void {
      self.target as *const c_void
   }
}

/// Free room for one hook within reach of `near`.
fn reserve(blocks: &mut Vec<Block>, near: usize) -> Result<usize, Error> {
   let reaches = |base: usize| base.abs_diff(near) < REACH;
   if let Some(block) = blocks.iter_mut().find(|block| reaches(block.base) && block.used + SLOT <= block.size) {
      block.used += SLOT;
      return Ok(block.base + block.used - SLOT);
   }
   // SAFETY: fills in the struct it is given.
   let step = unsafe {
      let mut info: SYSTEM_INFO = std::mem::zeroed();
      GetSystemInfo(&mut info);
      info.dwAllocationGranularity as usize
   };
   let base = find_free(near, step, true).or_else(|| find_free(near, step, false)).ok_or(Error::NoMemory)?;
   blocks.push(Block { base, size: step, used: SLOT });
   Ok(base)
}

/// Takes the closest free memory above (or below) `near`.
fn find_free(near: usize, step: usize, up: bool) -> Option<usize> {
   let mut at = near / step * step;
   while at.abs_diff(near) < REACH {
      // SAFETY: asking about an address never touches it.
      let info = unsafe {
         let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
         if VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) == 0 {
            return None;
         }
         info
      };
      let (from, to) = (info.BaseAddress as usize, info.BaseAddress as usize + info.RegionSize);
      if info.State == MEM_FREE {
         let spot = if up { from.max(at).div_ceil(step) * step } else { to.checked_sub(step)? / step * step };
         if spot >= from && spot + step <= to && spot.abs_diff(near) < REACH {
            // SAFETY: new memory at an address Windows just said is free.
            let got = unsafe { VirtualAlloc(spot as *const c_void, step, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READ) };
            if !got.is_null() {
               return Some(got as usize);
            }
         }
      }
      at = if up { to } else { (from / step * step).checked_sub(step)? };
   }
   None
}

/// Writes over code, giving the memory back its own protection after.
fn write(at: usize, bytes: &[u8]) -> Result<(), Error> {
   let place = at as *mut c_void;
   let mut before = 0;
   // SAFETY: `at` is a function's start or memory of ours; both hold
   // `bytes.len()` bytes, and no thread runs them now.
   unsafe {
      if VirtualProtect(place, bytes.len(), PAGE_EXECUTE_READWRITE, &mut before) == 0 {
         let _ = GetLastError();
         return Err(Error::Protected);
      }
      ptr::copy_nonoverlapping(bytes.as_ptr(), place.cast(), bytes.len());
      VirtualProtect(place, bytes.len(), before, &mut before);
      FlushInstructionCache(GetCurrentProcess(), place, bytes.len());
   }
   Ok(())
}

const _: () = assert!(JUMP <= 16);

#[cfg(test)]
mod tests {
   use std::sync::atomic::{
      AtomicUsize,
      Ordering::SeqCst,
   };

   use super::*;

   type Sum = unsafe extern "system" fn(u32, u32) -> u32;

   // Functions whose first bytes are known: data by distance, and a short jump.
   std::arch::global_asm!(
      ".globl ox_test_data", "ox_test_data:", "mov eax, dword ptr [rip + 3f]", "add eax, ecx", "add eax, edx", "ret", "3: .long 1000",
      ".globl ox_test_branch", "ox_test_branch:", "test ecx, ecx", "je 2f", "lea eax, [rcx + rdx]", "ret", "2: mov eax, 77", "ret",
      ".globl ox_test_twice", "ox_test_twice:", "push rbp", "mov rbp, rsp", "lea eax, [rcx + rdx]", "pop rbp", "ret",
   );
   unsafe extern "system" {
      fn ox_test_data(a: u32, b: u32) -> u32;
      fn ox_test_branch(a: u32, b: u32) -> u32;
      fn ox_test_twice(a: u32, b: u32) -> u32;
   }

   static ORIGINAL: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

   unsafe extern "system" fn ours<const N: usize>(a: u32, b: u32) -> u32 {
      // SAFETY: filled in before the hooked function is called again.
      let original: Sum = unsafe { std::mem::transmute(ORIGINAL[N].load(SeqCst)) };
      unsafe { original(a, b) + 10_000 }
   }

   fn hook(n: usize, target: Sum, ours: Sum) {
      // SAFETY: a test function no other thread runs.
      let hook = unsafe { Hook::new(target as *const c_void, None, ours as *const c_void) }.unwrap();
      ORIGINAL[n].store(hook.original() as usize, SeqCst);
   }

   #[test]
   fn runs_ours_and_the_original() {
      // SAFETY: plain sums.
      unsafe {
         assert_eq!(ox_test_data(1, 2), 1003);
         hook(0, ox_test_data, ours::<0>);
         assert_eq!(ox_test_data(1, 2), 11_003);

         hook(1, ox_test_branch, ours::<1>);
         assert_eq!((ox_test_branch(1, 2), ox_test_branch(0, 2)), (10_003, 10_077));
      }
   }

   #[test]
   fn hooks_stack() {
      // SAFETY: plain sums.
      unsafe {
         hook(2, ox_test_twice, ours::<2>);
         hook(3, ox_test_twice, ours::<3>);
         assert_eq!(ox_test_twice(1, 2), 20_003);
      }
   }
}
