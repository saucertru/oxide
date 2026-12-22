//! One running plugin. It has a thread to itself: whatever it does, only it waits.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc,
    },
    task::Poll,
    time::Duration,
};

use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
    stream::FuturesUnordered,
};
use serde_json::Value;
use wasmtime::{
    Engine, Store, UpdateDeadline,
    component::{Accessor, Component, Instance, Linker, ResourceDynamic, ResourceType, Val, types::{ComponentItem, Type}},
};

use crate::{
    Error, Files, Manifest, Result, Shared, State, api,
    asked::Asked,
    core, lock, manifest, missing,
    things::{NAMES, Thing, Things, give, settle, type_id},
};

/// How often a running plugin is looked at.
pub const TICK: Duration = Duration::from_millis(50);
/// How many ticks in a row a plugin may keep its thread busy before it is stopped: 10 seconds.
const MOST_TICKS: u32 = 200;
const MOST_MEMORY: usize = 256 << 20;

pub enum Arg {
    Val(Val),
    /// An object, by the name of its type.
    Thing(&'static str, Thing),
}

type Answer = std::result::Result<Option<Val>, String>;

pub enum Job {
    Call { interface: &'static str, func: &'static str, args: Vec<Arg>, reply: Option<mpsc::Sender<Answer>> },
    /// Something to do with its settings or data, between calls.
    With(Box<dyn FnOnce(&mut State) + Send>),
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Starting,
    Running,
    /// Turned off, or stopped with why.
    Stopped(Option<String>),
}

pub struct Plugin {
    pub name: String,
    pub manifest: Manifest,
    pub asked: Asked,
    pub missed: Arc<Mutex<BTreeSet<String>>>,
    /// Whether it hears anything from Discord yet.
    pub awake: AtomicBool,
    jobs: UnboundedSender<Job>,
    status: Arc<Mutex<Status>>,
    /// The handlers it has, by the name of their interface.
    exports: Vec<String>,
}

impl Plugin {
    pub fn has_export(&self, interface: &str) -> bool {
        self.exports.iter().any(|name| name == interface)
    }

    /// Starts a plugin. The answer says how its own start went, once it is done.
    pub fn start(engine: &Engine, shared: Arc<Shared>, name: &str, bytes: &[u8], files: Files, component: Component) -> Result<(Self, mpsc::Receiver<Answer>)> {
        let manifest = manifest(bytes).ok_or("not a plugin: it has no manifest")?;
        let exports = component.component_type().exports(engine).map(|(name, _)| name.trim_start_matches("sunbird:plugin/").trim_end_matches("@0.1.0").to_owned()).collect();
        let (jobs, inbox) = unbounded();
        let (asked, missed) = (Asked::default(), Arc::new(Mutex::new(BTreeSet::new())));
        let busy = Arc::new(AtomicU32::new(0));

        let mut linker = Linker::<State>::new(engine);
        // Interfaces can share an object type, so the types come first.
        objects(&mut linker, engine, &component)?;
        api::link(&mut linker)?;
        core::link(&mut linker)?;
        stand_in(&mut linker, engine, &component)?;

        let storage: BTreeMap<String, String> = match files.read("storage.json") {
            Value::Object(all) => all.into_iter().map(|(key, value)| (key, value.to_string())).collect(),
            _ => BTreeMap::new(),
        };
        let settings = core::Settings::load(&files.read("settings.json"));
        let mut store = Store::new(engine, State {
            name: name.to_owned(),
            things: Things::default(),
            storage,
            settings,
            files,
            asked: asked.clone(),
            shared: shared.clone(),
            missed: missed.clone(),
            jobs: jobs.clone(),
            limits: wasmtime::StoreLimitsBuilder::new().memory_size(MOST_MEMORY).build(),
            busy: busy.clone(),
        });
        store.limiter(|state| &mut state.limits);
        store.set_epoch_deadline(1);
        store.epoch_deadline_callback(|store| {
            let ticks = store.data().busy.fetch_add(1, Relaxed);
            if ticks >= MOST_TICKS { Err(wasmtime::format_err!("it was busy for over 10 seconds")) } else { Ok(UpdateDeadline::Continue(1)) }
        });

        let status = Arc::new(Mutex::new(Status::Starting));
        let (reply, started) = mpsc::channel();
        let _ = jobs.unbounded_send(Job::Call { interface: "lifecycle", func: "init", args: Vec::new(), reply: Some(reply) });
        let thread = std::thread::Builder::new().name(format!("oxide {name}"));
        thread.spawn({
            let (asked, status, name) = (asked.clone(), status.clone(), name.to_owned());
            move || {
                let end = futures::executor::block_on(rested(&busy, live(store, linker, component, inbox, &status)));
                asked.lock().clear();
                let why = end.err().map(|err| err.to_string().lines().next().unwrap_or_default().to_owned());
                if let Some(why) = &why {
                    shared.discord.log(&name, "error", &format!("stopped: {why}"));
                }
                *lock(&status) = Status::Stopped(why);
            }
        })?;
        Ok((Self { name: name.to_owned(), manifest, asked, missed, awake: AtomicBool::new(true), jobs, status, exports }, started))
    }

    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    pub fn stop(&self) {
        let _ = self.jobs.unbounded_send(Job::Stop);
    }

    pub fn with(&self, run: impl FnOnce(&mut State) + Send + 'static) {
        let _ = self.jobs.unbounded_send(Job::With(Box::new(run)));
    }

    /// Calls the plugin without waiting for it.
    pub fn tell(&self, interface: &'static str, func: &'static str, args: Vec<Arg>) {
        let _ = self.jobs.unbounded_send(Job::Call { interface, func, args, reply: None });
    }

    /// Calls the plugin and waits for its answer, at most `longest`.
    pub fn ask(&self, interface: &'static str, func: &'static str, args: Vec<Arg>, longest: Duration) -> Option<Val> {
        let (reply, answer) = mpsc::channel();
        self.jobs.unbounded_send(Job::Call { interface, func, args, reply: Some(reply) }).ok()?;
        answer.recv_timeout(longest).ok()?.ok()?
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Runs `work`, noting each time it takes a break.
async fn rested<T>(busy: &AtomicU32, work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    std::future::poll_fn(|task| {
        busy.store(0, Relaxed);
        work.as_mut().poll(task)
    }).await
}

/// The plugin's whole life: makes it, then does the jobs that come in, each beside those that are
/// still waiting for something.
async fn live(mut store: Store<State>, linker: Linker<State>, component: Component, mut inbox: UnboundedReceiver<Job>, status: &Mutex<Status>) -> Result<()> {
    let instance = linker.instantiate_async(&mut store, &component).await?;
    store.run_concurrent(async |accessor: &Accessor<State>| -> Result<()> {
        let mut running = FuturesUnordered::new();
        loop {
            let job = futures::select_biased! {
                done = running.select_next_some() => {
                    let done: Result<()> = done;
                    done?;
                    continue;
                }
                job = inbox.next() => job,
            };
            match job {
                None | Some(Job::Stop) => return Ok(()),
                Some(Job::With(run)) => accessor.with(|mut store| run(store.data_mut())),
                Some(Job::Call { interface, func, args, reply }) => {
                    let first = func == "init";
                    let mut call = Box::pin(async move {
                        let done = call(accessor, instance, interface, func, args).await;
                        // A plugin that turned down a start is off; one that crashed can't go on.
                        let (answer, end) = match done {
                            Ok(answer) if first => match refused(&answer) {
                                Some(why) => (Err(why.clone()), Err(Error::from(why))),
                                None => {
                                    *lock(status) = Status::Running;
                                    (Ok(answer), Ok(()))
                                }
                            },
                            Ok(answer) => (Ok(answer), Ok(())),
                            Err(err) => (Err(err.to_string()), Err(err)),
                        };
                        if let Some(reply) = reply {
                            let _ = reply.send(answer);
                        }
                        end
                    });
                    // Begun right away, so that calls begin in the order they came.
                    match futures::poll!(&mut call) {
                        Poll::Ready(done) => done?,
                        Poll::Pending => running.push(call),
                    }
                }
            }
        }
    }).await?
}

fn refused(answer: &Option<Val>) -> Option<String> {
    let Some(Val::Result(Err(why))) = answer else { return None };
    Some(match why.as_deref() {
        Some(Val::String(why)) => why.clone(),
        other => format!("{other:?}"),
    })
}

async fn call(accessor: &Accessor<State>, instance: Instance, interface: &'static str, func: &'static str, args: Vec<Arg>) -> Result<Option<Val>> {
    let (func, args, count) = accessor.with(|mut store| -> Result<_> {
        let place = instance.get_export_index(&mut store, None, &format!("sunbird:plugin/{interface}@0.1.0"));
        let place = place.and_then(|place| instance.get_export_index(&mut store, Some(&place), func)).ok_or_else(|| format!("it has no {interface}.{func}"))?;
        let func = instance.get_func(&mut store, place).ok_or("that isn't a function")?;
        let args = args.into_iter().map(|arg| match arg {
            Arg::Val(value) => Ok(value),
            Arg::Thing(ty, thing) => give(&mut store, type_id(ty), thing),
        }).collect::<wasmtime::Result<Vec<Val>>>()?;
        let count = func.ty(&store).results().len();
        Ok((func, args, count))
    })?;
    let mut out = vec![Val::Bool(false); count];
    let done = func.call_concurrent(accessor, &args, &mut out).await;
    for arg in &args {
        if let Val::Resource(object) = arg {
            let _ = object.resource_drop_concurrent(accessor).await;
        }
    }
    done?;
    Ok(out.pop())
}

/// Tells the linker what every object type the plugin imports is.
fn objects(linker: &mut Linker<State>, engine: &Engine, component: &Component) -> Result<()> {
    for (interface, item) in component.component_type().imports(engine) {
        let ComponentItem::ComponentInstance(instance) = item.ty else { continue };
        let mut place = linker.instance(interface)?;
        for (name, item) in instance.exports(engine) {
            if let ComponentItem::Resource(_) = item.ty {
                place.resource(name, ResourceType::host_dynamic(type_id(name)), |mut store, number| {
                    if let Some(Thing::Held(number)) = store.data_mut().things.remove(number) {
                        store.data().let_go(number);
                    }
                    Ok(())
                })?;
            }
        }
    }
    Ok(())
}

/// Fills in every function `api` and `core` don't have. One that asks for something in Discord,
/// answering with an object to hold, is noted down for the hooks to act on, where there are any.
/// The rest say honestly that they aren't here.
fn stand_in(linker: &mut Linker<State>, engine: &Engine, component: &Component) -> Result<()> {
    for (interface, item) in component.component_type().imports(engine) {
        let ComponentItem::ComponentInstance(instance) = item.ty else { continue };
        let short = interface.trim_start_matches("sunbird:plugin/").trim_end_matches("@0.1.0").to_owned();
        let mut place = linker.instance(interface)?;
        for (name, item) in instance.exports(engine) {
            let ComponentItem::ComponentFunc(func) = item.ty else { continue };
            let part = format!("{short}.{name}");
            // Ours are already there, and a second definition is refused.
            let _ = if func.async_() {
                place.func_new_concurrent(name, move |store: &Accessor<State>, ty, _, out| {
                    let part = part.clone();
                    Box::pin(async move {
                        store.with(|mut store| lock(&store.data_mut().missed).insert(part.clone()));
                        for (slot, result) in out.iter_mut().zip(ty.results()) {
                            *slot = missing::answer(&result, &mut |_| None).ok_or_else(|| wasmtime::format_err!("{part} isn't in Oxide yet"))?;
                        }
                        Ok(())
                    })
                })
            } else {
                place.func_new(name, move |mut store, ty, args, out| {
                    let here = store.data().shared.discord.has(&part);
                    let held = |ty: &Type| matches!(ty, Type::Own(ty) if *ty == ResourceType::host_dynamic(type_id("held")));
                    let asks = ty.results().next().is_some_and(|ty| match &ty {
                        Type::Result(result) => result.ok().is_some_and(|ty| held(&ty)),
                        ty => held(ty),
                    });
                    let args = settle(&mut store, args)?;
                    if here && asks {
                        let number = store.data().asked.lock().add(&part, args);
                        store.data().shared.discord.asked(&store.data().name, &part);
                        let object = give(&mut store, type_id("held"), Thing::Held(number))?;
                        out[0] = if matches!(ty.results().next(), Some(Type::Result(_))) { Val::Result(Ok(Some(Box::new(object)))) } else { object };
                        return Ok(());
                    }
                    // A function on something held, that answers nothing but whether it worked.
                    let plain = ty.results().next().is_none_or(|ty| matches!(ty, Type::Result(result) if result.ok().is_none()));
                    if here && plain && let (Some((_, func)), Some(Val::U64(number))) = (part.split_once("[method]").and_then(|(_, rest)| rest.split_once('.')), args.first()) {
                        if let Some(ask) = store.data().asked.lock().get_mut(*number) {
                            ask.change(func, args[1..].to_vec());
                        }
                        store.data().shared.discord.asked(&store.data().name, &part);
                        if let Some(slot) = out.first_mut() {
                            *slot = Val::Result(Ok(None));
                        }
                        return Ok(());
                    }
                    lock(&store.data().missed).insert(part.clone());
                    let mut mint = |object: &ResourceType| -> Option<Val> {
                        let id = (0..NAMES.len() as u32).find(|id| ResourceType::host_dynamic(*id) == *object)?;
                        ResourceDynamic::new_own(0, id).try_into_resource_any(&mut store).ok().map(Val::Resource)
                    };
                    for (slot, result) in out.iter_mut().zip(ty.results()) {
                        *slot = missing::answer(&result, &mut mint).ok_or_else(|| wasmtime::format_err!("{part} isn't in Oxide yet"))?;
                    }
                    Ok(())
                })
            };
        }
    }
    Ok(())
}
