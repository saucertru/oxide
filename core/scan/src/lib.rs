//! Oxide's scanner: finds places in Discord.exe from what the file itself
//! shows, with no list of addresses or byte patterns kept for any build.
//!
//! Discord's native client is a Rust program. Its read-only data holds the
//! names of its types and modules and its text, and its function table
//! (`.pdata`) marks where every function starts and ends. A place is found by
//! a text it uses: the instructions that load that text's address, and the
//! function those instructions sit in.

use std::ops::Range;

/// Why a file can't be read as a 64-bit Windows program.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
   NotPe,
   Not64Bit,
   Truncated,
}

/// One section of the program, by its address once loaded.
#[derive(Clone, Debug)]
pub struct Section {
   pub name:  String,
   /// Relative to where the program loads.
   pub rva:   u32,
   pub size:  u32,
   /// Where its bytes are in the file.
   pub raw:   u32,
   pub raw_n: u32,
}

/// A function's span, relative to where the program loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Function {
   pub start: u32,
   pub end:   u32,
}

pub struct Image<'a> {
   pub bytes:     &'a [u8],
   pub sections:  Vec<Section>,
   /// Every function in `.pdata`, sorted by start, without duplicates.
   pub functions: Vec<Function>,
   pub image_base: u64,
   /// Whether `bytes` are the program as loaded, where everything is at its RVA,
   /// and not as in its file.
   loaded:        bool,
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Error> {
   Ok(u16::from_le_bytes(bytes.get(at..at + 2).ok_or(Error::Truncated)?.try_into().unwrap()))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Error> {
   Ok(u32::from_le_bytes(bytes.get(at..at + 4).ok_or(Error::Truncated)?.try_into().unwrap()))
}

impl<'a> Image<'a> {
   /// Reads the headers and the function table of a program file.
   ///
   /// # Errors
   ///
   /// When `bytes` isn't a complete 64-bit Windows program.
   pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
      Self::read(bytes, false)
   }

   /// Reads a program that Windows has loaded, `bytes` being all of it from
   /// where it loaded.
   ///
   /// # Errors
   ///
   /// As [`Image::parse`].
   pub fn loaded(bytes: &'a [u8]) -> Result<Self, Error> {
      Self::read(bytes, true)
   }

   /// How much memory the program whose headers are in `bytes` takes up loaded.
   #[must_use]
   pub fn loaded_size(bytes: &[u8]) -> Option<usize> {
      let pe = u32_at(bytes, 0x3c).ok()? as usize;
      (bytes.get(pe..pe + 4)? == b"PE\0\0").then(|| u32_at(bytes, pe + 24 + 56).ok()).flatten().map(|size| size as usize)
   }

   /// When this build was linked and how large it is, to tell builds apart.
   #[must_use]
   pub fn build(&self) -> Option<String> {
      let pe = u32_at(self.bytes, 0x3c).ok()? as usize;
      Some(format!("{:08x}-{:x}", u32_at(self.bytes, pe + 8).ok()?, u32_at(self.bytes, pe + 24 + 56).ok()?))
   }

   fn read(bytes: &'a [u8], loaded: bool) -> Result<Self, Error> {
      if bytes.get(..2) != Some(b"MZ") {
         return Err(Error::NotPe);
      }
      let pe = u32_at(bytes, 0x3c)? as usize;
      if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
         return Err(Error::NotPe);
      }
      let count = u16_at(bytes, pe + 6)? as usize;
      let optional_size = u16_at(bytes, pe + 20)? as usize;
      let optional = pe + 24;
      if u16_at(bytes, optional)? != 0x20b {
         return Err(Error::Not64Bit);
      }
      let image_base = u64::from(u32_at(bytes, optional + 24)?) | u64::from(u32_at(bytes, optional + 28)?) << 32;
      let table = optional + optional_size;
      let mut sections = Vec::with_capacity(count);
      for index in 0..count {
         let at = table + 40 * index;
         let name = bytes.get(at..at + 8).ok_or(Error::Truncated)?;
         let name = String::from_utf8_lossy(name).trim_end_matches('\0').to_owned();
         sections.push(Section {
            name,
            size: u32_at(bytes, at + 8)?,
            rva: u32_at(bytes, at + 12)?,
            raw_n: u32_at(bytes, at + 16)?,
            raw: u32_at(bytes, at + 20)?,
         });
      }
      let mut image = Self { bytes, sections, functions: Vec::new(), image_base, loaded };
      // The exception directory, entry 3, is the function table.
      let directory = optional + 112 + 8 * 3;
      let (rva, size) = (u32_at(bytes, directory)?, u32_at(bytes, directory + 4)?);
      if let Some(table) = image.slice(rva, size) {
         let mut functions: Vec<Function> = table
            .chunks_exact(12)
            .map(|entry| Function {
               start: u32::from_le_bytes(entry[0..4].try_into().unwrap()),
               end:   u32::from_le_bytes(entry[4..8].try_into().unwrap()),
            })
            .filter(|function| function.start < function.end)
            .collect();
         functions.sort_unstable();
         functions.dedup_by_key(|function| function.start);
         image.functions = functions;
      }
      Ok(image)
   }

   #[must_use]
   pub fn section(&self, name: &str) -> Option<&Section> {
      self.sections.iter().find(|section| section.name == name)
   }

   /// The file's bytes for `size` bytes from `rva`.
   #[must_use]
   pub fn slice(&self, rva: u32, size: u32) -> Option<&'a [u8]> {
      let section = self
         .sections
         .iter()
         .find(|section| rva >= section.rva && rva - section.rva < section.raw_n.max(section.size))?;
      let start = if self.loaded { rva } else { section.raw + (rva - section.rva) } as usize;
      self.bytes.get(start..start + size as usize)
   }

   /// A section's bytes as they are in the file, and the RVA they start at.
   #[must_use]
   pub fn section_bytes(&self, name: &str) -> Option<(u32, &'a [u8])> {
      let section = self.section(name)?;
      let (start, len) = if self.loaded { (section.rva, section.size) } else { (section.raw, section.raw_n) };
      let (start, len) = (start as usize, len as usize);
      Some((section.rva, self.bytes.get(start..start + len)?))
   }

   /// The function `rva` is in, from the function table. Code the table doesn't
   /// cover, like a function's split-off cold part, answers its own entry.
   #[must_use]
   pub fn function_at(&self, rva: u32) -> Option<Function> {
      let at = self.functions.partition_point(|function| function.start <= rva);
      let function = *self.functions.get(at.checked_sub(1)?)?;
      (rva < function.end).then_some(function)
   }

   /// Every RVA in `.rdata` where `needle` starts.
   #[must_use]
   pub fn find_data(&self, needle: &[u8]) -> Vec<u32> {
      let Some((base, data)) = self.section_bytes(".rdata") else { return Vec::new() };
      find_all(data, needle).into_iter().map(|at| base + at as u32).collect()
   }
}

/// Every index in `haystack` where `needle` starts.
#[must_use]
pub fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
   let Some(&first) = needle.first() else { return Vec::new() };
   let mut found = Vec::new();
   let mut from = 0;
   while let Some(at) = memchr(first, &haystack[from..]) {
      let at = from + at;
      if haystack[at..].starts_with(needle) {
         found.push(at);
      }
      from = at + 1;
   }
   found
}

fn memchr(byte: u8, bytes: &[u8]) -> Option<usize> {
   bytes.iter().position(|&b| b == byte)
}

/// An instruction that loads an address relative to itself, like
/// `lea rcx, [rip + text]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
   /// Where the instruction starts.
   pub at:     u32,
   /// The address it loads.
   pub target: u32,
}

/// Every `lea r64, [rip + disp32]` in `code` (which starts at `base`) whose
/// target falls in `targets`. Rust code loads the address of a text this way
/// before using it.
#[must_use]
pub fn rip_leas(base: u32, code: &[u8], targets: &Range<u32>) -> Vec<Reference> {
   let mut found = Vec::new();
   // REX.W (48, 4C), 8D, a ModRM with mod 00 and r/m 101, then disp32.
   let mut at = 0;
   while at + 7 <= code.len() {
      let rex = code[at];
      if (rex == 0x48 || rex == 0x4c) && code[at + 1] == 0x8d && code[at + 2] & 0xc7 == 0x05 {
         let disp = i32::from_le_bytes(code[at + 3..at + 7].try_into().unwrap());
         let next = i64::from(base) + at as i64 + 7;
         let target = next + i64::from(disp);
         if let Ok(target) = u32::try_from(target) {
            if targets.contains(&target) {
               found.push(Reference { at: base + at as u32, target });
            }
         }
      }
      at += 1;
   }
   found
}

/// An index of every `rip`-relative `lea` into `.rdata`, by target.
pub struct References {
   /// Sorted by target.
   by_target: Vec<Reference>,
}

impl References {
   /// Scans all of `.text`. A few seconds for Discord's 280 MB of code.
   #[must_use]
   pub fn build(image: &Image<'_>) -> Self {
      let (Some((code_base, code)), Some(data)) = (image.section_bytes(".text"), image.section(".rdata")) else {
         return Self { by_target: Vec::new() };
      };
      let range = data.rva..data.rva + data.size;
      let mut by_target = rip_leas(code_base, code, &range);
      by_target.sort_unstable_by_key(|reference| (reference.target, reference.at));
      Self { by_target }
   }

   /// The instructions that load exactly `target`.
   #[must_use]
   pub fn to(&self, target: u32) -> &[Reference] {
      let start = self.by_target.partition_point(|reference| reference.target < target);
      let end = self.by_target.partition_point(|reference| reference.target <= target);
      &self.by_target[start..end]
   }

   #[must_use]
   pub fn len(&self) -> usize {
      self.by_target.len()
   }

   #[must_use]
   pub fn is_empty(&self) -> bool {
      self.by_target.is_empty()
   }
}

/// The functions whose code loads the text `needle`, each with where it does.
#[must_use]
pub fn users_of(image: &Image<'_>, references: &References, needle: &[u8]) -> Vec<(Function, u32)> {
   let mut users: Vec<(Function, u32)> = image
      .find_data(needle)
      .into_iter()
      .flat_map(|text| references.to(text).iter().copied())
      .filter_map(|reference| Some((image.function_at(reference.at)?, reference.at)))
      .collect();
   users.sort_unstable();
   users.dedup_by_key(|(function, _)| function.start);
   users
}

/// The one function whose code loads the text `needle`, or `None` when there
/// are none or several. Reads the code once, without keeping an index.
#[must_use]
pub fn only_user_of(image: &Image<'_>, needle: &[u8]) -> Option<Function> {
   let (base, code) = image.section_bytes(".text")?;
   let mut found = None;
   for text in image.find_data(needle) {
      for reference in rip_leas(base, code, &(text..text + 1)) {
         let function = image.function_at(reference.at)?;
         if found.is_some_and(|other| other != function) {
            return None;
         }
         found = Some(function);
      }
   }
   found
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_a_rip_relative_lea() {
      // At 0x1000: lea rcx, [rip + 0x10] -> 0x1017.
      let code = [0x90, 0x48, 0x8d, 0x0d, 0x10, 0, 0, 0, 0x90];
      let found = rip_leas(0x1000, &code, &(0x1000..0x2000));
      assert_eq!(found, [Reference { at: 0x1001, target: 0x1018 }]);
      // r8 through r15 use REX 4C.
      let code = [0x4c, 0x8d, 0x05, 0xf0, 0xff, 0xff, 0xff];
      assert_eq!(rip_leas(0x1000, &code, &(0..0x2000))[0].target, 0x1007 - 0x10);
   }

   #[test]
   fn finds_every_copy_of_a_text() {
      assert_eq!(find_all(b"abcabcab", b"abc"), [0, 3]);
      assert!(find_all(b"abc", b"").is_empty());
   }
}
