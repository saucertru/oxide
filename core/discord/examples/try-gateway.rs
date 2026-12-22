//! `try-gateway <Discord.exe>` loads Discord without starting it, hooks its
//! gateway function, and calls it with messages it turns down right away. What
//! it answers must be the same with the hook as without.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
   use std::{
      ffi::c_void,
      os::windows::ffi::OsStrExt,
      sync::Mutex,
   };

   use windows_sys::Win32::System::LibraryLoader::{
      DONT_RESOLVE_DLL_REFERENCES,
      LoadLibraryExW,
   };

   type Handle = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void, *const c_void, *const c_void, usize, usize) -> *mut c_void;

   static HEARD: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

   let path = std::env::args_os().nth(1).expect("usage: try-gateway <Discord.exe>");
   let wide: Vec<u16> = path.encode_wide().chain([0]).collect();
   // SAFETY: only maps the file; none of its code runs.
   let base = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), DONT_RESOLVE_DLL_REFERENCES) }.cast::<u8>();
   assert!(!base.is_null(), "{}", std::io::Error::last_os_error());
   // SAFETY: Windows mapped the headers, then as much as they say.
   let image = unsafe {
      let size = ox_scan::Image::loaded_size(std::slice::from_raw_parts(base, 0x1000)).unwrap();
      ox_scan::Image::loaded(std::slice::from_raw_parts(base, size)).unwrap()
   };
   let place = ox_discord::places::gateway_message(&image).expect("the place is there");
   println!("loaded at {base:?}, gateway_message at {:#x}", place.start);
   // SAFETY: a function's start in the mapped program.
   let target = unsafe { base.add(place.start as usize) }.cast::<c_void>();
   // SAFETY: the signature `ox_discord::gateway` relies on.
   let call: Handle = unsafe { std::mem::transmute(target) };

   // A session that speaks Erlang's format, where a message that doesn't start
   // with 0x83 is an error before anything else is looked at.
   let mut session = vec![0_u64; 0x200];
   let flags = session.as_mut_ptr().cast::<u8>();
   // SAFETY: within the session.
   unsafe { *flags.add(0x1b2) = 1 };
   let meta = [0_u64; 8];
   let try_all = |session: &mut Vec<u64>| -> Vec<Vec<u8>> {
      let borrowed = b"borrowed".to_vec();
      let owned = b"owned!".to_vec();
      let vec = [owned.capacity(), owned.as_ptr() as usize, owned.len()];
      [[borrowed.as_ptr() as usize, borrowed.len()], [0, vec.as_ptr() as usize]]
         .iter()
         .map(|message| {
            let mut out = [0_u64; 64];
            // SAFETY: laid out as Discord's own callers do.
            unsafe { call(out.as_mut_ptr().cast(), session.as_mut_ptr().cast(), message.as_ptr().cast(), meta.as_ptr().cast(), 0, 0) };
            // The error's kind and what it is about.
            out[0].to_le_bytes().into_iter().chain(out[1].to_le_bytes()[..2].iter().copied()).collect()
         })
         .collect()
   };
   let before = try_all(&mut session);
   println!("without the hook: {before:02x?}");
   // SAFETY: the place it is for, and Discord isn't running.
   unsafe { ox_discord::gateway::listen(target, (place.end - place.start) as usize, Box::new(|message| {
         HEARD.lock().unwrap().push(message.to_vec());
         None
      })) }.unwrap();
   let after = try_all(&mut session);
   println!("with the hook:    {after:02x?}");
   assert_eq!(before, after);
   assert_eq!(*HEARD.lock().unwrap(), [b"borrowed".to_vec(), b"owned!".to_vec()]);
   println!("heard both messages, and Discord answered the same");
}
