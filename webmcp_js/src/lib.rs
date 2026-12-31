//! Actual retained QuickJS callback bridge, for explicitly approved local
//! fixtures only. No WebIDL/Promise claim, remote pages or JS approval path.
//! The existing Registry remains the only authorization/lifecycle authority.
use serde_json::Value;
use space_browser_js::{
    CallbackId, DocumentKey, Error as JsRuntimeError, Origin as RealmOrigin, Realm, ResultValue,
    engine::{self, Ctx, Exception, Function, Object, Value as JsValue, function::Func},
};
use space_browser_webmcp::{
    Annotations, DocumentHandle, Error as RegistryError, Execution, ExecutionId, FailureEnvelope,
    FailureKind, ProviderId, ProviderLifetime, Registry, ResultEnvelope, ToolHandle, ToolSpec,
    schema::{MAX_VALUE_BYTES, Schema, bounded_value},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
pub type SharedRegistry = Rc<RefCell<Registry>>;
pub const FIXTURE_GLOBAL: &str = "spaceBrowserFixture";
const MAX_CANCEL_NOTICES: usize = 256;
// Dedicated host-internal namespace; exact tool/document checked again at dispatch.
static NEXT_PROVIDER: AtomicU64 = AtomicU64::new(1u64 << 63);
fn next_provider() -> Option<ProviderId> {
    let mut n = NEXT_PROVIDER.load(Ordering::Relaxed);
    loop {
        let next = n.checked_add(1)?;
        match NEXT_PROVIDER.compare_exchange_weak(n, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Some(ProviderId(n)),
            Err(actual) => n = actual,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Registry(RegistryError),
    Runtime(JsRuntimeError),
    WrongRealm,
    StaleBinding,
    NotOwned,
    Busy,
    Limit,
}
impl From<RegistryError> for Error {
    fn from(x: RegistryError) -> Self {
        Self::Registry(x)
    }
}
impl From<JsRuntimeError> for Error {
    fn from(x: JsRuntimeError) -> Self {
        Self::Runtime(x)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WebMCP fixture bridge: {self:?}")
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Debug, PartialEq)]
pub enum DispatchOutcome {
    Completed(ResultEnvelope),
    Failed(FailureEnvelope),
}
#[derive(Clone, Copy, Debug)]
struct Retained {
    tool: ToolHandle,
    provider: ProviderId,
    callback: CallbackId,
}
#[derive(Default)]
struct State {
    next: u32,
    tools: BTreeMap<u32, Retained>,
    cancelled: BTreeSet<ExecutionId>,
}
/// Owns the association with one EXISTING realm, not another runtime or
/// registry. Native host must serialize realm work and registry mutations.
pub struct FixtureBinding {
    registry: SharedRegistry,
    document: DocumentHandle,
    key: DocumentKey,
    lifetime: ProviderLifetime,
    state: Rc<RefCell<State>>,
}
fn fail(ctx: &Ctx<'_>, message: &str) -> engine::Error {
    Exception::throw_message(ctx, message)
}
fn spec(value: Value) -> std::result::Result<ToolSpec, &'static str> {
    bounded_value(&value).map_err(|_| "invalid or oversized tool metadata")?;
    let o = value.as_object().ok_or("tool metadata must be an object")?;
    let allowed = [
        "name",
        "description",
        "inputSchema",
        "outputSchema",
        "annotations",
    ];
    if o.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err("unknown fixture tool metadata field");
    }
    let name = o
        .get("name")
        .and_then(Value::as_str)
        .ok_or("tool name required")?
        .to_owned();
    let description = o
        .get("description")
        .and_then(Value::as_str)
        .ok_or("tool description required")?
        .to_owned();
    let input_schema =
        Schema::compile(o.get("inputSchema").ok_or("input schema required")?.clone())
            .map_err(|_| "unsupported input schema")?;
    let output_schema = o
        .get("outputSchema")
        .map(|v| Schema::compile(v.clone()).map_err(|_| "unsupported output schema"))
        .transpose()?;
    let mut annotations = Annotations::default();
    if let Some(a) = o.get("annotations") {
        let a = a.as_object().ok_or("annotations must be an object")?;
        for (k, v) in a {
            let b = v.as_bool().ok_or("annotations must be booleans")?;
            match k.as_str() {
                "readOnlyHint" => annotations.read_only_hint = b,
                "untrustedContentHint" => annotations.untrusted_content_hint = b,
                "requiresUserConfirmation" => annotations.requires_user_confirmation = b,
                _ => return Err("unknown tool annotation"),
            }
        }
    }
    Ok(ToolSpec {
        name,
        description,
        input_schema,
        output_schema,
        annotations,
        exposed_to_origins: BTreeSet::new(),
        composed_under_ancestor_origins: BTreeSet::new(),
    })
}
fn registry_error(e: RegistryError) -> &'static str {
    match e {
        RegistryError::DuplicateName => "duplicate tool name",
        RegistryError::Limit => "tool registry limit",
        RegistryError::StaleDocument | RegistryError::StaleTool => "stale fixture document",
        RegistryError::InvalidDefinition => "invalid tool definition",
        _ => "fixture tool registration rejected",
    }
}
impl FixtureBinding {
    /// Install only on an explicitly host-approved existing local fixture realm.
    /// The realm key must exactly match registry generation, frame AND local
    /// identity; no website origin or detached realm may register via this bridge.
    pub fn install(
        registry: SharedRegistry,
        document: DocumentHandle,
        realm: &mut Realm,
    ) -> Result<Self> {
        let key = {
            let r = registry.try_borrow().map_err(|_| Error::Busy)?;
            let origin = r.origin(document)?;
            if !origin.is_fixture() {
                return Err(Error::WrongRealm);
            }
            let name = origin
                .as_str()
                .strip_prefix("local:")
                .ok_or(Error::WrongRealm)?;
            DocumentKey::new(
                document.frame().0,
                document.generation(),
                RealmOrigin::fixture(name)?,
            )?
        };
        if realm.key() != &key || realm.poisoned() || realm.cancellation().cancelled() {
            return Err(Error::WrongRealm);
        }
        let lifetime = ProviderLifetime::default();
        let state = Rc::new(RefCell::new(State::default()));
        let r = registry.clone();
        let s = state.clone();
        let guard = lifetime.clone();
        let result = realm.install_binding(&key, move |ctx, registrar| {
            let existing: JsValue = ctx.globals().get(FIXTURE_GLOBAL)?;
            if !existing.is_undefined() {
                return Err(fail(&ctx, "fixture binding already installed"));
            }
            let object = Object::new(ctx.clone())?;
            let reg = r.clone();
            let st = s.clone();
            let live = guard.clone();
            let callbacks = registrar.clone();
            object.set(
                "registerTool",
                Func::from(
                    move |metadata: JsValue<'_>, function: Function<'_>| -> engine::Result<u32> {
                        let owner = metadata.ctx().clone();
                        let function_ctx = function.ctx().clone();
                        if !live.alive() {
                            return Err(fail(&owner, "retired fixture binding"));
                        }
                        // Charge before metadata serialization, which may call local getters/toJSON.
                        callbacks
                            .charge(&owner)
                            .map_err(|_| fail(&owner, "fixture callback budget exhausted"))?;
                        let encoded = owner
                            .json_stringify(metadata)?
                            .ok_or_else(|| fail(&owner, "invalid tool metadata"))?
                            .to_string()?;
                        if encoded.len() > MAX_VALUE_BYTES {
                            return Err(fail(&owner, "tool metadata too large"));
                        }
                        let value: Value = serde_json::from_str(&encoded)
                            .map_err(|_| fail(&owner, "invalid JSON tool metadata"))?;
                        let spec = spec(value).map_err(|m| fail(&owner, m))?;
                        let provider = next_provider()
                            .ok_or_else(|| fail(&owner, "provider identity budget exhausted"))?;
                        let mut entries = st
                            .try_borrow_mut()
                            .map_err(|_| fail(&owner, "fixture binding busy"))?;
                        let next = entries.next.checked_add(1).ok_or_else(|| {
                            fail(&owner, "registration identity budget exhausted")
                        })?;
                        let mut registry = reg
                            .try_borrow_mut()
                            .map_err(|_| fail(&owner, "registry busy"))?;
                        // Retain the actual callable from this realm; rollback immediately if
                        // authoritative registration rejects its metadata/name/document.
                        let callback = callbacks
                            .retain(&function_ctx, function)
                            .map_err(|_| fail(&owner, "callback retention rejected"))?;
                        let tool =
                            match registry.register_guarded(document, spec, provider, live.clone())
                            {
                                Ok(t) => t,
                                Err(e) => {
                                    callbacks.remove(callback);
                                    return Err(fail(&owner, registry_error(e)));
                                }
                            };
                        entries.next = next;
                        entries.tools.insert(
                            next,
                            Retained {
                                tool,
                                provider,
                                callback,
                            },
                        );
                        Ok(next)
                    },
                ),
            )?;
            let reg = r;
            let st = s;
            let live = guard;
            let callbacks = registrar;
            object.set(
                "unregisterTool",
                Func::from(move |ctx: Ctx<'_>, token: u32| -> engine::Result<bool> {
                    if !live.alive() {
                        return Ok(false);
                    }
                    callbacks
                        .charge(&ctx)
                        .map_err(|_| fail(&ctx, "fixture callback budget exhausted"))?;
                    let mut state = st
                        .try_borrow_mut()
                        .map_err(|_| fail(&ctx, "fixture binding busy"))?;
                    let Some(entry) = state.tools.get(&token).copied() else {
                        return Ok(false);
                    };
                    if state.cancelled.len() + space_browser_webmcp::MAX_PENDING
                        > MAX_CANCEL_NOTICES
                    {
                        return Err(fail(&ctx, "host must drain cancellation notices"));
                    }
                    let mut registry = reg
                        .try_borrow_mut()
                        .map_err(|_| fail(&ctx, "registry busy"))?;
                    match registry.unregister(document, entry.tool) {
                        Ok(cancelled) => {
                            state.cancelled.extend(cancelled);
                            state.tools.remove(&token);
                            callbacks.remove(entry.callback);
                            Ok(true)
                        }
                        Err(RegistryError::StaleDocument | RegistryError::StaleTool) => {
                            state.tools.remove(&token);
                            callbacks.remove(entry.callback);
                            Ok(false)
                        }
                        Err(e) => Err(fail(&ctx, registry_error(e))),
                    }
                }),
            )?;
            ctx.globals().set(FIXTURE_GLOBAL, object)?;
            Ok(())
        });
        if let Err(e) = result {
            lifetime.retire();
            realm.cancellation().cancel();
            if let Ok(mut r) = registry.try_borrow_mut() {
                let _ = r.close(document);
            }
            return Err(e.into());
        }
        Ok(Self {
            registry,
            document,
            key,
            lifetime,
            state,
        })
    }
    pub fn document(&self) -> DocumentHandle {
        self.document
    }
    pub fn active(&self) -> bool {
        self.lifetime.alive()
    }
    fn verify(&self, realm: &Realm) -> Result<()> {
        if !self.lifetime.alive() {
            return Err(Error::StaleBinding);
        }
        if realm.key() != &self.key {
            return Err(Error::WrongRealm);
        }
        self.registry
            .try_borrow()
            .map_err(|_| Error::Busy)?
            .origin(self.document)?;
        if realm.cancellation().cancelled() {
            return Err(Error::Runtime(JsRuntimeError::Cancelled));
        }
        if realm.poisoned() {
            return Err(Error::Runtime(JsRuntimeError::Poisoned));
        }
        Ok(())
    }
    /// Trusted local fixture source only. Never exposed by remote agent
    /// protocol. Any failed JS turn retires the document, including registrations
    /// performed earlier during the failed turn.
    pub fn evaluate_fixture(&mut self, realm: &mut Realm, source: &str) -> Result<ResultValue> {
        if let Err(e) = self.verify(realm) {
            if matches!(
                e,
                Error::Runtime(JsRuntimeError::Poisoned | JsRuntimeError::Cancelled)
                    | Error::Registry(RegistryError::StaleDocument)
            ) && realm.key() == &self.key
            {
                let _ = self.retire_realm(realm);
            }
            return Err(e);
        }
        match realm.evaluate(&self.key, source) {
            Ok(v) => Ok(v),
            Err(e) => {
                let _ = self.retire_realm(realm);
                Err(e.into())
            }
        }
    }
    pub fn take_cancelled(&self) -> Vec<ExecutionId> {
        std::mem::take(&mut self.state.borrow_mut().cancelled)
            .into_iter()
            .collect()
    }
    /// Host unregister/navigation may invalidate tools without a JS call.
    /// Prune exact stale callback identities; never evaluate source to restore.
    pub fn reconcile(&mut self, realm: &mut Realm) -> Result<()> {
        if let Err(e) = self.verify(realm) {
            if matches!(
                e,
                Error::Runtime(JsRuntimeError::Poisoned | JsRuntimeError::Cancelled)
                    | Error::Registry(RegistryError::StaleDocument)
            ) && realm.key() == &self.key
            {
                let _ = self.retire_realm(realm);
            }
            return Err(e);
        }
        let dead = {
            let r = self.registry.try_borrow().map_err(|_| Error::Busy)?;
            self.state
                .borrow()
                .tools
                .iter()
                .filter(|(_, e)| !r.is_registered(e.tool))
                .map(|(&id, e)| (id, *e))
                .collect::<Vec<_>>()
        };
        for (id, e) in dead {
            realm.remove_callback(&self.key, e.callback)?;
            self.state.borrow_mut().tools.remove(&id);
        }
        Ok(())
    }

    /// Dispatch an actual retained function only after Registry::begin. The
    /// one-shot claim is authoritative; a cloned/stale Execution cannot run.
    /// The supplied clock is trusted host monotonic time, not an RPC parameter.
    pub fn dispatch(
        &mut self,
        realm: &mut Realm,
        execution: &Execution,
        now_ms: u64,
    ) -> Result<DispatchOutcome> {
        if let Err(e) = self.verify(realm) {
            if matches!(
                e,
                Error::Runtime(JsRuntimeError::Poisoned | JsRuntimeError::Cancelled)
                    | Error::Registry(RegistryError::StaleDocument)
            ) && realm.key() == &self.key
            {
                let _ = self.retire_realm(realm);
            }
            return Err(e);
        }
        if execution.tool().document() != self.document {
            return Err(Error::NotOwned);
        }
        let entry = self
            .state
            .try_borrow()
            .map_err(|_| Error::Busy)?
            .tools
            .values()
            .find(|e| e.tool == execution.tool() && e.provider == execution.provider())
            .copied()
            .ok_or(Error::NotOwned)?;
        let actual = self
            .registry
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?
            .claim_dispatch(execution.id(), entry.provider, now_ms)?;
        if actual.tool() != entry.tool || actual.provider() != entry.provider {
            return Err(Error::NotOwned);
        }
        let remaining = Duration::from_millis(actual.deadline_ms().saturating_sub(now_ms));
        let start = Instant::now();
        // No registry/state RefCell borrow is held across actual JavaScript. JS
        // may register/unregister tools in its own document while callback runs.
        let value =
            realm.invoke_callback_bounded(&self.key, entry.callback, actual.input(), remaining);
        let millis = start.elapsed().as_nanos().div_ceil(1_000_000);
        let finished = now_ms.saturating_add(u64::try_from(millis).unwrap_or(u64::MAX));
        match value {
            Ok(ResultValue::Json(v)) => {
                let result = self
                    .registry
                    .try_borrow_mut()
                    .map_err(|_| Error::Busy)?
                    .finish(actual.id(), entry.provider, v, finished)?;
                Ok(DispatchOutcome::Completed(result))
            }
            Ok(ResultValue::Undefined) => {
                // JSON-only fixture subset; never silently coerce undefined to null.
                let result = self
                    .registry
                    .try_borrow_mut()
                    .map_err(|_| Error::Busy)?
                    .reject(
                        actual.id(),
                        entry.provider,
                        FailureKind::ProviderRejected,
                        finished,
                    )?;
                Ok(DispatchOutcome::Failed(result))
            }
            Err(e) => {
                let kind = match e {
                    JsRuntimeError::Deadline
                    | JsRuntimeError::Cancelled
                    | JsRuntimeError::Poisoned => FailureKind::ProviderAborted,
                    JsRuntimeError::UnknownCallback
                    | JsRuntimeError::StaleDocument
                    | JsRuntimeError::Identity => FailureKind::ProviderUnavailable,
                    _ => FailureKind::ScriptException,
                };
                let result = self
                    .registry
                    .try_borrow_mut()
                    .map_err(|_| Error::Busy)?
                    .reject(actual.id(), entry.provider, kind, finished);
                // Failed JS turn poisons its realm. Revoke the whole document's registry,
                // including other outstanding calls and registrations made in that turn.
                let _ = self.retire_realm(realm);
                Ok(DispatchOutcome::Failed(result?))
            }
        }
    }
    /// Host calls on actual document teardown/engine failure. Dead guard hides
    /// registrations even if registry is temporarily borrowed by host.
    pub fn retire_realm(&mut self, realm: &mut Realm) -> Result<Vec<ExecutionId>> {
        if realm.key() != &self.key {
            return Err(Error::WrongRealm);
        }
        self.lifetime.retire();
        realm.cancellation().cancel();
        let ids = match self
            .registry
            .try_borrow_mut()
            .map_err(|_| Error::Busy)?
            .close(self.document)
        {
            Ok(v) => v,
            Err(RegistryError::StaleDocument) => vec![],
            Err(e) => return Err(e.into()),
        };
        let mut state = self.state.try_borrow_mut().map_err(|_| Error::Busy)?;
        state.tools.clear();
        state.cancelled.extend(ids.iter().copied());
        Ok(ids)
    }
    /// Optional explicit removal while the owning realm is alive. Registry
    /// entries are retired before removing actual callback objects. It does not
    /// close other native providers in the same still-active document.
    pub fn detach(&mut self, realm: &mut Realm) -> Result<Vec<ExecutionId>> {
        if realm.key() != &self.key {
            return Err(Error::WrongRealm);
        }
        self.lifetime.retire();
        let entries = self
            .state
            .try_borrow()
            .map_err(|_| Error::Busy)?
            .tools
            .values()
            .copied()
            .collect::<Vec<_>>();
        let mut cancelled = Vec::new();
        {
            let mut r = self.registry.try_borrow_mut().map_err(|_| Error::Busy)?;
            for e in &entries {
                match r.unregister(self.document, e.tool) {
                    Ok(mut ids) => cancelled.append(&mut ids),
                    Err(RegistryError::StaleTool | RegistryError::StaleDocument) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        for e in &entries {
            let _ = realm.remove_callback(&self.key, e.callback);
        }
        let mut state = self.state.try_borrow_mut().map_err(|_| Error::Busy)?;
        state.tools.clear();
        state.cancelled.extend(cancelled.iter().copied());
        Ok(cancelled)
    }
    pub fn retained_count(&self) -> usize {
        self.state.borrow().tools.len()
    }
}
impl Drop for FixtureBinding {
    fn drop(&mut self) {
        // Liveness guard is independent of registry borrows: even a temporarily
        // borrowed registry cannot expose or dispatch callbacks of a dropped bridge.
        self.lifetime.retire();
        if let (Ok(mut r), Ok(s)) = (self.registry.try_borrow_mut(), self.state.try_borrow()) {
            for entry in s.tools.values() {
                let _ = r.unregister(self.document, entry.tool);
            }
        }
    }
}
#[cfg(test)]
mod tests;
