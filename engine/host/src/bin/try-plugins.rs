//! `try-plugins <folder>`: starts every plugin in a folder, and says which ones run on Oxide's engine
//! and which missing functions they reached for. With `--all`, everything that needs a hook in
//! Discord is said to be there.

use std::collections::BTreeMap;

struct Pretend(bool);

impl oxide_host::Discord for Pretend {
    fn has(&self, _part: &str) -> bool {
        self.0
    }
    fn log(&self, _plugin: &str, _level: &str, _text: &str) {}
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.iter().find(|arg| !arg.starts_with("--")).expect("usage: try-plugins <folder of .wasm plugins> [--all]");
    let host = oxide_host::Host::new(Pretend(args.iter().any(|arg| arg == "--all")), None).expect("starting the engine");
    let mut wanted: BTreeMap<String, usize> = BTreeMap::new();
    let (mut started, mut total) = (0, 0);
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("reading the folder").flatten().map(|entry| entry.path()).collect();
    files.sort();
    for path in files.iter().filter(|path| path.extension().is_some_and(|ext| ext == "wasm")) {
        total += 1;
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let result = std::fs::read(path).map_err(Into::into).and_then(|bytes| host.start(&name, &bytes));
        let missed = host.missed(&name);
        match result {
            Ok(()) => {
                started += 1;
                println!("ok    {name:<28} {}", missed.join(" "));
            }
            Err(err) => println!("FAIL  {name:<28} {} (reached for {missed:?})", err.to_string().lines().next().unwrap_or_default()),
        }
        for name in missed {
            *wanted.entry(name).or_default() += 1;
        }
    }
    println!("\n{started} of {total} plugins start.\nMost wanted missing functions:");
    let mut wanted: Vec<_> = wanted.into_iter().collect();
    wanted.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (name, count) in wanted.iter().take(25) {
        println!("{count:>4}  {name}");
    }
}
