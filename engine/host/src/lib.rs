//! Runs Sunbird-format plugins: a WebAssembly component, with a JSON manifest in a
//! `sunbird:manifest` section, that imports what it may use from Rustcordia.

mod core;
mod missing;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, PoisonError},
};

use wasmtime::{
    Config, Engine, Store,
    component::{Component, Linker, ResourceDynamic, ResourceType, Val, types::ComponentItem},
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// The plugin interface version this engine speaks.
pub const INTERFACE: &str = "sunbird:plugin@0.1.0";

/// What the plugin says about itself.
#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub description: String,
    pub version: String,
    pub author: String,
}

/// What a plugin can see of Rustcordia. One per plugin.
pub struct State {
    pub name: String,
    pub storage: BTreeMap<String, String>,
    pub settings: core::Settings,
    /// Missing functions the plugin called, for working out what to build next.
    pub missed: Arc<Mutex<BTreeSet<String>>>,
    pub log: Vec<String>,
}

pub struct Runner {
    engine: Engine,
}

pub struct Plugin {
    pub name: String,
    pub manifest: Manifest,
    store: Store<State>,
    instance: wasmtime::component::Instance,
    component: Component,
}

impl Runner {
    pub fn new() -> Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model_async(true).concurrency_support(true).max_wasm_stack(256 << 10);
        Ok(Self { engine: Engine::new(&config)? })
    }

    pub fn load(&self, name: &str, bytes: &[u8]) -> Result<Plugin> {
        let manifest = manifest(bytes).ok_or("not a plugin: it has no manifest")?;
        let component = Component::new(&self.engine, bytes)?;
        let mut linker = Linker::<State>::new(&self.engine);
        core::link(&mut linker)?;
        let missed = Arc::new(Mutex::new(BTreeSet::new()));
        stand_in(&mut linker, &self.engine, &component, &missed)?;
        let mut store = Store::new(&self.engine, State {
            name: name.to_owned(),
            storage: BTreeMap::new(),
            settings: core::Settings::default(),
            missed,
            log: Vec::new(),
        });
        let instance = futures::executor::block_on(linker.instantiate_async(&mut store, &component))?;
        Ok(Plugin { name: name.to_owned(), manifest, store, instance, component })
    }
}

impl Plugin {
    /// Starts the plugin, the way turning it on does.
    pub fn init(&mut self) -> Result<()> {
        let func = self.export("lifecycle", "init").ok_or("the plugin has no init")?;
        let mut out = [Val::Bool(false)];
        futures::executor::block_on(func.call_async(&mut self.store, &[], &mut out))?;
        match out {
            [Val::Result(Ok(_))] => Ok(()),
            [Val::Result(Err(Some(why)))] => match *why {
                Val::String(why) => Err(why.into()),
                other => Err(format!("{other:?}").into()),
            },
            other => Err(format!("init answered {other:?}").into()),
        }
    }

    fn export(&mut self, interface: &str, func: &str) -> Option<wasmtime::component::Func> {
        let interface = self.component.get_export_index(None, &format!("sunbird:plugin/{interface}@0.1.0"))?;
        let func = self.component.get_export_index(Some(&interface), func)?;
        self.instance.get_func(&mut self.store, func)
    }

    pub fn state(&self) -> &State {
        self.store.data()
    }

    pub fn missed(&self) -> Vec<String> {
        lock(&self.store.data().missed).iter().cloned().collect()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fills in every import Rustcordia doesn't provide yet with an honest "not here".
fn stand_in(linker: &mut Linker<State>, engine: &Engine, component: &Component, missed: &Arc<Mutex<BTreeSet<String>>>) -> Result<()> {
    // One interface can name another's object type, and both must be the same type.
    let mut objects: Vec<(ResourceType, u32)> = Vec::new();
    let mut ours: Vec<u32> = Vec::new();
    for (interface, item) in component.component_type().imports(engine) {
        let ComponentItem::ComponentInstance(instance) = item.ty else { continue };
        let mut place = linker.instance(interface)?;
        for (name, item) in instance.exports(engine) {
            let ComponentItem::Resource(ty) = item.ty else { continue };
            let id = match objects.iter().find(|(seen, _)| *seen == ty) {
                Some(&(_, id)) => id,
                None => {
                    let id = objects.len() as u32 + 1000;
                    objects.push((ty, id));
                    id
                }
            };
            // An object type Rustcordia already defines stays its own.
            if place.resource(name, ResourceType::host_dynamic(id), |_, _| Ok(())).is_ok() {
                ours.push(id);
            }
        }
    }
    let ours = Arc::new(ours);
    for (interface, item) in component.component_type().imports(engine) {
        let ComponentItem::ComponentInstance(instance) = item.ty else { continue };
        let short = interface.trim_start_matches("sunbird:plugin/").trim_end_matches("@0.1.0").to_owned();
        let mut place = linker.instance(interface)?;
        for (name, item) in instance.exports(engine) {
            let ComponentItem::ComponentFunc(func) = item.ty else { continue };
            let full = format!("{short}.{name}");
            let (missed, ours, wanted) = (missed.clone(), ours.clone(), full.clone());
            let answer = move |mut store: Option<wasmtime::StoreContextMut<'_, State>>, ty: wasmtime::component::types::ComponentFunc, out: &mut [Val]| -> wasmtime::Result<()> {
                lock(&missed).insert(wanted.clone());
                let mut next = 0;
                let mut mint = |object: &ResourceType| -> Option<Val> {
                    let id = *ours.iter().find(|&&id| ResourceType::host_dynamic(id) == *object)?;
                    let store = store.as_mut()?;
                    next += 1;
                    ResourceDynamic::new_own(next, id).try_into_resource_any(&mut *store).ok().map(Val::Resource)
                };
                for (slot, result) in out.iter_mut().zip(ty.results()) {
                    *slot = missing::answer(&result, &mut mint).ok_or_else(|| wasmtime::format_err!("{wanted} isn't in Rustcordia yet"))?;
                }
                Ok(())
            };
            // Our real functions are already there, and a second definition is refused.
            let _ = if func.async_() {
                place.func_new_concurrent(name, move |_, ty, _, out| {
                    let done = answer(None, ty, out);
                    Box::pin(async move { done })
                })
            } else {
                place.func_new(name, move |store, ty, _, out| answer(Some(store), ty, out))
            };
        }
    }
    Ok(())
}

/// The JSON a plugin carries in its `sunbird:manifest` section.
pub fn manifest(bytes: &[u8]) -> Option<Manifest> {
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let Ok(wasmparser::Payload::CustomSection(section)) = payload
            && section.name() == "sunbird:manifest"
        {
            let json: serde_json::Value = serde_json::from_slice(section.data()).ok()?;
            let text = |key: &str| json[key].as_str().unwrap_or_default().to_owned();
            return Some(Manifest { description: text("description"), version: text("version"), author: text("author") });
        }
    }
    None
}
