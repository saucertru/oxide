//! `oxscan Discord.exe info` prints the program's layout.
//! `oxscan Discord.exe who <text>...` lists the functions that use each text.
//! `oxscan Discord.exe hookable` tries moving the start of every function, as a
//! hook would, and says how many can be hooked.

use std::time::Instant;

use ox_scan::{
   Image,
   References,
   users_of,
};

fn main() {
   let args: Vec<String> = std::env::args().skip(1).collect();
   let [path, command, rest @ ..] = &args[..] else {
      eprintln!("usage: oxscan <Discord.exe> info | who <text>... | hookable");
      std::process::exit(2);
   };
   let bytes = std::fs::read(path).unwrap_or_else(|err| panic!("{path}: {err}"));
   let image = Image::parse(&bytes).unwrap_or_else(|err| panic!("{path}: {err:?}"));
   match command.as_str() {
      "info" => {
         println!("image base {:#x}", image.image_base);
         for section in &image.sections {
            println!("{:<8} rva {:#010x} {:>9} KiB", section.name, section.rva, section.size / 1024);
         }
         println!("{} functions", image.functions.len());
         let started = Instant::now();
         let references = References::build(&image);
         println!("{} text references, indexed in {:.1?}", references.len(), started.elapsed());
      },
      "who" => {
         let references = References::build(&image);
         for text in rest {
            let users = users_of(&image, &references, text.as_bytes());
            println!("{text}: {} function(s)", users.len());
            for (function, at) in users.iter().take(20) {
               println!("   {:#010x}..{:#010x}  used at {at:#010x}", function.start, function.end);
            }
         }
      },
      "hookable" => {
         let mut results = std::collections::BTreeMap::<String, usize>::new();
         for function in &image.functions {
            let start = image.image_base + u64::from(function.start);
            let code = image.slice(function.start, function.end - function.start).unwrap_or_default();
            // A block just before the program is where a hook would put it.
            let result = ox_hook::plan(code, start, true).and_then(|plan| plan.moved_to(image.image_base - 0x10000));
            *results.entry(result.map_or_else(|err| err.to_string(), |_| "can be hooked".into())).or_default() += 1;
         }
         for (result, count) in results {
            println!("{count:>9} {result}");
         }
      },
      other => {
         eprintln!("unknown command {other}");
         std::process::exit(2);
      },
   }
}
