//! `interface <folder>`: the plugin interface as the compiled plugins in a folder show it: every
//! function they import or export, its types, and how many plugins have it.

use std::collections::BTreeMap;

use wasmtime::{Engine, component::{Component, types::{ComponentItem, Type}}};

fn show(ty: &Type) -> String {
    let all = |types: Vec<Type>| types.iter().map(show).collect::<Vec<_>>().join(", ");
    match ty {
        Type::List(list) => format!("list<{}>", show(&list.ty())),
        Type::Option(option) => format!("option<{}>", show(&option.ty())),
        Type::Tuple(tuple) => format!("({})", all(tuple.types().collect())),
        Type::Enum(cases) => format!("enum{{{}}}", cases.names().collect::<Vec<_>>().join("|")),
        Type::Flags(flags) => format!("flags{{{}}}", flags.names().collect::<Vec<_>>().join("|")),
        Type::Record(record) => format!("{{{}}}", record.fields().map(|field| format!("{}: {}", field.name, show(&field.ty))).collect::<Vec<_>>().join(", ")),
        Type::Variant(variant) => format!("[{}]", variant.cases().map(|case| case.ty.map_or(case.name.to_owned(), |ty| format!("{}({})", case.name, show(&ty)))).collect::<Vec<_>>().join("|")),
        Type::Result(result) => format!("result<{}, {}>", result.ok().map_or("_".into(), |ty| show(&ty)), result.err().map_or("_".into(), |ty| show(&ty))),
        Type::Own(_) => "own".into(),
        Type::Borrow(_) => "borrow".into(),
        other => format!("{other:?}").to_lowercase(),
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: interface <folder of .wasm plugins>");
    let mut config = wasmtime::Config::new();
    config.wasm_component_model_async(true).concurrency_support(true).max_wasm_stack(256 << 10);
    let engine = Engine::new(&config).expect("starting the engine");
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("reading the folder").flatten() {
        if entry.path().extension().is_none_or(|ext| ext != "wasm") { continue }
        let Ok(component) = Component::from_file(&engine, entry.path()) else { continue };
        let ty = component.component_type();
        for (way, name, item) in ty.imports(&engine).map(|(name, item)| ("import", name, item.ty)).chain(ty.exports(&engine).map(|(name, item)| ("export", name, item.ty))) {
            let ComponentItem::ComponentInstance(instance) = item else { continue };
            for (func, item) in instance.exports(&engine) {
                let ComponentItem::ComponentFunc(ty) = item.ty else { continue };
                let params = ty.params().map(|(name, ty)| format!("{name}: {}", show(&ty))).collect::<Vec<_>>().join(", ");
                let results = ty.results().map(|ty| show(&ty)).collect::<Vec<_>>().join(", ");
                let line = format!("{way} {}.{func}: {}({params}) -> {results}", name.trim_start_matches("sunbird:plugin/").trim_end_matches("@0.1.0"), if ty.async_() { "async " } else { "" });
                *seen.entry(line).or_default() += 1;
            }
        }
    }
    for (line, count) in seen {
        println!("{count:>3} {line}");
    }
}
