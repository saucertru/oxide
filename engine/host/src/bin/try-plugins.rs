//! `try-plugins <folder>`: loads and starts every plugin in a folder, and says which ones run on
//! Rustcordia's engine and which missing functions they reached for.

use std::collections::BTreeMap;

fn main() {
    let dir = std::env::args().nth(1).expect("usage: try-plugins <folder of .wasm plugins>");
    let runner = rustcordia_host::Runner::new().expect("starting the engine");
    let mut wanted: BTreeMap<String, usize> = BTreeMap::new();
    let (mut started, mut total) = (0, 0);
    let mut files: Vec<_> = std::fs::read_dir(&dir).expect("reading the folder").flatten().map(|entry| entry.path()).collect();
    files.sort();
    for path in files.iter().filter(|path| path.extension().is_some_and(|ext| ext == "wasm")) {
        total += 1;
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let result = std::fs::read(path)
            .map_err(Into::into)
            .and_then(|bytes| runner.load(&name, &bytes))
            .and_then(|mut plugin| plugin.init().map(|()| plugin.missed()).map_err(|err| format!("{err} (reached for {:?})", plugin.missed()).into()));
        match result {
            Ok(missed) => {
                started += 1;
                println!("ok    {name:<28} {} missing", missed.len());
                for name in missed {
                    *wanted.entry(name).or_default() += 1;
                }
            }
            Err(err) => println!("FAIL  {name:<28} {}", err.to_string().lines().next().unwrap_or_default()),
        }
    }
    println!("\n{started} of {total} plugins start.\nMost wanted missing functions:");
    let mut wanted: Vec<_> = wanted.into_iter().collect();
    wanted.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (name, count) in wanted.iter().take(25) {
        println!("{count:>4}  {name}");
    }
}
