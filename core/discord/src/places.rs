//! Finds the places in Discord that Oxide hooks, each by what the program shows
//! of it, so a new build needs no new addresses.

use iced_x86::{
   Code,
   Decoder,
   DecoderOptions,
   Instruction,
   Mnemonic,
   OpKind,
   Register,
};
use ox_scan::{
   Function,
   Image,
   only_user_of,
};

fn instructions<'a>(image: &Image<'a>, function: Function) -> impl Iterator<Item = Instruction> + use<'a> {
   let code = image.slice(function.start, function.end - function.start).unwrap_or_default();
   // Addresses relative to where the program loads, like everything here.
   Decoder::with_ip(64, code, u64::from(function.start), DecoderOptions::NONE).into_iter()
}

/// The functions `function` calls directly, in order.
fn callees(image: &Image<'_>, function: Function) -> Vec<Function> {
   instructions(image, function)
      .filter(|instruction| instruction.code() == Code::Call_rel32_64)
      .filter_map(|call| {
         let start = u32::try_from(call.near_branch_target()).ok()?;
         image.function_at(start).filter(|callee| callee.start == start)
      })
      .collect()
}

/// The function every message from Discord's gateway goes through, unpacked and
/// whole, before Discord reads it.
///
/// The function that takes compressed data from the socket is the only one with
/// the text about falling back from zstd. It unpacks the data with one function
/// and hands the result to this one, by far the largest it calls. Two things
/// must hold for it to be the right one: it compares a byte with 0x83, which
/// starts every message in Erlang's format, and it reads the message through
/// its third argument the way [`crate::gateway`] does.
#[must_use]
pub fn gateway_message(image: &Image<'_>) -> Option<Function> {
   let receive = only_user_of(image, b"gateway: zstd-stream failed; reconnecting with zlib-stream")?;
   let handle = callees(image, receive).into_iter().max_by_key(|callee| callee.end - callee.start)?;
   let erlang = instructions(image, handle).any(|instruction| instruction.mnemonic() == Mnemonic::Cmp && instruction.op1_kind() == OpKind::Immediate8 && instruction.immediate8() == 0x83);
   (erlang && reads_message(image, handle)).then_some(handle)
}

/// Whether `function` starts by loading both words its third argument points to.
fn reads_message(image: &Image<'_>, function: Function) -> bool {
   let mut seen = [false; 2];
   for instruction in instructions(image, function).take(60) {
      if instruction.mnemonic() == Mnemonic::Mov && instruction.op1_kind() == OpKind::Memory && instruction.memory_base() == Register::R8 && instruction.memory_index() == Register::None {
         match instruction.memory_displacement64() {
            0 => seen[0] = true,
            8 => seen[1] = true,
            _ => return false,
         }
      } else if instruction.op_count() > 0 && instruction.op0_kind() == OpKind::Register && instruction.op0_register().full_register() == Register::R8 && instruction.mnemonic() != Mnemonic::Cmp {
         break;
      }
   }
   seen == [true; 2]
}
