//! Our plugin engine, inside Discord.
//!
//! Until all of `phoenix.dll` is replaced, it offers us each plugin it starts.
//! We take those that need nothing but what our own hooks do, and start them
//! asleep. Once our gateway hook has heard Discord, which shows that it works, they
//! wake up, always between two messages, and from then on `phoenix.dll` leaves
//! them out. One of ours that stops goes back to `phoenix.dll` by itself.

use std::{
   collections::BTreeSet,
   fs::OpenOptions,
   io::Write,
   panic::catch_unwind,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Mutex,
      MutexGuard,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering::SeqCst,
      },
      mpsc::{
         Sender,
         channel,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use ox_discord::{
   frame,
   gateway,
};
use oxide_host::{
   Change,
   Discord,
   Host,
   Status,
};
use serde_json::Value;

use crate::log;

/// How long signing in waits for plugins that are still starting, the longest
/// anything here holds Discord up.
const PATIENCE: Duration = Duration::from_secs(3);

/// The parts of the plugin interface our hooks do so far.
const HERE: [&str; 9] = [
   "gateway.subscribe",
   "rewrite.apply",
   "rewrite.destination-for",
   "rewrite.enqueue",
   "rewrite.enqueue-for",
   "rewrite.enqueue-update",
   "rewrite.intercept",
   "rewrite.set-content",
   "rewrite.set-raw-json",
];

fn here(part: &str) -> bool {
   HERE.contains(&part) || part.starts_with("gateway.[method]payload.")
}

/// Discord, as far as our hooks reach.
struct Inside {
   log: PathBuf,
}

impl Discord for Inside {
   fn has(&self, part: &str) -> bool {
      here(part)
   }

   fn deliver(&self, event: &str, json: &str) -> bool {
      gateway::deliver(event, json)
   }

   /// Not in the core log, which has nothing of anyone's messages in it.
   fn log(&self, plugin: &str, level: &str, text: &str) {
      if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.log) {
         let _ = writeln!(file, "[{plugin}] {level}: {text}");
      }
   }
}

enum Task {
   Start { name: String, bytes: Vec<u8>, settings: Value, storage: PathBuf },
   Set { name: String, key: String, value: Value },
   Stop { name: String },
}

struct Plugins {
   host:  Host,
   dir:   PathBuf,
   tasks: Sender<Task>,
   /// How many starts aren't done yet.
   busy:  AtomicUsize,
   /// Those that run but are still asleep, and those that are ours by now.
   ready: Mutex<BTreeSet<String>>,
   awake: Mutex<BTreeSet<String>>,
}

static PLUGINS: OnceLock<Plugins> = OnceLock::new();

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
   mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts the engine, in Oxide's folder `home`.
pub fn start(home: &Path) {
   let engine = home.join("engine");
   let host = Host::new(Inside { log: home.join("logs").join("plugins.log") }, Some(engine.join("plugins")));
   let mut host = match host {
      Ok(host) => host,
      Err(err) => return log(&format!("our engine didn't start: {err}")),
   };
   host.keep_compiled(&engine.join("compiled"));
   let (tasks, inbox) = channel();
   let plugins = Plugins { host, dir: engine.join("plugins"), tasks, busy: 0.into(), ready: Mutex::default(), awake: Mutex::default() };
   if PLUGINS.set(plugins).is_err() {
      return;
   }
   // One at a time and in order, so turning one off and on again ends as on.
   let started = std::thread::Builder::new().name("oxide-plugins".into()).spawn(move || {
      let Some(plugins) = PLUGINS.get() else { return };
      for task in inbox {
         plugins.run(task);
      }
   });
   if let Err(err) = started {
      log(&format!("couldn't start the plugins thread: {err}"));
   }
}

impl Plugins {
   fn run(&self, task: Task) {
      match task {
         Task::Start { name, bytes, settings, storage } => {
            self.forget(&name);
            let dir = self.dir.join(&name);
            // `phoenix.dll` keeps the settings, so its copy counts. What a plugin
            // saved comes over once.
            let saved = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("settings.json"), settings.to_string()));
            if let Err(err) = saved {
               log(&format!("{name}: its settings weren't written: {err}"));
            }
            let own = dir.join("storage.json");
            if !own.exists() && storage.is_file() {
               let _ = std::fs::copy(&storage, &own);
            }
            let began = Instant::now();
            match self.host.start_asleep(&name, &bytes) {
               Ok(()) => {
                  log(&format!("{name} started on our engine in {:.0?}", began.elapsed()));
                  lock(&self.ready).insert(name);
               },
               Err(err) => {
                  log(&format!("{name} didn't start on our engine: {err}"));
                  self.host.stop(&name);
               },
            }
            self.busy.fetch_sub(1, SeqCst);
         },
         Task::Set { name, key, value } => self.host.set(&name, &key, &value),
         Task::Stop { name } => {
            self.forget(&name);
            self.host.stop(&name);
         },
      }
   }

   fn forget(&self, name: &str) {
      lock(&self.ready).remove(name);
      lock(&self.awake).remove(name);
   }

   /// Wakes the plugins that have started since the last message.
   fn wake(&self) {
      let ready = std::mem::take(&mut *lock(&self.ready));
      for name in ready {
         // Asleep to `phoenix.dll` first, so that both never hear one message.
         lock(&self.awake).insert(name.clone());
         if self.host.wake(&name) {
            log(&format!("{name} runs on our engine now"));
         } else {
            lock(&self.awake).remove(&name);
         }
      }
   }

   /// What Discord gets to read instead of `message`, if a plugin changed it.
   fn message(&self, message: &[u8]) -> Option<Vec<u8>> {
      let text = frame::text(message)?;
      let event = frame::read(&text)?;
      let (name, data) = (event.t.as_deref()?, event.d?);
      if name == "READY" {
         let began = Instant::now();
         while self.busy.load(SeqCst) > 0 && began.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(5));
         }
      }
      if !lock(&self.ready).is_empty() {
         self.wake();
      }
      match self.host.gateway(name, data.get()) {
         Change::Same => None,
         Change::New(data) => frame::change(message, None, Some(&data)),
         // Discord passes over an event it doesn't know, and still counts it.
         Change::Drop => frame::change(message, Some("OXIDE_DROPPED"), Some("{}")),
      }
   }
}

/// Has the plugins hear a message, before Discord does.
pub fn message(message: &[u8]) -> Option<Vec<u8>> {
   PLUGINS.get()?.message(message)
}

/// Text or bytes that `phoenix.dll` passes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Passed {
   start: *const u8,
   len:   usize,
}

impl Passed {
   /// # Safety
   ///
   /// It is what it says until the call that passed it returns.
   unsafe fn bytes<'a>(self) -> &'a [u8] {
      if self.len == 0 {
         return &[];
      }
      // SAFETY: the caller's.
      unsafe { std::slice::from_raw_parts(self.start, self.len) }
   }

   /// # Safety
   ///
   /// As [`Passed::bytes`].
   unsafe fn text(self) -> Option<String> {
      // SAFETY: the caller's.
      std::str::from_utf8(unsafe { self.bytes() }).ok().map(str::to_owned)
   }
}

/// `phoenix.dll` starts a plugin. Answers whether ours will run it too, and take
/// over once it can.
///
/// # Safety
///
/// Everything passed must be there until this returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oxide_offer(name: Passed, bytes: Passed, settings: Passed, storage: Passed) -> bool {
   // SAFETY: the caller's.
   let (name, bytes, settings, storage) = unsafe { (name.text(), bytes.bytes(), settings.text(), storage.text()) };
   catch_unwind(|| {
      let (plugins, name) = (PLUGINS.get()?, name?);
      let uses = oxide_host::uses(bytes).ok()?;
      if !oxide_host::needs(&uses).into_iter().all(here) {
         return None;
      }
      let settings = serde_json::from_str(&settings?).ok()?;
      plugins.busy.fetch_add(1, SeqCst);
      let start = Task::Start { name, bytes: bytes.to_vec(), settings, storage: storage?.into() };
      if plugins.tasks.send(start).is_err() {
         plugins.busy.fetch_sub(1, SeqCst);
         return None;
      }
      Some(())
   })
   .is_ok_and(|taken| taken.is_some())
}

/// One of its settings was changed on the settings page. `value` is JSON.
///
/// # Safety
///
/// As [`oxide_offer`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oxide_set(name: Passed, key: Passed, value: Passed) {
   // SAFETY: the caller's.
   let passed = unsafe { (name.text(), key.text(), value.text()) };
   let _ = catch_unwind(|| {
      let (Some(plugins), (Some(name), Some(key), Some(value))) = (PLUGINS.get(), passed) else { return };
      if let Ok(value) = serde_json::from_str(&value) {
         let _ = plugins.tasks.send(Task::Set { name, key, value });
      }
   });
}

/// `phoenix.dll` stopped a plugin.
///
/// # Safety
///
/// As [`oxide_offer`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oxide_stop(name: Passed) {
   // SAFETY: the caller's.
   let name = unsafe { name.text() };
   let _ = catch_unwind(|| {
      if let (Some(plugins), Some(name)) = (PLUGINS.get(), name) {
         // It hears nothing more from here on, whenever it is really gone.
         lock(&plugins.ready).remove(&name);
         let _ = plugins.tasks.send(Task::Stop { name });
      }
   });
}

/// Whether a plugin runs on our engine now, so that `phoenix.dll` leaves it out.
///
/// # Safety
///
/// As [`oxide_offer`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oxide_runs(name: Passed) -> bool {
   // SAFETY: the caller's.
   let name = unsafe { name.text() };
   catch_unwind(|| {
      let (Some(plugins), Some(name)) = (PLUGINS.get(), name) else { return false };
      if !lock(&plugins.awake).contains(&name) {
         return false;
      }
      let runs = plugins.host.status(&name) == Some(Status::Running);
      if !runs && lock(&plugins.awake).remove(&name) {
         log(&format!("{name} stopped on our engine; phoenix.dll has it back"));
      }
      runs
   })
   .unwrap_or(false)
}
