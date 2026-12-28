use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, VecDeque},
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering::{Relaxed, SeqCst},
        },
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use hmac::{Hmac, Mac, digest::KeyInit};
use jfc_text::t;
use md5::Md5;
use rquickjs::{
    Context, Ctx, Exception, Function, Module, Object, Persistent, Promise, Runtime, TypedArray, Value as JsValue,
    WriteOptions,
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
    prelude::Opt,
    promise::PromiseState,
    qjs,
};
use serde_json::{Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::{
    engine::{Counters, Plugin, Shared},
    heap::{Heap, Meter},
    message::{Content, Event, HostCommand, Message, PlayerCommand},
    net::redact,
    scope::{Answers, Kept, Op, Scope},
    source,
};

const FILTER_TIMEOUT: Duration = Duration::from_secs(10);
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);
const CPU_TIME_STEP: Duration = Duration::from_millis(16);

pub enum Input {
    Load {
        instance: u32,
        plugin: Arc<Plugin>,
        counters: Arc<Counters>,
    },
    Unload {
        instance: u32,
    },
    Post(Event),
    Ready,
    Progress,
    Call {
        instance: u32,
        kind: &'static str,
        id: u32,
        payload: Value,
    },
    Filter {
        name: String,
        token: u64,
        data: Value,
    },
    Settled {
        instance: u32,
        request: u32,
        result: Result<Content, String>,
    },
    Setting {
        instance: u32,
        key: String,
        value: Value,
    },
    Save {
        instance: u32,
    },
    Stop,
}

struct Instance {
    dispatch: Persistent<Function<'static>>,
    handlers: Persistent<Function<'static>>,
    context: Context,
    scope: Rc<Scope>,
}

struct FilterRun {
    id: u64,
    name: String,
    token: u64,
    data: Value,
    queue: VecDeque<(u32, u32)>,
    waiting: Option<u32>,
    deadline: Instant,
}

#[derive(Default)]
struct Clock {
    budget: Cell<Duration>,
    cpu_start: Cell<Duration>,
    deadline: Cell<Option<Instant>>,
    late: Cell<bool>,
    counters: RefCell<Option<Arc<Counters>>>,
}

#[derive(Clone)]
struct Modules {
    roots: Rc<RefCell<HashMap<String, PathBuf>>>,
    cache: Option<PathBuf>,
    clock: Rc<Clock>,
}

#[derive(Default)]
struct Outcome {
    errors: Vec<String>,
    late: u32,
    over_share: bool,
    over_total: bool,
}

pub struct Worker {
    instances: BTreeMap<u32, Instance>,
    runtime: Runtime,
    bytecode: Vec<u8>,
    shared: Arc<Shared>,
    input: Sender<Input>,
    queued: Arc<AtomicUsize>,
    heap: Rc<Heap>,
    clock: Rc<Clock>,
    modules: Modules,
    rejections: Rc<RefCell<Vec<(usize, String)>>>,
    answers: Answers,
    runs: Vec<FilterRun>,
    next_run: u64,
    progress_at: Option<Instant>,
    last_progress: Option<Instant>,
}

impl Resolver for Modules {
    fn resolve(
        &mut self,
        _: &Ctx<'_>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'_>>,
    ) -> rquickjs::Result<String> {
        if name == "jellyfin" {
            return Ok(name.into());
        }
        let fail = |message: String| rquickjs::Error::new_resolving_message(base, name, message);
        if !(name.starts_with("./") || name.starts_with("../")) {
            return Err(fail(
                "Plugins can import \"jellyfin\" and their own files, such as \"./util\"".into(),
            ));
        }
        let (id, file) = base.split_once('/').unwrap_or_default();
        let roots = self.roots.borrow();
        let root = roots
            .get(id)
            .ok_or_else(|| fail("Imports only work from plugin files".into()))?;
        source::resolve(root, file, name)
            .map(|file| format!("{id}/{file}"))
            .map_err(fail)
    }
}

impl Loader for Modules {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let started = Instant::now();
        let (id, file) = name.split_once('/').unwrap_or_default();
        let code = match self.roots.borrow().get(id) {
            Some(root) => source::read(root, file, self.cache.as_ref()),
            None => Err("Imports only work from plugin files".into()),
        };
        self.clock
            .deadline
            .set(self.clock.deadline.get().map(|deadline| deadline + started.elapsed()));
        let code = code.map_err(|message| rquickjs::Error::new_loading_message(name, message))?;
        Module::declare(ctx.clone(), name, code)
    }
}

#[cfg(windows)]
fn cpu_time() -> Duration {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentThread, GetThreadTimes},
    };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    unsafe { GetThreadTimes(GetCurrentThread(), created, exited, kernel, user) };
    let ticks = |time: &FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

#[cfg(not(windows))]
fn cpu_time() -> Duration {
    Duration::ZERO
}

fn describe(value: &JsValue) -> String {
    let text = match value.as_exception() {
        Some(error) => {
            let name = error.get("name").unwrap_or_else(|_| String::from("Error"));
            format!(
                "{name}: {}\n{}",
                error.message().unwrap_or_default(),
                error.stack().unwrap_or_default()
            )
        }
        None => {
            let json = value.ctx().json_stringify(value.clone()).ok().flatten();
            json.and_then(|json| json.to_string().ok())
                .unwrap_or_else(|| "Unknown error".into())
        }
    };
    text.trim().chars().take(4000).collect()
}

fn encode<'js>(ctx: Ctx<'js>, text: String) -> rquickjs::Result<TypedArray<'js, u8>> {
    TypedArray::new(ctx, text)
}

fn decode(bytes: TypedArray<'_, u8>) -> String {
    String::from_utf8_lossy(unsafe { bytes.as_bytes() }.unwrap_or_default()).into_owned()
}

fn random<'js>(ctx: Ctx<'js>, count: usize) -> rquickjs::Result<TypedArray<'js, u8>> {
    let mut bytes = vec![0; count.min(65536)];
    getrandom::fill(&mut bytes).map_err(|e| Exception::throw_message(&ctx, &e.to_string()))?;
    TypedArray::new(ctx, bytes)
}

fn hash<'js>(
    ctx: Ctx<'js>,
    algorithm: String,
    data: TypedArray<'js, u8>,
    key: Opt<Option<TypedArray<'js, u8>>>,
    encoding: Opt<String>,
) -> rquickjs::Result<String> {
    let data = unsafe { data.as_bytes() }.unwrap_or_default();
    let key = key.0.flatten();
    let digest = match (
        algorithm.as_str(),
        key.as_ref().map(|key| unsafe { key.as_bytes() }.unwrap_or_default()),
    ) {
        ("md5", None) => Md5::digest(data).to_vec(),
        ("sha1", None) => Sha1::digest(data).to_vec(),
        ("sha256", None) => Sha256::digest(data).to_vec(),
        ("md5", Some(key)) => sign::<Hmac<Md5>>(key, data),
        ("sha1", Some(key)) => sign::<Hmac<Sha1>>(key, data),
        ("sha256", Some(key)) => sign::<Hmac<Sha256>>(key, data),
        _ => {
            return Err(Exception::throw_message(
                &ctx,
                "The algorithm must be md5, sha1 or sha256",
            ));
        }
    };
    Ok(if encoding.0.as_deref() == Some("base64") {
        BASE64_STANDARD.encode(digest)
    } else {
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    })
}

fn sign<M: Mac + KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
    <M as KeyInit>::new_from_slice(key)
        .map(|mac| mac.chain_update(data).finalize().into_bytes().to_vec())
        .unwrap_or_default()
}

impl Worker {
    pub fn new(shared: Arc<Shared>, input: Sender<Input>, queued: Arc<AtomicUsize>) -> rquickjs::Result<Self> {
        let heap = Heap::new(shared.config.memory_limit);
        let clock = Rc::new(Clock::default());
        let rejections = Rc::new(RefCell::new(Vec::new()));
        let modules = Modules {
            roots: Rc::default(),
            cache: shared.config.cache_dir.clone(),
            clock: clock.clone(),
        };
        let runtime = Runtime::new_with_alloc(Meter(heap.clone()))?;
        runtime.set_max_stack_size(shared.config.stack_limit);
        runtime.set_loader(modules.clone(), modules.clone());

        let (watch, starved) = (clock.clone(), heap.clone());
        runtime.set_interrupt_handler(Some(Box::new(move || {
            if watch.deadline.get().is_some_and(|deadline| Instant::now() > deadline) {
                let left = watch
                    .budget
                    .get()
                    .saturating_sub(cpu_time().saturating_sub(watch.cpu_start.get()));
                if cfg!(windows) && left > CPU_TIME_STEP {
                    watch.deadline.set(Some(Instant::now() + left));
                } else {
                    watch.late.set(true);
                }
            }
            let cancelled = watch
                .counters
                .borrow()
                .as_ref()
                .is_some_and(|counters| counters.cancelled.load(Relaxed));
            watch.late.get() || cancelled || starved.starved.get()
        })));

        let rejected = rejections.clone();
        runtime.set_host_promise_rejection_tracker(Some(Box::new(move |_, promise, reason, handled| {
            let key = unsafe { qjs::JS_VALUE_GET_PTR(promise.as_raw()) } as usize;
            if handled {
                rejected.borrow_mut().retain(|(other, _)| *other != key);
            } else if rejected.borrow().len() < 20 {
                let message = describe(&reason);
                rejected.borrow_mut().push((key, message));
            }
        })));

        let bytecode = Context::full(&runtime)?.with(|ctx| {
            Module::declare(ctx, "jellyfin", include_str!("prelude.js"))?.write(WriteOptions {
                strip_source: true,
                ..WriteOptions::default()
            })
        })?;
        Ok(Self {
            instances: BTreeMap::new(),
            runtime,
            bytecode,
            shared,
            input,
            queued,
            heap,
            clock,
            modules,
            rejections,
            answers: Rc::default(),
            runs: Vec::new(),
            next_run: 0,
            progress_at: None,
            last_progress: None,
        })
    }

    pub fn run(mut self, input: &Receiver<Input>) {
        loop {
            let received = match self.tick() {
                Some(at) => input.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => input.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match received {
                Ok(Input::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(message) => self.handle(message),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        for id in self.instances.keys().copied().collect::<Vec<_>>() {
            self.unload(id, None);
        }
    }

    fn tick(&mut self) -> Option<Instant> {
        let now = Instant::now();
        let mut due = Vec::new();
        for (id, Instance { scope, .. }) in &self.instances {
            scope.timers.borrow_mut().retain(|timer, state| {
                if state.due > now {
                    return true;
                }
                due.push((state.due, *id, *timer));
                state.due = now + state.every.unwrap_or_default();
                state.every.is_some()
            });
            if scope.save_at.get().is_some_and(|at| at <= now) {
                scope.save_at.set(None);
                if let Err(message) = scope.plugin.store.save() {
                    self.shared.report(&scope.id(), message);
                }
            }
        }
        due.sort_unstable();
        for (_, instance, timer) in due {
            self.call(instance, "timer", timer, "null");
        }
        if self.progress_at.is_some_and(|at| at <= now) {
            self.progress_at = None;
            self.last_progress = Some(now);
            self.shared.progress_waiting.store(false, SeqCst);
            if let Some(progress) = self.shared.progress() {
                self.broadcast(&progress);
            }
        }
        self.advance_filters();

        let timers = self.instances.values().flat_map(|Instance { scope, .. }| {
            let next = scope.timers.borrow().values().map(|timer| timer.due).min();
            [next, scope.save_at.get()]
        });
        let filters = self.runs.iter().map(|run| Some(run.deadline));
        timers.chain(filters).chain([self.progress_at]).flatten().min()
    }

    fn handle(&mut self, message: Input) {
        if matches!(message, Input::Post(_) | Input::Call { .. } | Input::Filter { .. }) {
            self.queued.fetch_sub(1, Relaxed);
        }
        match message {
            Input::Load {
                instance,
                plugin,
                counters,
            } => {
                if let Err(message) = self.load(instance, plugin.clone(), counters.clone()) {
                    let reason = (!counters.cancelled.load(Relaxed)).then_some(message);
                    if self.instances.contains_key(&instance) {
                        self.unload(instance, reason);
                    } else if counters.alive.swap(false, Relaxed) {
                        self.shared.announce_disabled(&plugin.manifest.id, reason);
                    }
                }
            }
            Input::Unload { instance } => self.unload(instance, None),
            Input::Post(event) => {
                if matches!(event, Event::PlaybackStart { .. } | Event::PlaybackStop { .. }) {
                    self.progress_at = None;
                    self.shared.progress_waiting.store(false, SeqCst);
                }
                self.broadcast(&event);
            }
            Input::Ready => self.greet(),
            Input::Progress => {
                let now = Instant::now();
                self.progress_at = Some(self.last_progress.map_or(now, |last| now.max(last + PROGRESS_INTERVAL)));
            }
            Input::Call {
                instance,
                kind,
                id,
                payload,
            } => {
                self.call(instance, kind, id, &redact(payload.to_string()));
            }
            Input::Filter { name, token, data } => {
                self.next_run += 1;
                let mut queue: Vec<_> = self
                    .instances
                    .iter()
                    .flat_map(|(instance, Instance { scope, .. })| {
                        let registrations = scope.registrations.borrow();
                        let matching = registrations
                            .iter()
                            .filter(|(_, kept)| matches!(kept, Kept::Filter(n) if *n == name));
                        matching.map(|(id, _)| (*instance, *id)).collect::<Vec<_>>()
                    })
                    .collect();
                queue.sort_unstable();
                self.runs.push(FilterRun {
                    id: self.next_run,
                    name,
                    token,
                    data,
                    queue: queue.into(),
                    waiting: None,
                    deadline: Instant::now(),
                });
            }
            Input::Settled {
                instance,
                request,
                result,
            } => {
                let target = self.instances.get(&instance);
                if !target.is_some_and(|target| target.scope.requests.borrow_mut().remove(&request)) {
                    return;
                }
                let (kind, payload) = match result {
                    Ok(Content::Empty) => ("resolve", "null".into()),
                    Ok(Content::Json(text)) if text.trim().is_empty() => ("resolve", "null".into()),
                    Ok(Content::Json(text)) => ("resolve", redact(text)),
                    Ok(Content::Http(response)) => {
                        let headers: BTreeMap<_, _> = response
                            .headers
                            .iter()
                            .map(|(name, value)| (name.to_ascii_lowercase(), value))
                            .collect();
                        let body = String::from_utf8_lossy(&response.body);
                        (
                            "resolve",
                            json!({ "status": response.status, "headers": headers, "body": body }).to_string(),
                        )
                    }
                    Err(message) => ("reject", json!(message).to_string()),
                };
                self.call(instance, kind, request, &payload);
            }
            Input::Setting { instance, key, value } => {
                let Some(Instance { scope, .. }) = self.instances.get(&instance) else {
                    return;
                };
                scope.save_soon();
                if scope.events.get() & Shared::bit("settings.changed") != 0 {
                    let event = json!({ "name": "settings.changed", "data": { "key": key, "value": value } });
                    self.call(instance, "event", 0, &event.to_string());
                }
            }
            Input::Save { instance } => {
                if let Some(Instance { scope, .. }) = self.instances.get(&instance) {
                    scope.save_soon();
                }
            }
            Input::Stop => {}
        }
    }

    fn broadcast(&mut self, event: &Event) {
        let bit = Shared::bit(event.name());
        let listening = |(id, instance): (&u32, &Instance)| (instance.scope.events.get() & bit != 0).then_some(*id);
        let ids: Vec<_> = self.instances.iter().filter_map(listening).collect();
        if ids.is_empty() {
            return;
        }
        let Ok(payload) = serde_json::to_string(event).map(redact) else {
            return;
        };
        for id in ids {
            self.call(id, "event", 0, &payload);
        }
    }

    fn greet(&mut self) {
        let snapshot = self.shared.snapshot.load_full();
        if snapshot.session_version == 0 {
            return;
        }
        let waiting: Vec<_> = self
            .instances
            .iter()
            .filter(|(_, instance)| {
                instance.scope.seen_session.replace(snapshot.session_version) != snapshot.session_version
            })
            .filter(|(_, instance)| instance.scope.events.get() & Shared::bit("ready") != 0)
            .map(|(id, _)| *id)
            .collect();
        let payload = json!({ "name": "ready", "data": snapshot.session }).to_string();
        for id in waiting {
            self.call(id, "event", 0, &payload);
        }
    }

    fn advance_filters(&mut self) {
        let mut index = 0;
        while index < self.runs.len() {
            let now = Instant::now();
            let run = &mut self.runs[index];
            if let Some(waiting) = run.waiting {
                let mut answers = self.answers.borrow_mut();
                if let Some(at) = answers.iter().position(|(id, _)| *id == run.id) {
                    let (_, answer) = answers.swap_remove(at);
                    match answer {
                        Some(data) if mem::discriminant(&data) == mem::discriminant(&run.data) => run.data = data,
                        Some(_) => {
                            if let Some(Instance { scope, .. }) = self.instances.get(&waiting) {
                                let message =
                                    format!("The \"{}\" filter must return the same kind of value it got", run.name);
                                self.shared.report(&scope.id(), message);
                            }
                        }
                        None => {}
                    }
                } else if run.deadline > now && self.instances.contains_key(&waiting) {
                    index += 1;
                    continue;
                }
                run.waiting = None;
            }
            let Some((instance, id)) = run.queue.pop_front() else {
                let FilterRun { name, token, data, .. } = self.runs.remove(index);
                let _ = self.shared.send(Message::Filtered { name, token, data }, 0, false);
                continue;
            };
            run.waiting = Some(instance);
            run.deadline = now + FILTER_TIMEOUT;
            let run_id = run.id;
            let payload = redact(json!({ "run": run_id, "data": run.data }).to_string());
            if !self.call(instance, "filter", id, &payload) {
                self.answers.borrow_mut().push((run_id, None));
            }
        }
        let runs = &self.runs;
        self.answers
            .borrow_mut()
            .retain(|(id, _)| runs.iter().any(|run| run.id == *id));
    }

    fn load(&mut self, id: u32, plugin: Arc<Plugin>, counters: Arc<Counters>) -> Result<(), String> {
        let name = plugin.manifest.id.clone();
        if counters.cancelled.load(Relaxed) {
            return Err(t!("Turned off while it was starting").into());
        }
        let _ = self.shared.send(
            Message::Enabled {
                plugin: name.clone(),
                manifest: Box::new(plugin.manifest.clone()),
            },
            0,
            false,
        );
        let scope = Rc::new(Scope {
            instance: id,
            slot: self.heap.add_slot(),
            plugin: plugin.clone(),
            counters,
            shared: self.shared.clone(),
            input: self.input.clone(),
            loaded: Cell::default(),
            events: Cell::default(),
            seen_session: Cell::default(),
            timers: RefCell::default(),
            requests: RefCell::default(),
            registrations: RefCell::default(),
            answers: self.answers.clone(),
            save_at: Cell::default(),
            set_segments: Cell::default(),
            discord_client: RefCell::default(),
        });

        self.heap.current.set(scope.slot);
        let prepared = Context::full(&self.runtime).and_then(|context| {
            let calls = scope.clone();
            let (dispatch, handlers) = context.with(|ctx| {
                let native = Object::new(ctx.clone())?;
                let call = move |ctx: Ctx<'_>, input: String| {
                    let result = serde_json::from_str::<Op>(&input)
                        .map_err(|e| {
                            let text = e.to_string();
                            format!(
                                "Invalid arguments: {}",
                                text.split(" at line").next().unwrap_or_default()
                            )
                        })
                        .and_then(|op| {
                            catch_unwind(AssertUnwindSafe(|| calls.run(op, input.len())))
                                .unwrap_or_else(|_| Err("The app failed to handle this call".into()))
                        });
                    result.map_err(|message| Exception::throw_message(&ctx, &message))
                };
                native.set("call", Function::new(ctx.clone(), call)?)?;
                native.set("encode", Function::new(ctx.clone(), encode)?)?;
                native.set("random", Function::new(ctx.clone(), random)?)?;
                native.set("decode", Function::new(ctx.clone(), decode)?)?;
                native.set("hash", Function::new(ctx.clone(), hash)?)?;
                ctx.globals().set("__native", native.clone())?;
                let (_, ready) = unsafe { Module::load(ctx.clone(), &self.bytecode) }?.eval()?;
                ready.finish::<()>()?;
                let dispatch: Function = native.get("dispatch")?;
                let handlers: Function = native.get("handlers")?;
                rquickjs::Result::Ok((Persistent::save(&ctx, dispatch), Persistent::save(&ctx, handlers)))
            })?;
            Ok(Instance {
                dispatch,
                handlers,
                context,
                scope: scope.clone(),
            })
        });
        self.heap.current.set(0);
        let instance = prepared.map_err(|e| {
            t!(
                "There is not enough plugin memory left to start it: %{error}",
                error = e
            )
        })?;
        self.instances.insert(id, instance);

        let file = source::resolve(&plugin.dir, "", &plugin.manifest.main)?;
        let code = source::read(&plugin.dir, &file, self.shared.config.cache_dir.as_ref())?;
        self.modules.roots.borrow_mut().insert(name.clone(), plugin.dir.clone());
        let mut evaluated = None;
        let mut outcome = self.execute(id, 1, self.shared.config.load_budget, |ctx, _| {
            let promise = Module::evaluate(ctx.clone(), format!("{name}/{file}"), code)?;
            evaluated = Some(Persistent::save(ctx, promise));
            Ok(())
        });
        if outcome.late > 0 {
            let limit = self.shared.config.load_budget.as_millis();
            return Err(t!("Loading took longer than %{limit} ms", limit = limit));
        }
        if outcome.over_share || outcome.over_total {
            return Err(t!("It ran out of plugin memory while loading").into());
        }
        let rejected = match (evaluated, self.instances.get(&id)) {
            (Some(promise), Some(instance)) => instance.context.with(|ctx| {
                let promise: Option<Promise> = promise.restore(&ctx).ok();
                promise.is_some_and(|promise| promise.state() == PromiseState::Rejected)
            }),
            _ => true,
        };
        if rejected {
            return Err(outcome
                .errors
                .pop()
                .unwrap_or_else(|| t!("It failed while loading").into()));
        }
        for message in outcome.errors {
            self.shared.report(&name, message);
        }
        scope.loaded.set(true);
        scope.counters.events.store(scope.events.get(), Relaxed);
        self.greet();
        Ok(())
    }

    fn unload(&mut self, id: u32, reason: Option<String>) {
        let Some(Instance {
            dispatch,
            handlers,
            context,
            scope,
        }) = self.instances.remove(&id)
        else {
            return;
        };
        drop((dispatch, handlers, context));
        self.runtime.run_gc();
        let name = scope.id();
        self.modules.roots.borrow_mut().remove(&name);
        if let Err(message) = scope.plugin.store.save() {
            self.shared.report(&name, message);
        }
        let host = &self.shared.host;
        if scope.set_segments.get() {
            host.command(
                &name,
                HostCommand::Player {
                    command: PlayerCommand::SetSkipSegments { segments: Vec::new() },
                },
            );
        }
        if let Some(client_id) = scope.discord_client.take() {
            host.command(
                &name,
                HostCommand::Discord {
                    client_id,
                    activity: None,
                },
            );
        }
        scope.counters.alive.store(false, Relaxed);
        self.shared.heap_bytes.store(self.heap.total(), Relaxed);
        self.shared.announce_disabled(&name, reason);
    }

    fn call(&mut self, id: u32, kind: &str, target: u32, payload: &str) -> bool {
        let budget = self.shared.config.event_budget;
        let Some(scope) = self.instances.get(&id).map(|instance| instance.scope.clone()) else {
            return false;
        };
        let allowed = self
            .shared
            .config
            .max_violations
            .saturating_sub(scope.counters.violations.load(Relaxed));
        let outcome = self.execute(id, allowed, budget, |ctx, dispatch| {
            dispatch.restore(ctx)?.call((kind, target, payload))
        });
        let name = scope.id();
        for message in outcome.errors {
            self.shared.report(&name, message);
        }
        if outcome.over_total {
            let largest = self
                .instances
                .iter()
                .max_by_key(|(_, other)| self.heap.used(other.scope.slot));
            if let Some(largest) = largest.map(|(id, _)| *id) {
                let reason = t!("Turned off because all plugins together ran out of memory and it used the most");
                self.unload(largest, Some(reason.into()));
            }
            return false;
        }
        let new = outcome.late + u32::from(outcome.over_share);
        if new == 0 {
            return true;
        }
        let problem = if outcome.over_share {
            t!(
                "It used more than %{size} MiB of memory",
                size = self.heap.share() / (1024 * 1024)
            )
        } else {
            t!(
                "A call took longer than %{limit} ms and was stopped",
                limit = budget.as_millis()
            )
        };
        let count = scope.counters.violations.fetch_add(new, Relaxed) + new;
        let limit = self.shared.config.max_violations;
        self.shared.report(&name, format!("{problem} ({count} of {limit})"));
        if count >= limit {
            self.unload(
                id,
                Some(t!(
                    "Turned off after going over its limits %{count} times. %{problem}.",
                    count = count,
                    problem = problem
                )),
            );
        }
        false
    }

    fn execute(
        &mut self,
        id: u32,
        allowed: u32,
        budget: Duration,
        body: impl FnOnce(&Ctx<'_>, Persistent<Function<'static>>) -> rquickjs::Result<()>,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        let Some(Instance {
            dispatch,
            handlers,
            context,
            scope,
        }) = self.instances.get(&id)
        else {
            return outcome;
        };
        let counters = &scope.counters;
        if counters.cancelled.load(Relaxed) {
            return outcome;
        }
        let started = Instant::now();
        let (clock, heap) = (&self.clock, &self.heap);
        clock.deadline.set(Some(started + budget));
        clock.budget.set(budget);
        clock.cpu_start.set(cpu_time());
        clock.late.set(false);
        *clock.counters.borrow_mut() = Some(counters.clone());
        heap.current.set(scope.slot);
        self.shared
            .busy_since
            .store(self.shared.epoch.elapsed().as_millis() as u64 + 1, Relaxed);

        context.with(|ctx| {
            if let Err(error) = body(&ctx, dispatch.clone()) {
                let message = if error.is_exception() {
                    describe(&ctx.catch())
                } else {
                    error.to_string()
                };
                if !(clock.late.get()
                    || counters.cancelled.load(Relaxed)
                    || heap.over_share.get()
                    || heap.over_total.get())
                {
                    outcome.errors.push(message);
                }
            }
            loop {
                if clock.late.get() && !heap.starved.get() {
                    outcome.late += 1;
                    clock.late.set(false);
                    clock.deadline.set(Some(Instant::now() + budget));
                    clock.cpu_start.set(cpu_time());
                }
                if outcome.late >= allowed || counters.cancelled.load(Relaxed) {
                    heap.starved.set(true);
                }
                match ctx.drain_jobs() {
                    Ok(()) if !clock.late.get() || heap.starved.get() => break,
                    Ok(()) => {}
                    Err(error) => {
                        let value = error.into_value(&ctx);
                        if !clock.late.get() && !heap.starved.get() && outcome.errors.len() < 20 {
                            outcome.errors.extend(value.map(|value| describe(&value)));
                        }
                    }
                }
            }
            if !heap.starved.get()
                && let Ok(count) = handlers
                    .clone()
                    .restore(&ctx)
                    .and_then(|count| count.call::<_, u32>(()))
            {
                counters.handlers.store(count as usize, Relaxed);
            }
        });

        self.shared.busy_since.store(0, Relaxed);
        clock.deadline.set(None);
        *clock.counters.borrow_mut() = None;
        heap.current.set(0);
        outcome.over_share = heap.over_share.replace(false) && !heap.starved.get();
        outcome.over_total = heap.over_total.replace(false) && !heap.starved.get();
        outcome
            .errors
            .extend(self.rejections.take().into_iter().map(|(_, message)| message));
        counters.heap.store(heap.used(scope.slot), Relaxed);
        self.shared.heap_bytes.store(heap.total(), Relaxed);
        counters.calls.fetch_add(1, Relaxed);
        counters.micros.fetch_add(started.elapsed().as_micros() as u64, Relaxed);
        counters.timers.store(scope.timers.borrow().len(), Relaxed);
        counters.requests.store(scope.requests.borrow().len(), Relaxed);
        heap.starved.set(false);
        outcome
    }
}
