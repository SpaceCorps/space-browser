//! Browser-internal WebMCP registry. Not a JS API or a remote MCP listener.
//! Only trusted host code may create documents, provider registrations or approvals.
pub mod schema;
use schema::{Schema, SchemaError, bounded_value};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
use url::{Host, Url};
pub const MAX_DOCUMENTS: usize = 32;
pub const MAX_AGENT_SESSIONS: usize = 16;
pub const MAX_TOOLS_PER_DOCUMENT: usize = 64;
pub const MAX_TOOLS_TOTAL: usize = 256;
pub const MAX_REQUESTS: usize = 64;
pub const MAX_PENDING: usize = 16;
pub const MAX_ORIGIN_OPT_INS: usize = 16;
pub const APPROVAL_TTL_MS: u64 = 30_000;
pub const MAX_READY_WAIT_MS: u64 = 10_000;
pub const EXECUTION_TTL_MS: u64 = 60_000;
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Origin(OriginKind);
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum OriginKind {
    Web(String),
    Fixture(String),
}
impl Origin {
    /// Strict origin string, not an arbitrary URL. URL WHATWG canonicalization
    /// handles IDNA/default ports; reject opaque/non-trustworthy origins.
    pub fn web(s: &str) -> Result<Self> {
        if s.len() > 512
            || s.contains('\\')
            || s.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(Error::Origin);
        }
        let (_, suffix) = s.split_once("://").ok_or(Error::Origin)?;
        let raw = suffix.strip_suffix('/').unwrap_or(suffix);
        if raw.is_empty() || raw.contains(['/', '?', '#', '@']) {
            return Err(Error::Origin);
        }
        let u = Url::parse(s).map_err(|_| Error::Origin)?;
        if !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
            || u.path() != "/"
        {
            return Err(Error::Origin);
        }
        let host = u.host().ok_or(Error::Origin)?;
        let trustworthy = match u.scheme() {
            "https" => true,
            "http" => match host {
                Host::Domain(d) => d == "localhost" || d.ends_with(".localhost"),
                Host::Ipv4(a) => a.is_loopback(),
                Host::Ipv6(a) => a.is_loopback(),
            },
            _ => false,
        };
        if !trustworthy {
            return Err(Error::Origin);
        }
        Ok(Self(OriginKind::Web(u.origin().ascii_serialization())))
    }
    /// Separate internal identity for test/local-approved page fixtures; never
    /// represented as a real web origin or accepted as a cross-origin opt-in.
    pub fn fixture(name: &str) -> Result<Self> {
        if !valid_id(name) || name.contains("..") || name.starts_with('.') {
            return Err(Error::Origin);
        }
        Ok(Self(OriginKind::Fixture(format!("local:{name}"))))
    }
    pub fn as_str(&self) -> &str {
        match &self.0 {
            OriginKind::Web(s) | OriginKind::Fixture(s) => s,
        }
    }
    pub fn is_fixture(&self) -> bool {
        matches!(&self.0, OriginKind::Fixture(_))
    }
}
fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct FrameId(pub u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DocumentHandle {
    frame: FrameId,
    serial: u64,
}
impl DocumentHandle {
    pub fn frame(self) -> FrameId {
        self.frame
    }
    pub fn generation(self) -> u64 {
        self.serial
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ToolHandle {
    document: DocumentHandle,
    serial: u64,
}
impl ToolHandle {
    pub fn document(self) -> DocumentHandle {
        self.document
    }
    pub fn registration(self) -> u64 {
        self.serial
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct AgentHandle(u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct RequestId(u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ApprovalId(u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ExecutionId(u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProviderId(pub u64);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Annotations {
    pub read_only_hint: bool,
    pub untrusted_content_hint: bool,
    pub requires_user_confirmation: bool,
}
#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Schema,
    pub output_schema: Option<Schema>,
    pub annotations: Annotations,
    /// Same-origin default. This conservative implementation supports exact web
    /// origins, not wildcard exposure.
    pub exposed_to_origins: BTreeSet<Origin>,
    pub composed_under_ancestor_origins: BTreeSet<Origin>,
}
#[derive(Clone, Debug)]
pub struct ToolView {
    pub handle: ToolHandle,
    pub origin: Origin,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub output_schema: Option<Value>,
    pub annotations: Annotations,
    /// Always true: page metadata/annotations are untrusted claims, not instructions.
    pub untrusted_metadata: bool,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Caller {
    /// Host grants an agent session for exactly one active top-level document.
    Browser(AgentHandle),
    /// In-page discovery explicitly opts into other origins in the same frame
    /// tree; a provider must independently opt in to caller's origin.
    Page {
        document: DocumentHandle,
        from_origins: BTreeSet<Origin>,
    },
}
#[derive(Clone, Debug)]
pub struct ApprovalRequest {
    pub id: RequestId,
    pub caller: Caller,
    pub tool: ToolView,
    pub input: Value,
    pub expires_at_ms: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserDecision {
    Approve,
    Deny,
}
#[derive(Clone, Debug)]
pub struct Execution {
    id: ExecutionId,
    caller: Caller,
    tool: ToolHandle,
    provider: ProviderId,
    origin: Origin,
    input: Value,
    deadline_ms: u64,
}

impl Execution {
    pub fn id(&self) -> ExecutionId {
        self.id
    }
    pub fn caller(&self) -> &Caller {
        &self.caller
    }
    pub fn tool(&self) -> ToolHandle {
        self.tool
    }
    pub fn provider(&self) -> ProviderId {
        self.provider
    }
    pub fn origin(&self) -> &Origin {
        &self.origin
    }
    pub fn input(&self) -> &Value {
        &self.input
    }
    pub fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ResultEnvelope {
    pub execution: ExecutionId,
    pub origin: Origin,
    pub tool: ToolHandle,
    pub value: Value,
    /// Metadata and output are tainted even if page annotation says otherwise.
    pub untrusted_content: bool,
}
/// Provider failure is typed and contains no arbitrary exception or secret.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureKind {
    ProviderRejected,
    ProviderAborted,
    ProviderUnavailable,
    ScriptException,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FailureEnvelope {
    pub execution: ExecutionId,
    pub origin: Origin,
    pub tool: ToolHandle,
    pub kind: FailureKind,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Origin,
    StaleDocument,
    StaleTool,
    InvalidParent,
    DuplicateName,
    InvalidDefinition,
    Limit,
    NotExposed,
    Unauthorized,
    UnknownRequest,
    Expired,
    Denied,
    UnknownExecution,
    AlreadyDispatched,
    ClockRegression,
    Schema(SchemaError),
}
impl From<SchemaError> for Error {
    fn from(v: SchemaError) -> Self {
        Self::Schema(v)
    }
}
pub type Result<T> = std::result::Result<T, Error>;
/// Trusted provider liveness capability. A dropped/retired host realm
/// cannot remain invocable, even if its registry is temporarily borrowed.
/// Host still calls close/unregister to reclaim records and cancellation IDs.
#[derive(Clone, Debug)]
pub struct ProviderLifetime(Arc<AtomicBool>);
impl Default for ProviderLifetime {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
}
impl ProviderLifetime {
    pub fn retire(&self) {
        self.0.store(false, Ordering::Release)
    }
    pub fn alive(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Clone, Debug)]
struct Registered {
    handle: ToolHandle,
    spec: ToolSpec,
    provider: ProviderId,
    lifetime: Option<ProviderLifetime>,
}
#[derive(Debug)]
struct Document {
    handle: DocumentHandle,
    origin: Origin,
    parent: Option<DocumentHandle>,
    composition_allowed: bool,
    ready: bool,
    waiting_deadline: Option<u64>,
    tools: BTreeMap<String, Registered>,
}
#[derive(Clone, Debug)]
struct Approved {
    request: ApprovalRequest,
}
#[derive(Clone, Debug)]
struct Pending {
    execution: Execution,
    output: Option<Schema>,
    dispatched: bool,
}
#[derive(Debug)]
pub struct Navigation {
    pub document: DocumentHandle,
    pub cancelled: Vec<ExecutionId>,
}
/// Owned by one browser host/session; bounded maps, no JS evaluation, no socket,
/// no filesystem or network access. Host calls on its serialized control thread.
/// Monotonic time is host supplied, never a tool argument.
#[derive(Debug, Default)]
pub struct Registry {
    clock_ms: u64,
    documents: BTreeMap<FrameId, Document>,
    agents: BTreeMap<AgentHandle, DocumentHandle>,
    requests: BTreeMap<RequestId, ApprovalRequest>,
    approved: BTreeMap<ApprovalId, Approved>,
    pending: BTreeMap<ExecutionId, Pending>,
}
impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
    fn mint(&mut self) -> Result<u64> {
        let mut current = NEXT_ID.load(Ordering::Relaxed);
        loop {
            let next = current.checked_add(1).ok_or(Error::Limit)?;
            match NEXT_ID.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return Ok(current),
                Err(actual) => current = actual,
            }
        }
    }
    fn clock(&mut self, now: u64) -> Result<()> {
        if now < self.clock_ms {
            return Err(Error::ClockRegression);
        }
        self.clock_ms = now;
        Ok(())
    }
    fn document(&self, h: DocumentHandle) -> Result<&Document> {
        self.documents
            .get(&h.frame)
            .filter(|d| d.handle == h)
            .ok_or(Error::StaleDocument)
    }
    fn document_mut(&mut self, h: DocumentHandle) -> Result<&mut Document> {
        self.documents
            .get_mut(&h.frame)
            .filter(|d| d.handle == h)
            .ok_or(Error::StaleDocument)
    }
    fn registration(&self, h: ToolHandle) -> Result<&Registered> {
        self.document(h.document)?
            .tools
            .values()
            .find(|r| r.handle == h)
            .ok_or(Error::StaleTool)
    }
    fn ancestors(&self, h: DocumentHandle) -> Result<Vec<DocumentHandle>> {
        let mut out = vec![];
        let mut p = self.document(h)?.parent;
        while let Some(x) = p {
            if out.len() >= MAX_DOCUMENTS {
                return Err(Error::InvalidParent);
            }
            out.push(x);
            p = self.document(x)?.parent
        }
        Ok(out)
    }
    fn top(&self, h: DocumentHandle) -> Result<DocumentHandle> {
        Ok(self.ancestors(h)?.last().copied().unwrap_or(h))
    }
    fn all_descendants(&self, h: DocumentHandle) -> BTreeSet<DocumentHandle> {
        self.documents
            .values()
            .filter(|d| d.handle == h || self.ancestors(d.handle).is_ok_and(|a| a.contains(&h)))
            .map(|d| d.handle)
            .collect()
    }
    /// Host calls for every committed cross-document navigation, even same-origin.
    /// Replacement invalidates old frame and descendant generations and cancels all
    /// affected invocations. Same-document URL fragment changes do not replace it.
    pub fn navigate(
        &mut self,
        frame: FrameId,
        origin: Origin,
        parent: Option<DocumentHandle>,
        composition_allowed: bool,
    ) -> Result<Navigation> {
        let old = self.documents.get(&frame).map(|d| d.handle);
        let removed = old.map(|h| self.all_descendants(h)).unwrap_or_default();
        if let Some(p) = parent {
            self.document(p)?;
            if p.frame == frame || removed.contains(&p) {
                return Err(Error::InvalidParent);
            }
        }
        if self.documents.len() - removed.len() >= MAX_DOCUMENTS {
            return Err(Error::Limit);
        }
        let handle = DocumentHandle {
            frame,
            serial: self.mint()?,
        };
        let cancelled = self.remove_documents(&removed);
        self.documents.insert(
            frame,
            Document {
                handle,
                origin,
                parent,
                composition_allowed,
                ready: true,
                waiting_deadline: None,
                tools: BTreeMap::new(),
            },
        );
        Ok(Navigation {
            document: handle,
            cancelled,
        })
    }
    pub fn close(&mut self, doc: DocumentHandle) -> Result<Vec<ExecutionId>> {
        self.document(doc)?;
        let ids = self.all_descendants(doc);
        Ok(self.remove_documents(&ids))
    }
    fn remove_documents(&mut self, ids: &BTreeSet<DocumentHandle>) -> Vec<ExecutionId> {
        let agents: BTreeSet<_> = self
            .agents
            .iter()
            .filter(|(_, d)| ids.contains(d))
            .map(|(&a, _)| a)
            .collect();
        let affected = |caller: &Caller, tool: ToolHandle| {
            ids.contains(&tool.document)
                || match caller {
                    Caller::Browser(a) => agents.contains(a),
                    Caller::Page { document, .. } => ids.contains(document),
                }
        };
        self.requests
            .retain(|_, r| !affected(&r.caller, r.tool.handle));
        self.approved
            .retain(|_, a| !affected(&a.request.caller, a.request.tool.handle));
        let cancelled = self
            .pending
            .iter()
            .filter(|(_, p)| affected(&p.execution.caller, p.execution.tool))
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();
        for id in &cancelled {
            self.pending.remove(id);
        }
        self.agents.retain(|a, _| !agents.contains(a));
        for h in ids {
            self.documents.remove(&h.frame);
        }
        cancelled
    }
    /// Host announces asynchronous registration; repeated wait requests do
    /// not extend one readiness window. Host ticks expire() to advance time.
    pub fn set_ready(&mut self, doc: DocumentHandle, ready: bool) -> Result<()> {
        let now = self.clock_ms;
        let d = self.document_mut(doc)?;
        d.ready = ready;
        if ready {
            d.waiting_deadline = None;
        } else if d.waiting_deadline.is_none() {
            d.waiting_deadline = Some(now.saturating_add(MAX_READY_WAIT_MS));
        }
        Ok(())
    }
    pub fn is_ready(&self, doc: DocumentHandle) -> Result<bool> {
        let d = self.document(doc)?;
        Ok(d.ready || d.waiting_deadline.is_some_and(|t| t <= self.clock_ms))
    }
    pub fn origin(&self, doc: DocumentHandle) -> Result<&Origin> {
        Ok(&self.document(doc)?.origin)
    }
    /// Only the trusted host may grant a browser agent session after the user
    /// explicitly chose this active tab. A session is not permission to invoke.
    pub fn grant_agent(&mut self, top: DocumentHandle) -> Result<AgentHandle> {
        if self.top(top)? != top {
            return Err(Error::Unauthorized);
        }
        if self.agents.len() >= MAX_AGENT_SESSIONS {
            return Err(Error::Limit);
        }
        let a = AgentHandle(self.mint()?);
        self.agents.insert(a, top);
        Ok(a)
    }
    pub fn revoke_agent(&mut self, agent: AgentHandle) -> Result<Vec<ExecutionId>> {
        self.agents.remove(&agent).ok_or(Error::Unauthorized)?;
        self.requests
            .retain(|_, r| r.caller != Caller::Browser(agent));
        self.approved
            .retain(|_, r| r.request.caller != Caller::Browser(agent));
        let ids = self
            .pending
            .iter()
            .filter(|(_, p)| p.execution.caller == Caller::Browser(agent))
            .map(|(&k, _)| k)
            .collect::<Vec<_>>();
        for k in &ids {
            self.pending.remove(k);
        }
        Ok(ids)
    }
    pub fn register(
        &mut self,
        owner: DocumentHandle,
        spec: ToolSpec,
        provider: ProviderId,
    ) -> Result<ToolHandle> {
        self.register_inner(owner, spec, provider, None)
    }
    /// Real provider adapters register with a trusted host lifetime, not a
    /// boolean supplied by a page or agent.
    pub fn register_guarded(
        &mut self,
        owner: DocumentHandle,
        spec: ToolSpec,
        provider: ProviderId,
        lifetime: ProviderLifetime,
    ) -> Result<ToolHandle> {
        if !lifetime.alive() {
            return Err(Error::StaleTool);
        }
        self.register_inner(owner, spec, provider, Some(lifetime))
    }
    fn register_inner(
        &mut self,
        owner: DocumentHandle,
        spec: ToolSpec,
        provider: ProviderId,
        lifetime: Option<ProviderLifetime>,
    ) -> Result<ToolHandle> {
        let d = self.document(owner)?;
        if !valid_id(&spec.name)
            || spec.description.trim().is_empty()
            || spec.description.len() > 1024
            || spec
                .description
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return Err(Error::InvalidDefinition);
        }
        for origins in [
            &spec.exposed_to_origins,
            &spec.composed_under_ancestor_origins,
        ] {
            if origins.len() > MAX_ORIGIN_OPT_INS || origins.iter().any(Origin::is_fixture) {
                return Err(Error::InvalidDefinition);
            }
        }
        if d.origin.is_fixture()
            && (!spec.exposed_to_origins.is_empty()
                || !spec.composed_under_ancestor_origins.is_empty())
        {
            return Err(Error::InvalidDefinition);
        }
        if d.tools.contains_key(&spec.name) {
            return Err(Error::DuplicateName);
        }
        if d.tools.len() >= MAX_TOOLS_PER_DOCUMENT
            || self
                .documents
                .values()
                .map(|d| d.tools.len())
                .sum::<usize>()
                >= MAX_TOOLS_TOTAL
        {
            return Err(Error::Limit);
        }
        let handle = ToolHandle {
            document: owner,
            serial: self.mint()?,
        };
        self.document_mut(owner)?.tools.insert(
            spec.name.clone(),
            Registered {
                handle,
                spec,
                provider,
                lifetime,
            },
        );
        Ok(handle)
    }
    /// Unregistration requires exact owner AND registration identity, so an old
    /// Tool snapshot cannot remove a newer registration with the same name.
    pub fn unregister(
        &mut self,
        owner: DocumentHandle,
        tool: ToolHandle,
    ) -> Result<Vec<ExecutionId>> {
        if owner != tool.document {
            return Err(Error::Unauthorized);
        }
        let name = self.registration(tool)?.spec.name.clone();
        self.document_mut(owner)?.tools.remove(&name);
        self.requests.retain(|_, r| r.tool.handle != tool);
        self.approved.retain(|_, r| r.request.tool.handle != tool);
        let ids = self
            .pending
            .iter()
            .filter(|(_, p)| p.execution.tool == tool)
            .map(|(&k, _)| k)
            .collect::<Vec<_>>();
        for k in &ids {
            self.pending.remove(k);
        }
        Ok(ids)
    }
    fn exposed(&self, caller: &Caller, r: &Registered) -> Result<()> {
        let owner = self.document(r.handle.document)?;
        if !owner.composition_allowed || r.lifetime.as_ref().is_some_and(|l| !l.alive()) {
            return Err(Error::NotExposed);
        }
        match caller {
            Caller::Browser(a) => {
                let scoped = self.agents.get(a).ok_or(Error::Unauthorized)?;
                if self.top(owner.handle)? != *scoped {
                    return Err(Error::NotExposed);
                }
                // Every ancestor must allow tool composition. Cross-origin composition
                // needs owner opt-in for each distinct ancestor, not only direct parent.
                for p in self.ancestors(owner.handle)? {
                    let d = self.document(p)?;
                    if !d.composition_allowed
                        || (d.origin != owner.origin
                            && !r.spec.composed_under_ancestor_origins.contains(&d.origin))
                    {
                        return Err(Error::NotExposed);
                    }
                }
            }
            Caller::Page {
                document,
                from_origins,
            } => {
                let caller_doc = self.document(*document)?;
                if from_origins.len() > MAX_ORIGIN_OPT_INS
                    || from_origins.iter().any(Origin::is_fixture)
                    || !caller_doc.composition_allowed
                    || self.top(*document)? != self.top(owner.handle)?
                {
                    return Err(Error::NotExposed);
                }
                if caller_doc.origin != owner.origin
                    && (!r.spec.exposed_to_origins.contains(&caller_doc.origin)
                        || !from_origins.contains(&owner.origin))
                {
                    return Err(Error::NotExposed);
                }
                if self.ancestors(owner.handle)?.iter().any(|&p| {
                    self.document(p).is_err() || !self.document(p).unwrap().composition_allowed
                }) {
                    return Err(Error::NotExposed);
                }
            }
        }
        Ok(())
    }
    fn view(&self, r: &Registered) -> ToolView {
        let d = self.document(r.handle.document).expect("live registration");
        ToolView {
            handle: r.handle,
            origin: d.origin.clone(),
            name: r.spec.name.clone(),
            description: r.spec.description.clone(),
            input_schema: r.spec.input_schema.raw().clone(),
            output_schema: r.spec.output_schema.as_ref().map(|s| s.raw().clone()),
            annotations: r.spec.annotations,
            untrusted_metadata: true,
        }
    }
    pub fn discover(&self, caller: &Caller, target: DocumentHandle) -> Result<Vec<ToolView>> {
        let d = self.document(target)?;
        // Discovery returns only exposed registrations. No tool list for an
        // inaccessible document, even if the caller guessed an active frame.
        Ok(d.tools
            .values()
            .filter(|r| self.exposed(caller, r).is_ok())
            .map(|r| self.view(r))
            .collect())
    }
    /// Request only; never executes a callback. UI must show exact canonical
    /// owner origin, name, input and tainted description, then ask authority.
    pub fn prepare(
        &mut self,
        caller: Caller,
        tool: ToolHandle,
        input: Value,
        now: u64,
    ) -> Result<ApprovalRequest> {
        self.clock(now)?;
        self.prune_requests(now);
        if self.requests.len() + self.approved.len() >= MAX_REQUESTS {
            return Err(Error::Limit);
        }
        let r = self.registration(tool)?;
        self.exposed(&caller, r)?;
        r.spec.input_schema.validate(&input)?;
        let view = self.view(r);
        let id = RequestId(self.mint()?);
        let request = ApprovalRequest {
            id,
            caller,
            tool: view,
            input,
            expires_at_ms: now.checked_add(APPROVAL_TTL_MS).ok_or(Error::Limit)?,
        };
        self.requests.insert(id, request.clone());
        Ok(request)
    }
    /// Trusted UI fetches the canonical stored request by its opaque ID.
    /// Never show a caller-edited clone as the authoritative approval payload.
    pub fn approval_request(&self, id: RequestId) -> Result<&ApprovalRequest> {
        let r = self.requests.get(&id).ok_or(Error::UnknownRequest)?;
        if r.expires_at_ms <= self.clock_ms {
            return Err(Error::Expired);
        }
        Ok(r)
    }
    /// Trusted UI/host entry point only, never dispatch this from MCP/JS requests.
    /// Read-only is merely a site hint; ALL calls require explicit approval.
    pub fn decide(
        &mut self,
        id: RequestId,
        decision: UserDecision,
        now: u64,
    ) -> Result<ApprovalId> {
        self.clock(now)?;
        let req = self.requests.remove(&id).ok_or(Error::UnknownRequest)?;
        if req.expires_at_ms <= now {
            return Err(Error::Expired);
        }
        if decision == UserDecision::Deny {
            return Err(Error::Denied);
        }
        let r = self.registration(req.tool.handle)?;
        self.exposed(&req.caller, r)?;
        let id = ApprovalId(self.mint()?);
        self.approved.insert(id, Approved { request: req });
        Ok(id)
    }
    /// One-time approval is consumed before provider dispatch and binds the exact
    /// previously validated input. An agent cannot substitute parameters.
    pub fn begin(&mut self, approval: ApprovalId, now: u64) -> Result<Execution> {
        self.clock(now)?;
        if self.pending.len() >= MAX_PENDING {
            return Err(Error::Limit);
        }
        let a = self
            .approved
            .remove(&approval)
            .ok_or(Error::Unauthorized)?
            .request;
        if a.expires_at_ms <= now {
            return Err(Error::Expired);
        }
        let r = self.registration(a.tool.handle)?;
        self.exposed(&a.caller, r)?;
        r.spec.input_schema.validate(&a.input)?;
        let provider = r.provider;
        let output = r.spec.output_schema.clone();
        let id = ExecutionId(self.mint()?);
        let exec = Execution {
            id,
            caller: a.caller,
            tool: a.tool.handle,
            provider,
            origin: a.tool.origin,
            input: a.input,
            deadline_ms: now.checked_add(EXECUTION_TTL_MS).ok_or(Error::Limit)?,
        };
        self.pending.insert(
            id,
            Pending {
                execution: exec.clone(),
                output,
                dispatched: false,
            },
        );
        Ok(exec)
    }
    /// Claim dispatch immediately before invoking a real provider. A stale
    /// clone returned by begin(), a duplicate worker, or a cancelled request
    /// cannot execute the callback. This is a trusted host-only entry point.
    pub fn claim_dispatch(
        &mut self,
        id: ExecutionId,
        provider: ProviderId,
        now: u64,
    ) -> Result<Execution> {
        self.clock(now)?;
        let p = self.pending.get(&id).ok_or(Error::UnknownExecution)?;
        if p.execution.provider != provider {
            return Err(Error::Unauthorized);
        }
        if p.dispatched {
            return Err(Error::AlreadyDispatched);
        }
        if p.execution.deadline_ms <= now {
            self.pending.remove(&id);
            return Err(Error::Expired);
        }
        let execution = p.execution.clone();
        let r = self.registration(execution.tool)?;
        self.exposed(&execution.caller, r)?;
        self.pending.get_mut(&id).unwrap().dispatched = true;
        Ok(execution)
    }
    /// Trusted host lifecycle query. Does not expose document information to a
    /// web page or agent; use discover() for permission-scoped metadata.
    pub fn is_registered(&self, tool: ToolHandle) -> bool {
        self.registration(tool)
            .is_ok_and(|r| r.lifetime.as_ref().is_none_or(ProviderLifetime::alive))
    }
    pub fn cancel(&mut self, id: ExecutionId) -> Result<()> {
        self.pending
            .remove(&id)
            .map(|_| ())
            .ok_or(Error::UnknownExecution)
    }
    /// Completion comes only from the actual registered provider callback; host
    /// must route by returned execution token. Late/cancelled/stale results drop.
    pub fn finish(
        &mut self,
        id: ExecutionId,
        provider: ProviderId,
        value: Value,
        now: u64,
    ) -> Result<ResultEnvelope> {
        self.clock(now)?;
        let p = self.pending.get(&id).ok_or(Error::UnknownExecution)?;
        if p.execution.provider != provider {
            return Err(Error::Unauthorized);
        }
        if !p.dispatched && self.registration(p.execution.tool)?.lifetime.is_some() {
            return Err(Error::Unauthorized);
        }
        let p = self.pending.remove(&id).unwrap();
        if p.execution.deadline_ms <= now {
            return Err(Error::Expired);
        }
        let r = self.registration(p.execution.tool)?;
        self.exposed(&p.execution.caller, r)?;
        if let Some(s) = p.output {
            s.validate(&value)?
        } else {
            bounded_value(&value)?
        }
        Ok(ResultEnvelope {
            execution: id,
            origin: p.execution.origin,
            tool: p.execution.tool,
            value,
            untrusted_content: true,
        })
    }
    /// Rejected/aborted callback completion follows the same exact provider,
    /// origin, lifecycle and deadline checks as a successful output.
    pub fn reject(
        &mut self,
        id: ExecutionId,
        provider: ProviderId,
        kind: FailureKind,
        now: u64,
    ) -> Result<FailureEnvelope> {
        self.clock(now)?;
        let p = self.pending.get(&id).ok_or(Error::UnknownExecution)?;
        if p.execution.provider != provider {
            return Err(Error::Unauthorized);
        }
        if !p.dispatched && self.registration(p.execution.tool)?.lifetime.is_some() {
            return Err(Error::Unauthorized);
        }
        let e = self.pending.remove(&id).unwrap().execution;
        if e.deadline_ms <= now {
            return Err(Error::Expired);
        }
        self.exposed(&e.caller, self.registration(e.tool)?)?;
        Ok(FailureEnvelope {
            execution: id,
            origin: e.origin,
            tool: e.tool,
            kind,
        })
    }
    fn prune_requests(&mut self, now: u64) {
        self.requests.retain(|_, r| r.expires_at_ms > now);
        self.approved.retain(|_, a| a.request.expires_at_ms > now)
    }
    /// Host periodically cancels timed-out providers. Returned exact IDs are the
    /// cancellation signal adapter must deliver to its own provider event loops.
    pub fn expire(&mut self, now: u64) -> Result<Vec<ExecutionId>> {
        self.clock(now)?;
        self.prune_requests(now);
        let ids = self
            .pending
            .iter()
            .filter(|(_, p)| p.execution.deadline_ms <= now)
            .map(|(&k, _)| k)
            .collect::<Vec<_>>();
        for id in &ids {
            self.pending.remove(id);
        }
        Ok(ids)
    }
    pub fn document_count(&self) -> usize {
        self.documents.len()
    }
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
}
pub mod fixtures;

#[cfg(test)]
mod tests;
