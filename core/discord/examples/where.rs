//! `where <Discord.exe>` prints where each place is in that build.

fn main() {
   let path = std::env::args().nth(1).expect("usage: where <Discord.exe>");
   let bytes = std::fs::read(&path).unwrap();
   let image = ox_scan::Image::parse(&bytes).unwrap();
   let started = std::time::Instant::now();
   println!("build {}", image.build().unwrap());
   println!("gateway_message {:x?} in {:.1?}", ox_discord::places::gateway_message(&image), started.elapsed());
}
