//! Actual bounded extension-local storage and asynchronous runtime messaging.
//! The installed package registry is the sole authority. This host kernel
//! never executes downloaded extension scripts or opens arbitrary resources.
#![forbid(unsafe_code)]
use serde_json::{Map, Value, json};
use space_browser_extensions::{ExtensionId, ExtensionKey, Permission, Registry, RegistryIdentity};
#[cfg(feature = "trusted-fixture")]
use space_browser_extensions::{PackageDigest, RunAt};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

const MAX_CONTEXTS: usize = 32;
const MAX_REQUESTS: usize = 128;
const MAX_CONTEXT_REQUESTS: usize = 16;
const MAX_CONTEXT_EVENTS: usize = 64;
const MAX_PENDING_MESSAGES: usize = 128;
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;
// Includes event framing; matches the existing trusted fixture default source limit.
pub const MAX_EVENT_BYTES: usize = 128 * 1024;
const MAX_BUFFERED: usize = 4 * 1024 * 1024;
const MAX_JSON_NODES: usize = 65_536;
const MAX_JSON_DEPTH: usize = 32;
const MAX_KEY_BYTES: usize = 1024;
const MAX_STORAGE_KEYS: usize = 16_384;
const MAX_STORAGE_PARTITIONS: usize = 128;
pub const LOCAL_QUOTA_BYTES: usize = 10 * 1024 * 1024;
const TOTAL_STORAGE_BYTES: usize = 32 * 1024 * 1024;
const STORAGE_MEMORY_CHARGE: usize = 64 * 1024 * 1024;
const MAX_SNAPSHOT_BYTES: usize = 40 * 1024 * 1024;
const MESSAGE_TIMEOUT_MS: u64 = 10_000;
static NEXT_HOST: AtomicU64 = AtomicU64::new(1);
static PROCESS_SCOPE: OnceLock<String> = OnceLock::new();
// Registry epochs currently have process-local authority. A fresh process
// must reject old snapshots even if numerical epochs happen to repeat.
// This is an opaque host persistence scope, not an extension credential.
fn process_scope() -> Result<&'static str> {
    if PROCESS_SCOPE.get().is_none() {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| ApiError::InvalidSnapshot)?;
        let value = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let _ = PROCESS_SCOPE.set(value);
    }
    PROCESS_SCOPE
        .get()
        .map(String::as_str)
        .ok_or(ApiError::InvalidSnapshot)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApiError {
    StaleContext,
    ForeignRegistry,
    PermissionDenied,
    InvalidRequest,
    Quota,
    Busy,
    NoReceiver,
    MessageTimeout,
    InvalidSnapshot,
    InvalidClock,
}
impl ApiError {
    pub fn code(self) -> &'static str {
        match self {
            Self::StaleContext => "stale_context",
            Self::ForeignRegistry => "foreign_registry",
            Self::PermissionDenied => "permission_denied",
            Self::InvalidRequest => "invalid_request",
            Self::Quota => "quota_exceeded",
            Self::Busy => "queue_full",
            Self::NoReceiver => "no_receiver",
            Self::MessageTimeout => "message_timeout",
            Self::InvalidSnapshot => "invalid_snapshot",
            Self::InvalidClock => "invalid_clock",
        }
    }
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for ApiError {}
type Result<T> = std::result::Result<T, ApiError>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ContextKind {
    Worker,
    ExtensionPage,
    ContentScript,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct DocumentIdentity {
    /// Trusted Worlds host namespace, distinct even when frame IDs repeat.
    pub host: u64,
    pub frame: u64,
    pub navigation: u64,
    pub kind: ContextKind,
}
/// Unforgeable in JS: retained solely in trusted host adapter, tied to this
/// runtime instance and one attached document incarnation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ContextToken {
    runtime: u64,
    id: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct RequestId(u64);
impl RequestId {
    pub fn wire(self) -> String {
        self.0.to_string()
    }
    pub fn parse_wire(v: &str) -> Result<Self> {
        if v.len() > 20 || v.starts_with('0') || !v.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ApiError::InvalidRequest);
        }
        v.parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .map(Self)
            .ok_or(ApiError::InvalidRequest)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Listener {
    Message,
    StorageChanged,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Operation {
    StorageGet {
        keys: Option<Vec<String>>,
        defaults: Map<String, Value>,
    },
    StorageSet(Map<String, Value>),
    StorageRemove(Vec<String>),
    StorageClear,
    SendMessage(Value),
}
impl Operation {
    fn storage(&self) -> bool {
        !matches!(self, Self::SendMessage(_))
    }
    /// Only typed, narrow Chrome-compatible subset; unknown or external target
    /// fields are rejected, not silently granted.
    pub fn from_wire(raw: &str) -> Result<Self> {
        if raw.len() > MAX_REQUEST_BYTES {
            return Err(ApiError::Quota);
        }
        let v: Value = serde_json::from_str(raw).map_err(|_| ApiError::InvalidRequest)?;
        let mut o = v.as_object().cloned().ok_or(ApiError::InvalidRequest)?;
        let op = o
            .remove("op")
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or(ApiError::InvalidRequest)?;
        let result = match op.as_str() {
            "get" => {
                let selector = o.remove("keys").unwrap_or(Value::Null);
                let (keys, defaults) = match selector {
                    Value::Null => (None, Map::new()),
                    Value::String(s) => (Some(vec![s]), Map::new()),
                    Value::Array(a) => (Some(strings(a)?), Map::new()),
                    Value::Object(d) => (Some(d.keys().cloned().collect()), d),
                    _ => return Err(ApiError::InvalidRequest),
                };
                Self::StorageGet { keys, defaults }
            }
            "set" => Self::StorageSet(
                o.remove("items")
                    .and_then(|v| v.as_object().cloned())
                    .ok_or(ApiError::InvalidRequest)?,
            ),
            "remove" => Self::StorageRemove(match o.remove("keys") {
                Some(Value::String(s)) => vec![s],
                Some(Value::Array(a)) => strings(a)?,
                _ => return Err(ApiError::InvalidRequest),
            }),
            "clear" => Self::StorageClear,
            "sendMessage" => {
                Self::SendMessage(o.remove("message").ok_or(ApiError::InvalidRequest)?)
            }
            _ => return Err(ApiError::InvalidRequest),
        };
        if !o.is_empty() {
            return Err(ApiError::InvalidRequest);
        }
        result.charge()?;
        Ok(result)
    }
    fn charge(&self) -> Result<usize> {
        let v = match self {
            Self::StorageGet { keys, defaults } => {
                if let Some(keys) = keys {
                    validate_keys(keys)?;
                }
                validate_keys(&defaults.keys().cloned().collect::<Vec<_>>())?;
                json!({"keys":keys,"defaults":defaults})
            }
            Self::StorageSet(v) => {
                validate_keys(&v.keys().cloned().collect::<Vec<_>>())?;
                Value::Object(v.clone())
            }
            Self::StorageRemove(keys) => {
                validate_keys(keys)?;
                json!(keys)
            }
            Self::StorageClear => Value::Null,
            Self::SendMessage(v) => v.clone(),
        };
        charge_json(&v, MAX_REQUEST_BYTES)
    }
}
fn strings(a: Vec<Value>) -> Result<Vec<String>> {
    a.into_iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or(ApiError::InvalidRequest)
        })
        .collect()
}
fn validate_keys(keys: &[String]) -> Result<()> {
    if keys.len() > MAX_STORAGE_KEYS || keys.iter().any(|k| k.len() > MAX_KEY_BYTES) {
        Err(ApiError::Quota)
    } else {
        Ok(())
    }
}
fn json_nodes(v: &Value, depth: usize, count: &mut usize) -> Result<()> {
    if depth > MAX_JSON_DEPTH {
        return Err(ApiError::Quota);
    }
    *count = count
        .checked_add(1)
        .filter(|n| *n <= MAX_JSON_NODES)
        .ok_or(ApiError::Quota)?;
    match v {
        Value::Array(a) => {
            for item in a {
                json_nodes(item, depth + 1, count)?;
            }
        }
        Value::Object(o) => {
            for (k, v) in o {
                if k.len() > MAX_KEY_BYTES {
                    return Err(ApiError::Quota);
                }
                json_nodes(v, depth + 1, count)?;
            }
        }
        _ => {}
    }
    Ok(())
}
/// Charge serialized size plus conservative per-node overhead. Not a process
/// RSS guarantee; queue/storage ownership and graph size are strictly bounded.
fn charge_json(v: &Value, max: usize) -> Result<usize> {
    let mut nodes = 0;
    json_nodes(v, 0, &mut nodes)?;
    let bytes = serde_json::to_vec(v)
        .map_err(|_| ApiError::InvalidRequest)?
        .len();
    if bytes > max {
        return Err(ApiError::Quota);
    }
    bytes
        .checked_add(nodes.checked_mul(64).ok_or(ApiError::Quota)?)
        .ok_or(ApiError::Quota)
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Completed {
        request: RequestId,
        result: std::result::Result<Value, ApiError>,
    },
    Message {
        request: RequestId,
        sender_id: ExtensionId,
        message: Value,
    },
    StorageChanged {
        changes: Map<String, Value>,
    },
}
impl Event {
    pub fn wire(&self) -> Value {
        match self {
            Self::Completed {
                request,
                result: Ok(value),
            } => json!({"event":"completed","request":request.wire(),"ok":true,"value":value}),
            Self::Completed {
                request,
                result: Err(error),
            } => {
                json!({"event":"completed","request":request.wire(),"ok":false,"error":error.code()})
            }
            Self::Message {
                request,
                sender_id,
                message,
            } => {
                json!({"event":"message","request":request.wire(),"sender":{"id":sender_id.as_str()},"message":message})
            }
            Self::StorageChanged { changes } => {
                json!({"event":"storageChanged","changes":changes,"area":"local"})
            }
        }
    }
}
#[derive(Clone, Debug)]
struct ContextLifetime(Arc<AtomicBool>);
impl ContextLifetime {
    fn new() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
    fn alive(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    fn retire(&self) {
        self.0.store(false, Ordering::Release);
    }
}
struct Context {
    lifetime: ContextLifetime,
    key: ExtensionKey,
    epoch: u64,
    identity: DocumentIdentity,
    message_listener: bool,
    storage_listener: bool,
    events: VecDeque<(Event, usize)>,
    outstanding: usize,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Partition {
    id: ExtensionId,
    epoch: u64,
}
#[derive(Clone, Debug)]
struct Stored {
    value: Value,
    bytes: usize,
    charge: usize,
}
#[derive(Default)]
struct Storage {
    values: BTreeMap<String, Stored>,
    bytes: usize,
    charge: usize,
}
impl Stored {
    fn new(key: &str, value: Value) -> Result<Self> {
        if key.len() > MAX_KEY_BYTES {
            return Err(ApiError::Quota);
        }
        let charge = charge_json(&value, LOCAL_QUOTA_BYTES)?
            .checked_add(key.len() + 96)
            .ok_or(ApiError::Quota)?;
        let bytes = serde_json::to_vec(&value)
            .map_err(|_| ApiError::InvalidRequest)?
            .len()
            .checked_add(key.len())
            .ok_or(ApiError::Quota)?;
        Ok(Self {
            value,
            bytes,
            charge,
        })
    }
}
struct Request {
    id: RequestId,
    sender: ContextToken,
    op: Operation,
    charge: usize,
}
struct Pending {
    sender: ContextToken,
    recipients: BTreeSet<ContextToken>,
    deadline: u64,
}
enum Effect {
    None,
    Storage {
        partition: Partition,
        replacement: BTreeMap<String, Option<Stored>>,
        bytes: usize,
        charge: usize,
    },
    Message {
        request: RequestId,
        pending: Pending,
    },
}
struct Prepared {
    events: Vec<(ContextToken, Event)>,
    effect: Effect,
}

/// The runtime borrows the actual trusted installed registry at each boundary;
/// no API here installs packages, grants permissions, accesses browser profile
/// secrets, native messaging, downloads, cookies or external extension targets.
pub struct Runtime {
    registry_identity: RegistryIdentity,
    instance: u64,
    next_context: u64,
    next_request: u64,
    clock: u64,
    contexts: BTreeMap<ContextToken, Context>,
    queue: VecDeque<Request>,
    pending: BTreeMap<RequestId, Pending>,
    storage: BTreeMap<Partition, Storage>,
    buffered: usize,
    total_storage_bytes: usize,
    total_storage_charge: usize,
}
impl Runtime {
    pub fn new(registry: &Registry) -> Result<Self> {
        let instance = NEXT_HOST
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| ApiError::Quota)?;
        Ok(Self {
            registry_identity: registry.identity(),
            instance,
            next_context: 1,
            next_request: 1,
            clock: 0,
            contexts: BTreeMap::new(),
            queue: VecDeque::new(),
            pending: BTreeMap::new(),
            storage: BTreeMap::new(),
            buffered: 0,
            total_storage_bytes: 0,
            total_storage_charge: 0,
        })
    }
    pub fn registry_identity(&self) -> RegistryIdentity {
        self.registry_identity
    }

    /// Trusted host-only worker/extension-page context. No downloaded script
    /// execution or page content access is performed by this method.
    pub fn attach(
        &mut self,
        registry: &Registry,
        key: &ExtensionKey,
        identity: DocumentIdentity,
    ) -> Result<ContextToken> {
        self.verify_registry(registry)?;
        if !registry.is_current(key) {
            return Err(ApiError::StaleContext);
        }
        if identity.kind == ContextKind::ContentScript
            || (identity.kind == ContextKind::Worker
                && registry
                    .package(key)
                    .and_then(|p| p.manifest().background())
                    .is_none())
        {
            return Err(ApiError::PermissionDenied);
        }
        self.attach_inner(registry, key, identity)
    }

    /// Trusted Worlds host only, **after** consuming the exact opaque original
    /// fixture execution approval. This independently checks the current
    /// immutable package digest and actual top-level idle script match; the
    /// JS API never exposes this method, URL, identity or admission.
    #[cfg(feature = "trusted-fixture")]
    pub fn attach_admitted_content_script(
        &mut self,
        registry: &Registry,
        key: &ExtensionKey,
        identity: DocumentIdentity,
        approved_digest: PackageDigest,
        document_url: &str,
        top_level: bool,
    ) -> Result<ContextToken> {
        self.verify_registry(registry)?;
        if identity.kind != ContextKind::ContentScript || !top_level || document_url.len() > 2048 {
            return Err(ApiError::PermissionDenied);
        }
        let package = registry.package(key).ok_or(ApiError::StaleContext)?;
        if package.digest() != approved_digest {
            return Err(ApiError::StaleContext);
        }
        let declarations = registry.content_scripts_for(key, document_url, true);
        if declarations.is_empty()
            || declarations.iter().any(|d| {
                d.run_at() != RunAt::DocumentIdle || !d.css().is_empty() || d.js().is_empty()
            })
        {
            return Err(ApiError::PermissionDenied);
        }
        self.attach_inner(registry, key, identity)
    }
    fn attach_inner(
        &mut self,
        registry: &Registry,
        key: &ExtensionKey,
        identity: DocumentIdentity,
    ) -> Result<ContextToken> {
        self.prune(registry)?;
        let epoch = registry
            .installation_epoch(key)
            .filter(|_| registry.is_current(key))
            .ok_or(ApiError::StaleContext)?;
        if identity.host == 0
            || identity.frame == 0
            || identity.navigation == 0
            || self
                .contexts
                .values()
                .any(|c| c.key == *key && c.identity == identity)
        {
            return Err(ApiError::InvalidRequest);
        }
        if self.contexts.len() >= MAX_CONTEXTS {
            return Err(ApiError::Quota);
        }
        let id = self.next_context;
        self.next_context = id.checked_add(1).ok_or(ApiError::Quota)?;
        let token = ContextToken {
            runtime: self.instance,
            id,
        };
        self.contexts.insert(
            token,
            Context {
                lifetime: ContextLifetime::new(),
                key: key.clone(),
                epoch,
                identity,
                message_listener: false,
                storage_listener: false,
                events: VecDeque::new(),
                outstanding: 0,
            },
        );
        Ok(token)
    }
    fn verify_registry(&self, registry: &Registry) -> Result<()> {
        if self.registry_identity != registry.identity() {
            return Err(ApiError::ForeignRegistry);
        }
        Ok(())
    }
    fn current(&self, registry: &Registry, token: ContextToken) -> Result<&Context> {
        self.verify_registry(registry)?;
        let c = self.contexts.get(&token).ok_or(ApiError::StaleContext)?;
        if !c.lifetime.alive()
            || !registry.is_current(&c.key)
            || registry.installation_epoch(&c.key) != Some(c.epoch)
        {
            return Err(ApiError::StaleContext);
        }
        Ok(c)
    }
    pub fn extension_id(&self, registry: &Registry, token: ContextToken) -> Result<&ExtensionId> {
        Ok(self.current(registry, token)?.key.id())
    }
    pub fn listen(
        &mut self,
        registry: &Registry,
        token: ContextToken,
        listener: Listener,
        enabled: bool,
    ) -> Result<()> {
        let context = self.current(registry, token)?;
        if listener == Listener::StorageChanged
            && !registry.has_permission(&context.key, Permission::Storage)
        {
            return Err(ApiError::PermissionDenied);
        }
        let c = self
            .contexts
            .get_mut(&token)
            .ok_or(ApiError::StaleContext)?;
        match listener {
            Listener::Message => c.message_listener = enabled,
            Listener::StorageChanged => c.storage_listener = enabled,
        }
        Ok(())
    }
    pub fn submit(
        &mut self,
        registry: &Registry,
        token: ContextToken,
        op: Operation,
    ) -> Result<RequestId> {
        self.prune(registry)?;
        let c = self.current(registry, token)?;
        if op.storage() && !registry.has_permission(&c.key, Permission::Storage) {
            return Err(ApiError::PermissionDenied);
        }
        if c.outstanding >= MAX_CONTEXT_REQUESTS || self.queue.len() >= MAX_REQUESTS {
            return Err(ApiError::Busy);
        }
        let charge = op.charge()?;
        if self
            .buffered
            .checked_add(charge)
            .is_none_or(|n| n > MAX_BUFFERED)
        {
            return Err(ApiError::Busy);
        }
        let id = RequestId(self.next_request);
        self.next_request = self.next_request.checked_add(1).ok_or(ApiError::Quota)?;
        self.contexts
            .get_mut(&token)
            .ok_or(ApiError::StaleContext)?
            .outstanding += 1;
        self.buffered += charge;
        self.queue.push_back(Request {
            id,
            sender: token,
            op,
            charge,
        });
        Ok(id)
    }
    pub fn poll(&mut self, registry: &Registry, token: ContextToken) -> Result<Option<Event>> {
        self.prune(registry)?;
        self.current(registry, token)?;
        let c = self
            .contexts
            .get_mut(&token)
            .ok_or(ApiError::StaleContext)?;
        let Some((e, charge)) = c.events.pop_front() else {
            return Ok(None);
        };
        self.buffered -= charge;
        if matches!(e, Event::Completed { .. }) {
            c.outstanding = c.outstanding.saturating_sub(1);
        }
        Ok(Some(e))
    }
    pub fn detach(&mut self, token: ContextToken) {
        if let Some(c) = self.contexts.remove(&token) {
            c.lifetime.retire();
            self.buffered -= c.events.iter().map(|(_, n)| *n).sum::<usize>();
            self.queue.retain(|r| {
                if r.sender == token {
                    self.buffered -= r.charge;
                    false
                } else {
                    true
                }
            });
            let cancelled = self
                .pending
                .iter()
                .filter(|(_, p)| p.sender == token)
                .map(|(id, _)| *id)
                .collect::<BTreeSet<_>>();
            self.pending.retain(|_, p| {
                p.recipients.remove(&token);
                p.sender != token
            });
            for other in self.contexts.values_mut() {
                other.events.retain(|(e, charge)| {
                    if matches!(e, Event::Message { request,.. } if cancelled.contains(request)) {
                        self.buffered -= *charge;
                        false
                    } else {
                        true
                    }
                });
            }
        }
    }
    fn prune(&mut self, registry: &Registry) -> Result<()> {
        self.verify_registry(registry)?;
        let stale = self
            .contexts
            .iter()
            .filter(|(_, c)| {
                !c.lifetime.alive()
                    || !registry.is_current(&c.key)
                    || registry.installation_epoch(&c.key) != Some(c.epoch)
            })
            .map(|(k, _)| *k)
            .collect::<Vec<_>>();
        for token in stale {
            self.detach(token);
        }
        self.storage.retain(|p, s| {
            let alive = registry
                .current_key(&p.id)
                .and_then(|key| registry.installation_epoch(&key))
                == Some(p.epoch);
            if !alive {
                self.total_storage_bytes -= s.bytes;
                self.total_storage_charge -= s.charge;
            }
            alive
        });
        Ok(())
    }
    fn push_events(&mut self, events: Vec<(ContextToken, Event)>) -> Result<()> {
        let mut counts = BTreeMap::new();
        let mut total = self.buffered;
        let mut ready = Vec::new();
        for (t, e) in events {
            let c = self.contexts.get(&t).ok_or(ApiError::StaleContext)?;
            let n = counts.entry(t).or_insert(c.events.len());
            *n += 1;
            if *n > MAX_CONTEXT_EVENTS {
                return Err(ApiError::Busy);
            }
            let charge = charge_json(&e.wire(), MAX_EVENT_BYTES)?;
            total = total
                .checked_add(charge)
                .filter(|n| *n <= MAX_BUFFERED)
                .ok_or(ApiError::Busy)?;
            ready.push((t, e, charge));
        }
        // All capacity checks precede any mutation/fanout.
        for (t, e, charge) in ready {
            self.contexts
                .get_mut(&t)
                .ok_or(ApiError::StaleContext)?
                .events
                .push_back((e, charge));
        }
        self.buffered = total;
        Ok(())
    }
    fn complete(
        sender: ContextToken,
        id: RequestId,
        result: std::result::Result<Value, ApiError>,
    ) -> Prepared {
        Prepared {
            events: vec![(
                sender,
                Event::Completed {
                    request: id,
                    result,
                },
            )],
            effect: Effect::None,
        }
    }
    fn prepare(&self, registry: &Registry, r: &Request) -> Result<Prepared> {
        let c = self.current(registry, r.sender)?;
        let partition = Partition {
            id: c.key.id().clone(),
            epoch: c.epoch,
        };
        if r.op.storage() && !registry.has_permission(&c.key, Permission::Storage) {
            return Err(ApiError::PermissionDenied);
        }
        if let Operation::SendMessage(message) = &r.op {
            if self.pending.len() >= MAX_PENDING_MESSAGES {
                return Err(ApiError::Busy);
            }
            let recipients = self
                .contexts
                .iter()
                .filter(|(token, other)| {
                    **token != r.sender
                        && other.key == c.key
                        && other.message_listener
                        && other.identity.kind != ContextKind::ContentScript
                        && registry.is_current(&other.key)
                })
                .map(|(token, _)| *token)
                .collect::<BTreeSet<_>>();
            if recipients.is_empty() {
                return Err(ApiError::NoReceiver);
            }
            let events = recipients
                .iter()
                .map(|t| {
                    (
                        *t,
                        Event::Message {
                            request: r.id,
                            sender_id: partition.id.clone(),
                            message: message.clone(),
                        },
                    )
                })
                .collect();
            let deadline = self
                .clock
                .checked_add(MESSAGE_TIMEOUT_MS)
                .ok_or(ApiError::InvalidClock)?;
            return Ok(Prepared {
                events,
                effect: Effect::Message {
                    request: r.id,
                    pending: Pending {
                        sender: r.sender,
                        recipients,
                        deadline,
                    },
                },
            });
        }
        let old = self.storage.get(&partition);
        if let Operation::StorageGet { keys, defaults } = &r.op {
            let mut result = Map::new();
            if let Some(keys) = keys {
                let mut selected_bytes = 0usize;
                let unique = keys.iter().collect::<BTreeSet<_>>();
                for key in unique {
                    if let Some(entry) = old.and_then(|s| s.values.get(key)) {
                        selected_bytes = selected_bytes
                            .checked_add(entry.bytes)
                            .filter(|n| *n <= MAX_EVENT_BYTES)
                            .ok_or(ApiError::Quota)?;
                    } else if let Some(value) = defaults.get(key) {
                        selected_bytes = selected_bytes
                            .checked_add(
                                serde_json::to_vec(value)
                                    .map_err(|_| ApiError::InvalidRequest)?
                                    .len()
                                    + key.len(),
                            )
                            .filter(|n| *n <= MAX_EVENT_BYTES)
                            .ok_or(ApiError::Quota)?;
                    }
                    if let Some(v) = old
                        .and_then(|s| s.values.get(key))
                        .map(|v| &v.value)
                        .or_else(|| defaults.get(key))
                    {
                        result.insert(key.clone(), v.clone());
                    }
                }
            } else if let Some(old) = old {
                // Refuse oversized response before cloning full local store.
                if old.bytes > MAX_EVENT_BYTES {
                    return Err(ApiError::Quota);
                }
                for (k, v) in &old.values {
                    result.insert(k.clone(), v.value.clone());
                }
            }
            return Ok(Self::complete(r.sender, r.id, Ok(Value::Object(result))));
        }
        let mut replacements = BTreeMap::new();
        match &r.op {
            Operation::StorageSet(items) => {
                for (k, v) in items {
                    replacements.insert(k.clone(), Some(Stored::new(k, v.clone())?));
                }
            }
            Operation::StorageRemove(keys) => {
                for k in keys {
                    replacements.insert(k.clone(), None);
                }
            }
            Operation::StorageClear => {
                if let Some(o) = old {
                    // Large clear is allowed without listeners, but change fanout
                    // remains bounded; no unbounded old-value clone.
                    for k in o.values.keys() {
                        replacements.insert(k.clone(), None);
                    }
                }
            }
            _ => return Err(ApiError::InvalidRequest),
        }
        let listeners = self
            .contexts
            .iter()
            .filter(|(_, t)| {
                t.key == c.key
                    && t.storage_listener
                    && registry.has_permission(&t.key, Permission::Storage)
            })
            .map(|(t, _)| *t)
            .collect::<Vec<_>>();
        let mut bytes = old.map_or(0, |s| s.bytes);
        let mut charge = old.map_or(0, |s| s.charge);
        let mut keys = old.map_or(0, |s| s.values.len());
        let mut changes = Map::new();
        let mut change_charge = 0usize;
        for (k, new) in &replacements {
            let prev = old.and_then(|s| s.values.get(k));
            if prev.map(|v| &v.value) == new.as_ref().map(|v| &v.value) {
                continue;
            }
            if let Some(v) = prev {
                bytes -= v.bytes;
                charge -= v.charge;
                keys -= 1;
            }
            if let Some(v) = new {
                bytes = bytes.checked_add(v.bytes).ok_or(ApiError::Quota)?;
                charge = charge.checked_add(v.charge).ok_or(ApiError::Quota)?;
                keys += 1;
            }
            if !listeners.is_empty() {
                let added = prev.map_or(0, |v| v.charge)
                    + new.as_ref().map_or(0, |v| v.charge)
                    + k.len()
                    + 128;
                change_charge = change_charge
                    .checked_add(added)
                    .filter(|n| *n <= MAX_BUFFERED)
                    .ok_or(ApiError::Quota)?;
                let mut item = Map::new();
                if let Some(v) = prev {
                    item.insert("oldValue".into(), v.value.clone());
                }
                if let Some(v) = new {
                    item.insert("newValue".into(), v.value.clone());
                }
                changes.insert(k.clone(), Value::Object(item));
            }
        }
        if (old.is_none() && keys > 0 && self.storage.len() >= MAX_STORAGE_PARTITIONS)
            || keys > MAX_STORAGE_KEYS
            || bytes > LOCAL_QUOTA_BYTES
            || self.total_storage_bytes - old.map_or(0, |s| s.bytes) + bytes > TOTAL_STORAGE_BYTES
            || self.total_storage_charge - old.map_or(0, |s| s.charge) + charge
                > STORAGE_MEMORY_CHARGE
        {
            return Err(ApiError::Quota);
        }
        let mut result = Self::complete(r.sender, r.id, Ok(Value::Null));
        if !changes.is_empty() {
            // Validate one event and aggregate fanout before cloning it.
            let e = Event::StorageChanged { changes };
            let n = charge_json(&e.wire(), MAX_EVENT_BYTES)?;
            if n.checked_mul(listeners.len())
                .is_none_or(|n| n > MAX_BUFFERED)
            {
                return Err(ApiError::Quota);
            }
            result
                .events
                .extend(listeners.into_iter().map(|t| (t, e.clone())));
        }
        result.effect = Effect::Storage {
            partition,
            replacement: replacements,
            bytes,
            charge,
        };
        Ok(result)
    }
    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Message { request, pending } => {
                self.pending.insert(request, pending);
            }
            Effect::Storage {
                partition,
                replacement,
                bytes,
                charge,
            } => {
                let s = self.storage.entry(partition.clone()).or_default();
                self.total_storage_bytes = self.total_storage_bytes - s.bytes + bytes;
                self.total_storage_charge = self.total_storage_charge - s.charge + charge;
                for (k, v) in replacement {
                    if let Some(v) = v {
                        s.values.insert(k, v);
                    } else {
                        s.values.remove(&k);
                    }
                }
                s.bytes = bytes;
                s.charge = charge;
                if s.values.is_empty() {
                    self.storage.remove(&partition);
                }
            }
        }
    }
    /// Host monotonic time only; at most 128 work items in a turn.
    pub fn pump(&mut self, registry: &Registry, now_ms: u64, max_requests: usize) -> Result<usize> {
        self.verify_registry(registry)?;
        if now_ms < self.clock {
            return Err(ApiError::InvalidClock);
        }
        self.clock = now_ms;
        self.prune(registry)?;
        let expired = self
            .pending
            .iter()
            .filter(|(_, p)| p.deadline <= now_ms || p.recipients.is_empty())
            .map(|(k, _)| *k)
            .collect::<Vec<_>>();
        for id in expired {
            let p = &self.pending[&id];
            let result = if p.recipients.is_empty() {
                Ok(Value::Null)
            } else {
                Err(ApiError::MessageTimeout)
            };
            if self
                .push_events(Self::complete(p.sender, id, result).events)
                .is_ok()
            {
                self.pending.remove(&id);
            }
        }
        let mut processed = 0;
        for _ in 0..max_requests.min(MAX_REQUESTS) {
            let Some(r) = self.queue.pop_front() else {
                break;
            };
            self.buffered -= r.charge;
            let Prepared { events, effect } = self
                .prepare(registry, &r)
                .unwrap_or_else(|e| Self::complete(r.sender, r.id, Err(e)));
            match self.push_events(events) {
                Ok(()) => self.apply(effect),
                Err(err) => {
                    // A storage update or message fanout never partly applies.
                    if self
                        .push_events(Self::complete(r.sender, r.id, Err(err)).events)
                        .is_err()
                    {
                        self.buffered += r.charge;
                        self.queue.push_front(r);
                        break;
                    }
                }
            }
            processed += 1;
        }
        Ok(processed)
    }
    /// First actual eligible recipient response wins. A stale/foreign token
    /// cannot settle another extension's pending Promise.
    pub fn respond(
        &mut self,
        registry: &Registry,
        token: ContextToken,
        id: RequestId,
        value: Value,
    ) -> Result<bool> {
        self.prune(registry)?;
        self.current(registry, token)?;
        charge_json(&value, MAX_REQUEST_BYTES)?;
        let Some(p) = self.pending.get(&id) else {
            return Ok(false);
        };
        if !p.recipients.contains(&token) || p.deadline <= self.clock {
            return Err(ApiError::StaleContext);
        }
        let sender = p.sender;
        self.push_events(Self::complete(sender, id, Ok(value)).events)?;
        self.pending.remove(&id);
        Ok(true)
    }
    pub fn decline(
        &mut self,
        registry: &Registry,
        token: ContextToken,
        id: RequestId,
    ) -> Result<bool> {
        self.prune(registry)?;
        self.current(registry, token)?;
        let Some(p) = self.pending.get_mut(&id) else {
            return Ok(false);
        };
        if p.deadline <= self.clock || !p.recipients.remove(&token) {
            return Err(ApiError::StaleContext);
        }
        Ok(true)
    }
    pub fn storage_usage(&mut self, registry: &Registry, token: ContextToken) -> Result<usize> {
        self.prune(registry)?;
        let c = self.current(registry, token)?;
        if !registry.has_permission(&c.key, Permission::Storage) {
            return Err(ApiError::PermissionDenied);
        }
        Ok(self
            .storage
            .get(&Partition {
                id: c.key.id().clone(),
                epoch: c.epoch,
            })
            .map_or(0, |s| s.bytes))
    }
    /// Trusted host persistence only. Byte snapshot carries exact installed
    /// incarnation, never an arbitrary filesystem path accessible to script.
    pub fn snapshot(&mut self, registry: &Registry) -> Result<Vec<u8>> {
        self.prune(registry)?;
        let rows=self.storage.iter().map(|(p,s)|json!({"id":p.id.as_str(),"epoch":p.epoch,"entries":s.values.iter().map(|(k,v)|json!([k,v.value])).collect::<Vec<_>>() })).collect::<Vec<_>>();
        let bytes = serde_json::to_vec(
            &json!({"version":1,"process_scope":process_scope()?,"partitions":rows}),
        )
        .map_err(|_| ApiError::InvalidSnapshot)?;
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(ApiError::Quota);
        }
        Ok(bytes)
    }
    pub fn restore(&mut self, registry: &Registry, bytes: &[u8]) -> Result<()> {
        self.verify_registry(registry)?;
        if !self.contexts.is_empty()
            || !self.queue.is_empty()
            || !self.pending.is_empty()
            || !self.storage.is_empty()
            || bytes.len() > MAX_SNAPSHOT_BYTES
        {
            return Err(ApiError::InvalidSnapshot);
        }
        let raw: Value = serde_json::from_slice(bytes).map_err(|_| ApiError::InvalidSnapshot)?;
        let scope = process_scope()?;
        let root = raw
            .as_object()
            .filter(|o| {
                o.len() == 3
                    && o.get("version").and_then(Value::as_u64) == Some(1)
                    && o.get("process_scope").and_then(Value::as_str) == Some(scope)
            })
            .ok_or(ApiError::InvalidSnapshot)?;
        let rows = root
            .get("partitions")
            .and_then(Value::as_array)
            .filter(|v| v.len() <= MAX_STORAGE_PARTITIONS)
            .ok_or(ApiError::InvalidSnapshot)?;
        let mut storage = BTreeMap::new();
        let mut total_bytes = 0usize;
        let mut total_charge = 0usize;
        for row in rows {
            let o = row
                .as_object()
                .filter(|v| v.len() == 3)
                .ok_or(ApiError::InvalidSnapshot)?;
            let id = ExtensionId::parse(
                o.get("id")
                    .and_then(Value::as_str)
                    .ok_or(ApiError::InvalidSnapshot)?,
            )
            .map_err(|_| ApiError::InvalidSnapshot)?;
            let epoch = o
                .get("epoch")
                .and_then(Value::as_u64)
                .filter(|n| *n > 0)
                .ok_or(ApiError::InvalidSnapshot)?;
            let key = registry.current_key(&id).ok_or(ApiError::InvalidSnapshot)?;
            if registry.installation_epoch(&key) != Some(epoch) {
                return Err(ApiError::InvalidSnapshot);
            }
            let entries = o
                .get("entries")
                .and_then(Value::as_array)
                .filter(|v| v.len() <= MAX_STORAGE_KEYS)
                .ok_or(ApiError::InvalidSnapshot)?;
            let mut s = Storage::default();
            for entry in entries {
                let a = entry
                    .as_array()
                    .filter(|v| v.len() == 2)
                    .ok_or(ApiError::InvalidSnapshot)?;
                let k = a[0].as_str().ok_or(ApiError::InvalidSnapshot)?;
                let v = Stored::new(k, a[1].clone()).map_err(|_| ApiError::InvalidSnapshot)?;
                s.bytes = s
                    .bytes
                    .checked_add(v.bytes)
                    .filter(|n| *n <= LOCAL_QUOTA_BYTES)
                    .ok_or(ApiError::Quota)?;
                s.charge = s
                    .charge
                    .checked_add(v.charge)
                    .filter(|n| *n <= STORAGE_MEMORY_CHARGE)
                    .ok_or(ApiError::Quota)?;
                if s.values.insert(k.to_owned(), v).is_some() {
                    return Err(ApiError::InvalidSnapshot);
                }
            }
            total_bytes = total_bytes
                .checked_add(s.bytes)
                .filter(|n| *n <= TOTAL_STORAGE_BYTES)
                .ok_or(ApiError::Quota)?;
            total_charge = total_charge
                .checked_add(s.charge)
                .filter(|n| *n <= STORAGE_MEMORY_CHARGE)
                .ok_or(ApiError::Quota)?;
            if storage.insert(Partition { id, epoch }, s).is_some() {
                return Err(ApiError::InvalidSnapshot);
            }
        }
        // Commit only after every partition and quota was validated.
        self.storage = storage;
        self.total_storage_bytes = total_bytes;
        self.total_storage_charge = total_charge;
        Ok(())
    }
}

#[cfg(feature = "trusted-fixture")]
pub mod trusted_fixture;
