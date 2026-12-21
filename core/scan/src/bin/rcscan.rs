//! `rcscan Discord.exe info` prints the program's layout.
//! `rcscan Discord.exe who <text>...` lists the functions that use each text.

use std::time::Instant;

use rc_scan::{
   Image,
   References,
   users_of,
};

fn main() {
   let args: Vec<String> = std::env::args().skip(1).collect();
   let [path, command, rest @ ..] = &args[..] else {
      eprintln!("usage: rcscan <Discord.exe> info | who <text>...");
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
      other => {
         eprintln!("unknown command {other}");
         std::process::exit(2);
      },
   }
}
