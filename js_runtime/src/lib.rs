//! Real QuickJS-NG execution foundation for explicitly trusted local fixtures only.
//! No browser network, filesystem, native loader, timers, storage or site permission is installed.
//! Engine memory/interrupt quotas are defence in depth, NOT an OS sandbox for hostile web pages.
use rquickjs::{Context, Ctx, Function, Persistent, Runtime, Value as JsValue};
use serde_json::Value;
use space_browser::html::Document;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
mod compiled;
mod dom;
mod interactive_dom;
pub use compiled::{FixtureFunction, TurnSample};
pub use interactive_dom::InteractiveFixture;
// Trusted provider adapter can install explicitly reviewed JS bindings, not arbitrary modules.
pub use rquickjs as engine;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Origin {
    Fixture(String),
    Web(String),
    Opaque(u64),
}
impl Origin {
    pub fn fixture(name: &str) -> Result<Self, Error> {
        if name.is_empty()
            || name.len() > 100
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Error::Identity);
        }
        Ok(Self::Fixture(name.into()))
    }
    /// A canonical ASCII origin supplied by the actual navigation layer; not a URL parser or a
    /// substitute for the browser's real origin computation (IDN, opaque and inherited origins).
    pub fn canonical_web(s: &str) -> Result<Self, Error> {
        let (scheme, authority) = s.split_once("://").ok_or(Error::Identity)?;
        if !matches!(scheme, "http" | "https")
            || authority.is_empty()
            || authority.len() > 260
            || !authority.is_ascii()
            || authority.bytes().any(|b| {
                b.is_ascii_uppercase()
                    || b.is_ascii_control()
                    || b.is_ascii_whitespace()
                    || matches!(b, b'/' | b'?' | b'#' | b'@' | b'\\' | b'%')
            })
        {
            return Err(Error::Identity);
        }
        let (host, port) = if authority.starts_with('[') {
            let (host, rest) = authority.split_once(']').ok_or(Error::Identity)?;
            let ip = host[1..]
                .parse::<std::net::Ipv6Addr>()
                .map_err(|_| Error::Identity)?;
            if ip.to_string() != host[1..] {
                return Err(Error::Identity);
            }
            (
                host,
                if rest.is_empty() {
                    None
                } else {
                    Some(rest.strip_prefix(':').ok_or(Error::Identity)?)
                },
            )
        } else {
            if let Some((h, p)) = authority.split_once(':') {
                (h, Some(p))
            } else {
                (authority, None)
            }
        };
        if !host.starts_with('[')
            && (host.is_empty()
                || host.split('.').any(|l| {
                    l.is_empty()
                        || l.starts_with('-')
                        || l.ends_with('-')
                        || !l
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                }))
        {
            return Err(Error::Identity);
        }
        if let Some(p) = port {
            let parsed = p.parse::<u16>().map_err(|_| Error::Identity)?;
            if parsed == 0
                || parsed.to_string() != p
                || (scheme == "http" && parsed == 80)
                || (scheme == "https" && parsed == 443)
            {
                return Err(Error::Identity);
            }
        }
        Ok(Self::Web(s.into()))
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct DocumentKey {
    frame: u64,
    navigation: u64,
    origin: Origin,
}
impl DocumentKey {
    pub fn new(frame: u64, navigation: u64, origin: Origin) -> Result<Self, Error> {
        if frame == 0 || navigation == 0 || matches!(origin, Origin::Opaque(0)) {
            return Err(Error::Identity);
        }
        match &origin {
            Origin::Fixture(n) => {
                Origin::fixture(n)?;
            }
            Origin::Web(s) => {
                Origin::canonical_web(s)?;
            }
            Origin::Opaque(_) => {}
        }
        Ok(Self {
            frame,
            navigation,
            origin,
        })
    }
    pub fn origin(&self) -> &Origin {
        &self.origin
    }
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Limits {
    pub heap_bytes: usize,
    pub stack_bytes: usize,
    pub source_bytes: usize,
    pub result_bytes: usize,
    pub turn: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            heap_bytes: 8 * 1024 * 1024,
            stack_bytes: 256 * 1024,
            source_bytes: 128 * 1024,
            result_bytes: 64 * 1024,
            turn: Duration::from_millis(100),
        }
    }
}
impl Limits {
    fn valid(self) -> bool {
        (1024 * 1024..=32 * 1024 * 1024).contains(&self.heap_bytes)
            && (64 * 1024..=512 * 1024).contains(&self.stack_bytes)
            && (1..=256 * 1024).contains(&self.source_bytes)
            && (1..=128 * 1024).contains(&self.result_bytes)
            && !self.turn.is_zero()
            && self.turn <= Duration::from_secs(2)
    }
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Identity,
    StaleDocument,
    InvalidLimits,
    SourceQuota,
    ResultQuota,
    DomQuota,
    Engine,
    Script,
    UnsupportedValue,
    PendingJobs,
    Deadline,
    Cancelled,
    Poisoned,
    CallbackQuota,
    UnknownCallback,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JavaScript foundation: {self:?}")
    }
}
impl std::error::Error for Error {}
impl From<rquickjs::Error> for Error {
    fn from(_: rquickjs::Error) -> Self {
        Self::Script
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum ResultValue {
    Undefined,
    Json(Value),
}
#[derive(Clone)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release)
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct CallbackId {
    namespace: u64,
    serial: u32,
}
impl CallbackId {
    pub fn serial(self) -> u32 {
        self.serial
    }
}
static NEXT_REALM: AtomicU64 = AtomicU64::new(1);
struct CallbackStore {
    context: usize,
    namespace: u64,
    alive: bool,
    remaining: usize,
    next: u32,
    values: BTreeMap<CallbackId, Persistent<Function<'static>>>,
}
/// Non-Send, realm-bound callback registrar. A trusted binding can retain the actual JS function
/// argument instead of reevaluating source. IDs have no authority without the separate host registry.
#[derive(Clone)]
pub struct CallbackRegistrar(Rc<RefCell<CallbackStore>>);
impl CallbackRegistrar {
    /// Trusted provider callbacks charge the bounded invocation budget before doing any work.
    pub fn charge(&self, ctx: &Ctx<'_>) -> Result<(), Error> {
        let mut s = self.0.try_borrow_mut().map_err(|_| Error::Engine)?;
        if !s.alive || s.context != ctx.as_raw().as_ptr() as usize {
            return Err(Error::StaleDocument);
        }
        s.remaining = s.remaining.checked_sub(1).ok_or(Error::CallbackQuota)?;
        Ok(())
    }
    pub fn retain<'js>(
        &self,
        ctx: &Ctx<'js>,
        function: Function<'js>,
    ) -> Result<CallbackId, Error> {
        self.charge(ctx)?;
        let mut s = self.0.try_borrow_mut().map_err(|_| Error::Engine)?;
        if s.values.len() >= 64 {
            return Err(Error::CallbackQuota);
        }
        s.next = s.next.checked_add(1).ok_or(Error::CallbackQuota)?;
        let id = CallbackId {
            namespace: s.namespace,
            serial: s.next,
        };
        s.values.insert(id, Persistent::save(ctx, function));
        Ok(id)
    }
    pub fn remove(&self, id: CallbackId) -> bool {
        self.0
            .try_borrow_mut()
            .ok()
            .is_some_and(|mut s| s.alive && s.values.remove(&id).is_some())
    }
}
/// One runtime AND one context per exact document identity. No cross-document object sharing.
/// Intentionally only a test/fixture constructor; not wired into real browsing or downloaded pages.
pub struct Realm {
    key: DocumentKey,
    limits: Limits,
    callbacks: CallbackRegistrar,
    context: Context,
    runtime: Runtime,
    deadline: Arc<Mutex<Option<Instant>>>,
    cancel: Cancellation,
    poisoned: bool,
}
impl Realm {
    pub fn new_fixture(key: DocumentKey, doc: &Document, limits: Limits) -> Result<Self, Error> {
        if !limits.valid() {
            return Err(Error::InvalidLimits);
        }
        let snapshot = dom::snapshot(doc)?;
        let raw = serde_json::to_vec(&snapshot).map_err(|_| Error::DomQuota)?;
        let mut realm = Self::empty(key.clone(), limits)?;
        realm.run(&key, |ctx| {
            let v = ctx.json_parse(raw)?;
            ctx.globals().set("__spaceFixtureDocument", v)?;
            ctx.eval::<(), _>(dom::BOOTSTRAP)?;
            Self::check_host_api_absent(&ctx)
        })?;
        Ok(realm)
    }
    fn empty(key: DocumentKey, limits: Limits) -> Result<Self, Error> {
        if !limits.valid() {
            return Err(Error::InvalidLimits);
        }
        let runtime = Runtime::new().map_err(|_| Error::Engine)?;
        runtime.set_memory_limit(limits.heap_bytes);
        runtime.set_max_stack_size(limits.stack_bytes);
        let deadline = Arc::new(Mutex::new(None::<Instant>));
        let cancel = Cancellation(Arc::new(AtomicBool::new(false)));
        let d = deadline.clone();
        let c = cancel.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            c.cancelled()
                || d.lock().map_or(true, |deadline| {
                    deadline.is_some_and(|t| Instant::now() >= t)
                })
        })));
        let context = Context::full(&runtime).map_err(|_| Error::Engine)?;
        let namespace = loop {
            let current = NEXT_REALM.load(Ordering::Acquire);
            let next = current.checked_add(1).ok_or(Error::Engine)?;
            if NEXT_REALM
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                break current;
            }
        };
        let callbacks = CallbackRegistrar(Rc::new(RefCell::new(CallbackStore {
            context: context.as_raw().as_ptr() as usize,
            namespace,
            alive: true,
            remaining: 0,
            next: 0,
            values: BTreeMap::new(),
        })));
        Ok(Self {
            key,
            limits,
            callbacks,
            context,
            runtime,
            deadline,
            cancel,
            poisoned: false,
        })
    }
    fn check_host_api_absent(ctx: &Ctx<'_>) -> Result<(), Error> {
        let absent: bool = ctx.eval("typeof Atomics === 'undefined' && typeof SharedArrayBuffer === 'undefined' && typeof WebAssembly === 'undefined' && typeof require === 'undefined' && typeof fetch === 'undefined' && typeof std === 'undefined' && typeof os === 'undefined'")?;
        if !absent {
            return Err(Error::Engine);
        }
        Ok(())
    }
    pub fn key(&self) -> &DocumentKey {
        &self.key
    }
    pub fn cancellation(&self) -> Cancellation {
        self.cancel.clone()
    }
    pub fn poisoned(&self) -> bool {
        self.poisoned
    }
    fn verify(&self, key: &DocumentKey) -> Result<(), Error> {
        if key != &self.key {
            return Err(Error::StaleDocument);
        }
        if self.cancel.cancelled() {
            return Err(Error::Cancelled);
        }
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        Ok(())
    }
    fn run<T>(
        &mut self,
        key: &DocumentKey,
        work: impl for<'js> FnOnce(Ctx<'js>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.run_for(key, self.limits.turn, work)
    }
    fn run_for<T>(
        &mut self,
        key: &DocumentKey,
        remaining: Duration,
        work: impl for<'js> FnOnce(Ctx<'js>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.verify(key)?;
        let budget = remaining.min(self.limits.turn);
        if budget.is_zero() {
            return Err(Error::Deadline);
        }
        let end = Instant::now() + budget;
        self.callbacks
            .0
            .try_borrow_mut()
            .map_err(|_| Error::Engine)?
            .remaining = 128;
        *self.deadline.lock().map_err(|_| Error::Engine)? = Some(end);
        let value = self.context.with(|ctx| {
            let r = work(ctx.clone());
            if ctx.has_exception() {
                let _ = ctx.catch();
            }
            r
        });
        *self.deadline.lock().map_err(|_| Error::Engine)? = None;
        self.callbacks
            .0
            .try_borrow_mut()
            .map_err(|_| Error::Engine)?
            .remaining = 0;
        let e = if self.cancel.cancelled() {
            Some(Error::Cancelled)
        } else if Instant::now() >= end {
            Some(Error::Deadline)
        } else if self.runtime.is_job_pending() {
            Some(Error::PendingJobs)
        } else {
            None
        };
        if let Some(e) = e {
            self.poisoned = true;
            return Err(e);
        }
        if value.is_err() {
            self.poisoned = true
        };
        value
    }
    pub fn evaluate(&mut self, key: &DocumentKey, source: &str) -> Result<ResultValue, Error> {
        self.verify(key)?;
        if source.len() > self.limits.source_bytes {
            return Err(Error::SourceQuota);
        }
        let n = self.limits.result_bytes;
        self.run(key, |ctx| {
            let v: JsValue = ctx.eval(source)?;
            encode(&ctx, v, n)
        })
    }
    /// Install a new explicitly trusted binding. This is host code only, never exposed by the JS
    /// global object or agent automation. Callbacks must be synchronous, nonblocking and bounded;
    /// pass only the provided registrar, no direct filesystem/network/privileged app capability.
    /// Do not keep raw contexts, runtimes or Persistent objects outside this Realm.
    pub fn install_binding(
        &mut self,
        key: &DocumentKey,
        install: impl for<'js> FnOnce(Ctx<'js>, CallbackRegistrar) -> rquickjs::Result<()>,
    ) -> Result<(), Error> {
        let registrar = self.callbacks.clone();
        self.run(key, |ctx| install(ctx, registrar).map_err(Into::into))
    }
    /// Invoke an exact retained provider function ONLY after trusted host registry authorization.
    /// A callback ID is not a permission, and this method does not handle approval. Not exported to JS.
    pub fn invoke_callback(
        &mut self,
        key: &DocumentKey,
        id: CallbackId,
        input: &Value,
    ) -> Result<ResultValue, Error> {
        self.invoke_callback_bounded(key, id, input, self.limits.turn)
    }
    /// A trusted registry provides the remaining approval/execution budget, not the page.
    /// The realm's own turn cap still applies; zero/elapsed budget never invokes a callback.
    pub fn invoke_callback_bounded(
        &mut self,
        key: &DocumentKey,
        id: CallbackId,
        input: &Value,
        remaining: Duration,
    ) -> Result<ResultValue, Error> {
        self.verify(key)?;
        let start = Instant::now();
        let budget = remaining.min(self.limits.turn);
        if budget.is_zero() {
            return Err(Error::Deadline);
        }
        let raw = limited_json(input, self.limits.source_bytes)?;
        let f = self
            .callbacks
            .0
            .try_borrow()
            .map_err(|_| Error::Engine)?
            .values
            .get(&id)
            .cloned()
            .ok_or(Error::UnknownCallback)?;
        let n = self.limits.result_bytes;
        let remaining = budget.checked_sub(start.elapsed()).ok_or(Error::Deadline)?;
        self.run_for(key, remaining, |ctx| {
            let f = f.restore(&ctx)?;
            let arg = ctx.json_parse(raw)?;
            let v: JsValue = f.call((arg,))?;
            encode(&ctx, v, n)
        })
    }
    pub fn remove_callback(&mut self, key: &DocumentKey, id: CallbackId) -> Result<bool, Error> {
        self.verify(key)?;
        Ok(self.callbacks.remove(id))
    }
}
impl Drop for Realm {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Ok(mut store) = self.callbacks.0.try_borrow_mut() {
            store.alive = false;
            store.values.clear();
        }
    }
}
fn encode<'js>(ctx: &Ctx<'js>, v: JsValue<'js>, limit: usize) -> Result<ResultValue, Error> {
    if v.is_undefined() {
        return Ok(ResultValue::Undefined);
    }
    if v.is_promise() || v.is_function() {
        return Err(Error::UnsupportedValue);
    }
    let value = ctx
        .json_stringify(v)?
        .ok_or(Error::UnsupportedValue)?
        .to_string()?;
    if value.len() > limit {
        return Err(Error::ResultQuota);
    }
    let json = serde_json::from_str(&value).map_err(|_| Error::UnsupportedValue)?;
    Ok(ResultValue::Json(json))
}

fn limited_json(input: &Value, limit: usize) -> Result<Vec<u8>, Error> {
    struct Bounded {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl std::io::Write for Bounded {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self
                .bytes
                .len()
                .checked_add(buf.len())
                .is_none_or(|n| n > self.limit)
            {
                return Err(std::io::Error::other("argument quota"));
            }
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = Bounded {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut out, input).map_err(|_| Error::SourceQuota)?;
    Ok(out.bytes)
}
#[cfg(test)]
mod tests;
