//! Oxide's hooks: has one of Discord's functions run ours instead, and lets
//! ours call the original.
//!
//! The first five bytes of the function become a jump. The whole instructions
//! those bytes belonged to move to a small block of new memory near the
//! function, followed by a jump to the rest of it: calling that block is
//! calling the original. An instruction that finds something by its distance
//! from itself is rewritten for its new place.
//!
//! [`plan`] is the part that decides, and works on any bytes on any system.
//! [`Hook`] is the part that changes a running program, on Windows.

#[cfg(windows)]
mod live;
#[cfg(windows)]
pub use live::Hook;

use iced_x86::{
   BlockEncoder,
   BlockEncoderOptions,
   Decoder,
   DecoderOptions,
   FlowControl,
   Instruction,
   InstructionBlock,
};

/// The size of the jump written over a function's start.
pub const JUMP: usize = 5;

/// No x86-64 instruction is longer, so this many bytes always hold all the
/// instructions a jump overwrites.
pub const LOOK: usize = JUMP - 1 + 15;

/// Why a function can't be hooked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
   /// The function ends before a jump fits.
   TooShort,
   /// Its first bytes aren't instructions.
   NotCode,
   /// The rest of the function jumps back into the bytes that would move.
   LoopsToStart,
   /// Something it refers to is over 2 GB from where it would move.
   TooFar,
   /// Windows gave no memory near the function.
   NoMemory,
   /// Windows didn't let the function be changed.
   Protected,
}

impl std::fmt::Display for Error {
   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
      f.write_str(match self {
         Self::TooShort => "the function is too short",
         Self::NotCode => "the function doesn't start with code",
         Self::LoopsToStart => "the function loops back to its start",
         Self::TooFar => "the function refers to something too far away",
         Self::NoMemory => "there is no free memory near the function",
         Self::Protected => "the function can't be changed",
      })
   }
}

impl std::error::Error for Error {}

/// A function's start, ready to move.
#[derive(Clone, Debug)]
pub struct Plan {
   /// The whole instructions the jump overwrites.
   instructions: Vec<Instruction>,
   /// How many bytes they take.
   pub taken:    usize,
   /// Where the function is.
   start:        u64,
}

/// Works out which instructions of the function at `start` have to move. `code`
/// is the function from its start; the more of it is given, the surer it is
/// that nothing in it jumps back into the moved bytes. `whole` says that `code`
/// is the entire function, so one that ends early is refused instead of read
/// past.
///
/// # Errors
///
/// [`Error::TooShort`], [`Error::NotCode`] or [`Error::LoopsToStart`].
pub fn plan(code: &[u8], start: u64, whole: bool) -> Result<Plan, Error> {
   let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
   let mut instructions = Vec::new();
   let mut taken = 0;
   while taken < JUMP {
      if !decoder.can_decode() {
         return Err(if whole { Error::TooShort } else { Error::NotCode });
      }
      let instruction = decoder.decode();
      if instruction.is_invalid() {
         return Err(Error::NotCode);
      }
      taken += instruction.len();
      // What follows a jump away or a return belongs to something else, unless
      // the bytes after it up to the jump's size are this function's too.
      let ends = matches!(instruction.flow_control(), FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch | FlowControl::Interrupt);
      instructions.push(instruction);
      if ends && taken < JUMP {
         return Err(Error::TooShort);
      }
   }
   let moved = start + 1..start + taken as u64;
   if instructions.iter().any(|instruction| branch_target(instruction).is_some_and(|target| moved.contains(&target))) {
      return Err(Error::LoopsToStart);
   }
   while decoder.can_decode() {
      let instruction = decoder.decode();
      if branch_target(&instruction).is_some_and(|target| moved.contains(&target)) {
         return Err(Error::LoopsToStart);
      }
   }
   Ok(Plan { instructions, taken, start })
}

fn branch_target(instruction: &Instruction) -> Option<u64> {
   (instruction.is_jcc_short_or_near() || instruction.is_jmp_short_or_near() || instruction.is_jcx_short() || instruction.is_loop() || instruction.is_loopcc() || instruction.is_call_near())
      .then(|| instruction.near_branch_target())
}

impl Plan {
   /// The block to put at `at`: the moved instructions, then a jump to the rest
   /// of the function.
   ///
   /// # Errors
   ///
   /// [`Error::TooFar`] when `at` is over 2 GB from what they refer to.
   pub fn moved_to(&self, at: u64) -> Result<Vec<u8>, Error> {
      let mut instructions = self.instructions.clone();
      let falls_through = !matches!(self.instructions.last().map(Instruction::flow_control), Some(FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch));
      if falls_through {
         let mut back = Instruction::with_branch(iced_x86::Code::Jmp_rel32_64, self.start + self.taken as u64).map_err(|_| Error::NotCode)?;
         // An address of its own: block encoding tells instructions apart by it.
         back.set_ip(u64::MAX - 16);
         instructions.push(back);
      }
      let block = InstructionBlock::new(&instructions, at);
      BlockEncoder::encode(64, block, BlockEncoderOptions::NONE).map(|done| done.code_buffer).map_err(|_| Error::TooFar)
   }
}

/// `jmp to`, as it reads at `at`.
///
/// # Errors
///
/// [`Error::TooFar`] past 2 GB.
pub fn jump(at: u64, to: u64) -> Result<[u8; JUMP], Error> {
   let distance = to.wrapping_sub(at + JUMP as u64) as i64;
   let distance = i32::try_from(distance).map_err(|_| Error::TooFar)?.to_le_bytes();
   Ok([0xe9, distance[0], distance[1], distance[2], distance[3]])
}

/// `jmp to` for any distance: a jump through the address stored right after it.
#[must_use]
pub fn far_jump(to: u64) -> [u8; 14] {
   let mut code = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
   code[6..].copy_from_slice(&to.to_le_bytes());
   code
}

#[cfg(test)]
mod tests {
   use super::*;

   const START: u64 = 0x1_4000_1000;
   const NEAR: u64 = 0x1_4800_0000;

   fn decode(code: &[u8], ip: u64) -> Vec<Instruction> {
      Decoder::with_ip(64, code, ip, DecoderOptions::NONE).into_iter().collect()
   }

   #[test]
   fn moves_whole_instructions_and_jumps_back() {
      // push rbp; push rsi; sub rsp, 0x28; mov eax, 1; ret
      let code = [0x55, 0x56, 0x48, 0x83, 0xec, 0x28, 0xb8, 1, 0, 0, 0, 0xc3];
      let plan = plan(&code, START, true).unwrap();
      assert_eq!(plan.taken, 6);
      let moved = plan.moved_to(NEAR).unwrap();
      assert_eq!(moved[..6], code[..6]);
      assert_eq!(moved[6..], jump(NEAR + 6, START + 6).unwrap());
   }

   #[test]
   fn keeps_pointing_at_the_same_data() {
      // mov rax, [rip + 0x100]; ret
      let code = [0x48, 0x8b, 0x05, 0, 1, 0, 0, 0xc3];
      let moved = plan(&code, START, true).unwrap().moved_to(NEAR).unwrap();
      assert_eq!(decode(&moved, NEAR)[0].ip_rel_memory_address(), START + 7 + 0x100);
   }

   #[test]
   fn grows_a_short_jump_to_reach_from_afar() {
      // test ecx, ecx; je +4; mov eax, ecx; ret; nop; nop; xor eax, eax; ret
      let code = [0x85, 0xc9, 0x74, 0x05, 0x89, 0xc8, 0xc3, 0x90, 0x90, 0x31, 0xc0, 0xc3];
      let moved = plan(&code, START, true).unwrap().moved_to(NEAR).unwrap();
      assert_eq!(decode(&moved, NEAR)[1].near_branch_target(), START + 9);
   }

   #[test]
   fn moves_another_tools_jump() {
      let there = jump(START, START + 0x10_0000).unwrap();
      let moved = plan(&there, START, false).unwrap().moved_to(NEAR).unwrap();
      assert_eq!(decode(&moved, NEAR)[0].near_branch_target(), START + 0x10_0000);
      // The far kind keeps its address behind the bytes our jump covers.
      let far = far_jump(0x7ff0_0000_0000);
      let moved = plan(&far, START, false).unwrap().moved_to(NEAR).unwrap();
      assert_eq!(decode(&moved, NEAR)[0].ip_rel_memory_address(), START + 6);
   }

   #[test]
   fn refuses_what_it_would_break() {
      assert_eq!(plan(&[0xc3, 0xcc, 0xcc, 0xcc, 0xcc], START, true).unwrap_err(), Error::TooShort);
      assert_eq!(plan(&[0x31, 0xc0], START, true).unwrap_err(), Error::TooShort);
      // xor eax, eax; inc eax; dec ecx; jne back to the inc; ret
      let looping = [0x31, 0xc0, 0xff, 0xc0, 0xff, 0xc9, 0x75, 0xfa, 0xc3];
      assert_eq!(plan(&looping, START, true).unwrap_err(), Error::LoopsToStart);
   }
}
