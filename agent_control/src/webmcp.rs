//! Glue between the real local browser session and WebMCP's trusted registry.
//! No RPC can call `approve`; the embedding host must display its Review first.
use serde_json::{Value, json};
use space_browser_webmcp::{
    ApprovalRequest, Caller, DocumentHandle, FrameId, Origin, Registry, RequestId, ToolHandle,
    UserDecision, fixtures::FixtureStore,
};
use std::{collections::BTreeMap, time::Instant};
const MAX_REQUESTS: usize = 16;
const RESULT_TTL_MS: u64 = 30_000;

pub(crate) struct Bridge {
    registry: Registry,
    fixture: FixtureStore,
    document: DocumentHandle,
    caller: Caller,
    clock: Instant,
    tools: BTreeMap<String, ToolHandle>,
    requests: BTreeMap<u64, Pending>,
    next: u64,
}
struct Pending {
    id: RequestId,
    expires: u64,
    status: Option<Value>,
}
/// Minted exclusively by trusted host code from the registry's canonical request, never RPC input.
#[derive(Clone, Debug)]
pub struct Review {
    pub(crate) context: Value,
    pub(crate) request: u64,
    pub(crate) snapshot: ApprovalRequest,
}
impl Review {
    pub fn request(&self) -> u64 {
        self.request
    }
    pub fn origin(&self) -> &str {
        self.snapshot.tool.origin.as_str()
    }
    pub fn tool(&self) -> &str {
        &self.snapshot.tool.name
    }
    pub fn input(&self) -> &Value {
        &self.snapshot.input
    }
    pub fn description(&self) -> &str {
        &self.snapshot.tool.description
    }
    pub fn expires_at_ms(&self) -> u64 {
        self.snapshot.expires_at_ms
    }
}
impl Bridge {
    pub fn new(page: &str, note: String) -> Result<Self, &'static str> {
        let mut registry = Registry::new();
        let mut fixture = FixtureStore::default();
        let origin = Origin::fixture(page).map_err(|_| "invalid fixture origin")?;
        let document = registry
            .navigate(FrameId(1), origin, None, true)
            .map_err(|_| "fixture document refused")?
            .document;
        fixture
            .install(&mut registry, document, note)
            .map_err(|_| "fixture registration refused")?;
        let caller = Caller::Browser(
            registry
                .grant_agent(document)
                .map_err(|_| "fixture agent refused")?,
        );
        let tools = registry
            .discover(&caller, document)
            .map_err(|_| "fixture discovery refused")?
            .into_iter()
            .map(|t| (t.name, t.handle))
            .collect();
        Ok(Self {
            registry,
            fixture,
            document,
            caller,
            clock: Instant::now(),
            tools,
            requests: BTreeMap::new(),
            next: 1,
        })
    }
    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis().min(u64::MAX as u128) as u64
    }
    fn expire(&mut self) -> Result<u64, &'static str> {
        let now = self.now();
        self.registry
            .expire(now)
            .map_err(|_| "fixture registry clock refused")?;
        self.requests.retain(|_, r| r.expires > now);
        Ok(now)
    }
    pub fn discover(&self) -> Result<Value, &'static str> {
        let tools=self.registry.discover(&self.caller,self.document).map_err(|_|"fixture discovery refused")?.into_iter().map(|t|json!({"name":t.name,"origin":t.origin.as_str(),"description":t.description,"input_schema":t.input_schema,"output_schema":t.output_schema,"untrusted_metadata":t.untrusted_metadata,"requires_host_approval":true,"read_only_hint":t.annotations.read_only_hint})).collect::<Vec<_>>();
        Ok(json!({"tools":tools,"provider":"native_fixture","host_approval_required":true}))
    }
    pub fn prepare(&mut self, name: &str, input: Value) -> Result<Value, &'static str> {
        let now = self.expire()?;
        if self.requests.len() >= MAX_REQUESTS {
            return Err("fixture request budget exhausted");
        }
        let tool = *self.tools.get(name).ok_or("unknown fixture tool")?;
        let r = self
            .registry
            .prepare(self.caller.clone(), tool, input, now)
            .map_err(|_| "fixture request refused")?;
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .ok_or("fixture request sequence exhausted")?;
        self.requests.insert(
            id,
            Pending {
                id: r.id,
                expires: r.expires_at_ms,
                status: None,
            },
        );
        Ok(
            json!({"request":id,"status":"pending_host_approval","origin":r.tool.origin.as_str(),"tool":r.tool.name,"input":r.input,"expires_in_ms":r.expires_at_ms.saturating_sub(now)}),
        )
    }
    pub fn status(&mut self, request: u64) -> Result<Value, &'static str> {
        let now = self.expire()?;
        let p = self
            .requests
            .get(&request)
            .ok_or("unknown or expired fixture request")?;
        Ok(p.status.clone().unwrap_or_else(||json!({"request":request,"status":"pending_host_approval","expires_in_ms":p.expires.saturating_sub(now)})))
    }
    pub fn review(&mut self, context: Value, request: u64) -> Result<Review, &'static str> {
        self.expire()?;
        let p = self
            .requests
            .get(&request)
            .filter(|r| r.status.is_none())
            .ok_or("unknown or completed fixture request")?;
        let snapshot = self
            .registry
            .approval_request(p.id)
            .map_err(|_| "fixture approval expired")?
            .clone();
        Ok(Review {
            context,
            request,
            snapshot,
        })
    }
    pub fn decide(&mut self, review: &Review, allow: bool) -> Result<Value, &'static str> {
        let now = self.expire()?;
        let p = self
            .requests
            .get_mut(&review.request)
            .filter(|p| p.status.is_none() && p.id == review.snapshot.id)
            .ok_or("unknown or completed fixture request")?;
        let canonical = self
            .registry
            .approval_request(p.id)
            .map_err(|_| "fixture approval expired")?;
        if canonical.input != review.snapshot.input
            || canonical.tool.handle != review.snapshot.tool.handle
            || canonical.tool.origin != review.snapshot.tool.origin
        {
            return Err("approval snapshot mismatch");
        }
        let value = if !allow {
            match self.registry.decide(p.id, UserDecision::Deny, now) {
                Err(space_browser_webmcp::Error::Denied) => {
                    json!({"request":review.request,"status":"denied"})
                }
                _ => return Err("fixture denial failed"),
            }
        } else {
            let approval = self
                .registry
                .decide(p.id, UserDecision::Approve, now)
                .map_err(|_| "fixture approval refused")?;
            let execution = self
                .registry
                .begin(approval, now)
                .map_err(|_| "fixture execution refused")?;
            match self.fixture.run(&mut self.registry, execution.id(), now) {
                Ok(r) => {
                    json!({"request":review.request,"status":"complete","origin":r.origin.as_str(),"result":r.value,"untrusted_content":r.untrusted_content})
                }
                Err(_) => {
                    let _ = self.registry.cancel(execution.id());
                    json!({"request":review.request,"status":"failed"})
                }
            }
        };
        p.status = Some(value.clone());
        p.expires = now.saturating_add(RESULT_TTL_MS);
        Ok(value)
    }
}
