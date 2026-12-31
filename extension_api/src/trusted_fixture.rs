//! Closed callback-only binding for explicitly admitted original local fixtures.
//! Never install into a real web page, downloaded extension or arbitrary worker.
//! The caller owns an actual fixture Realm and exact host-admitted context.
use super::*;
use rquickjs::{Ctx, Exception, Function, Object, Value as JsValue, function::Func};
use space_browser_js::{CallbackId, DocumentKey, Origin, Realm, ResultValue};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

pub type FixtureRuntime = Rc<RefCell<Runtime>>;
pub type FixtureRegistry = Rc<RefCell<Registry>>;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BindingError {
    Api(ApiError),
    Engine(space_browser_js::Error),
    WrongRealm,
    InvalidCallback,
    Retired,
}
impl From<ApiError> for BindingError {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}
impl From<space_browser_js::Error> for BindingError {
    fn from(e: space_browser_js::Error) -> Self {
        Self::Engine(e)
    }
}
impl std::fmt::Display for BindingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "fixture extension binding: {self:?}")
    }
}
impl std::error::Error for BindingError {}
type BridgeResult<T> = std::result::Result<T, BindingError>;

fn reply(res: Result<Value>) -> String {
    match res {
        Ok(v) => json!({"ok":true,"request":v["request"],"accepted":v["accepted"]}),
        Err(e) => json!({"ok":false,"error":e.code()}),
    }
    .to_string()
}
fn with_host<T>(
    host: &FixtureRuntime,
    registry: &FixtureRegistry,
    f: impl FnOnce(&mut Runtime, &Registry) -> Result<T>,
) -> Result<T> {
    let reg = registry.try_borrow().map_err(|_| ApiError::Busy)?;
    let mut h = host.try_borrow_mut().map_err(|_| ApiError::Busy)?;
    f(&mut h, &reg)
}

/// No raw JS Context/callback access is exported. Dispatch uses the exact Realm
/// key and retained callback, only after the actual runtime polls the current
/// context token. Drop retires its lifecycle even if host is temporarily busy.
pub struct Binding {
    key: DocumentKey,
    token: ContextToken,
    callback: CallbackId,
    host: FixtureRuntime,
    registry: FixtureRegistry,
    lifetime: ContextLifetime,
}
impl Binding {
    /// Trusted host only. In Worlds this is called after consuming the actual
    /// FixtureExecutionApproval, before evaluating immutable declared scripts.
    pub fn install(
        realm: &mut Realm,
        expected_key: &DocumentKey,
        identity: DocumentIdentity,
        host: FixtureRuntime,
        registry: FixtureRegistry,
        token: ContextToken,
    ) -> BridgeResult<Self> {
        if realm.key() != expected_key
            || realm.poisoned()
            || !matches!(expected_key.origin(), Origin::Fixture(_))
        {
            return Err(BindingError::WrongRealm);
        }
        let (id, has_storage, lifetime) = {
            let reg = registry.try_borrow().map_err(|_| ApiError::Busy)?;
            let h = host.try_borrow().map_err(|_| ApiError::Busy)?;
            let c = h.current(&reg, token)?;
            if c.identity != identity {
                return Err(BindingError::WrongRealm);
            }
            (
                c.key.id().as_str().to_owned(),
                reg.has_permission(&c.key, Permission::Storage),
                c.lifetime.clone(),
            )
        };
        let callback = Rc::new(Cell::new(None));
        let out = callback.clone();
        let h = host.clone();
        let r = registry.clone();
        let installed = realm.install_binding(expected_key, move |ctx, registrar| {
            let chrome: JsValue = ctx.globals().get("chrome")?;
            let raw: JsValue = ctx.globals().get("__spaceExtensionFixtureHost")?;
            if !chrome.is_undefined() || !raw.is_undefined() {
                return Err(Exception::throw_message(
                    &ctx,
                    "fixture extension binding already installed",
                ));
            }
            let obj = Object::new(ctx.clone())?;
            obj.set("id", id)?;
            obj.set("hasStorage", has_storage)?;
            let hh = h.clone();
            let rr = r.clone();
            let charge = registrar.clone();
            obj.set(
                "submit",
                Func::from(
                    move |ctx: Ctx<'_>, raw: String| -> rquickjs::Result<String> {
                        charge.charge(&ctx).map_err(|_| {
                            Exception::throw_message(&ctx, "fixture callback budget exhausted")
                        })?;
                        Ok(reply(Operation::from_wire(&raw).and_then(|op| {
                            with_host(&hh, &rr, |h, r| {
                                h.submit(r, token, op)
                                    .map(|id| json!({"request":id.wire()}))
                            })
                        })))
                    },
                ),
            )?;
            let hh = h.clone();
            let rr = r.clone();
            let charge = registrar.clone();
            obj.set(
                "listen",
                Func::from(
                    move |ctx: Ctx<'_>, kind: String, enabled: bool| -> rquickjs::Result<String> {
                        charge.charge(&ctx).map_err(|_| {
                            Exception::throw_message(&ctx, "fixture callback budget exhausted")
                        })?;
                        let listener = match kind.as_str() {
                            "message" => Ok(Listener::Message),
                            "storageChanged" => Ok(Listener::StorageChanged),
                            _ => Err(ApiError::InvalidRequest),
                        };
                        Ok(reply(listener.and_then(|l| {
                            with_host(&hh, &rr, |h, r| {
                                h.listen(r, token, l, enabled).map(|_| json!({}))
                            })
                        })))
                    },
                ),
            )?;
            let hh = h.clone();
            let rr = r.clone();
            let charge = registrar.clone();
            obj.set(
                "respond",
                Func::from(
                    move |ctx: Ctx<'_>, id: String, raw: String| -> rquickjs::Result<String> {
                        charge.charge(&ctx).map_err(|_| {
                            Exception::throw_message(&ctx, "fixture callback budget exhausted")
                        })?;
                        let parsed = if raw.len() > MAX_REQUEST_BYTES {
                            Err(ApiError::Quota)
                        } else {
                            serde_json::from_str::<Value>(&raw)
                                .map_err(|_| ApiError::InvalidRequest)
                        };
                        Ok(reply(RequestId::parse_wire(&id).and_then(|id| {
                            parsed.and_then(|v| {
                                with_host(&hh, &rr, |h, r| {
                                    h.respond(r, token, id, v).map(|x| json!({"accepted":x}))
                                })
                            })
                        })))
                    },
                ),
            )?;
            let hh = h.clone();
            let rr = r.clone();
            let charge = registrar.clone();
            obj.set(
                "decline",
                Func::from(
                    move |ctx: Ctx<'_>, id: String| -> rquickjs::Result<String> {
                        charge.charge(&ctx).map_err(|_| {
                            Exception::throw_message(&ctx, "fixture callback budget exhausted")
                        })?;
                        Ok(reply(RequestId::parse_wire(&id).and_then(|id| {
                            with_host(&hh, &rr, |h, r| {
                                h.decline(r, token, id).map(|x| json!({"accepted":x}))
                            })
                        })))
                    },
                ),
            )?;
            obj.set(
                "register",
                Func::from(move |function: Function<'_>| -> rquickjs::Result<bool> {
                    let owner = function.ctx().clone();
                    if out.get().is_some() {
                        return Err(Exception::throw_message(&owner, "already registered"));
                    }
                    let id = registrar.retain(&owner, function).map_err(|_| {
                        Exception::throw_message(&owner, "fixture callback retention rejected")
                    })?;
                    out.set(Some(id));
                    Ok(true)
                }),
            )?;
            ctx.globals().set("__spaceExtensionFixtureHost", obj)?;
            ctx.eval::<(), _>(include_str!("../fixtures/bootstrap.js"))?;
            Ok(())
        });
        if let Err(e) = installed {
            lifetime.retire();
            if let Ok(mut h) = host.try_borrow_mut() {
                h.detach(token);
            }
            return Err(e.into());
        }
        let Some(callback) = callback.get() else {
            lifetime.retire();
            if let Ok(mut h) = host.try_borrow_mut() {
                h.detach(token);
            }
            return Err(BindingError::InvalidCallback);
        };
        Ok(Self {
            key: expected_key.clone(),
            token,
            callback,
            host,
            registry,
            lifetime,
        })
    }
    pub fn alive(&self) -> bool {
        self.lifetime.alive()
    }
    pub fn retire(&self) {
        self.lifetime.retire();
        if let Ok(mut h) = self.host.try_borrow_mut() {
            h.detach(self.token);
        }
    }
    /// At most one actual event, no execution if host budget is zero.
    /// The caller must additionally verify its live admitted WorldHandle.
    /// Any failed execution retires and cancels this context, never reports
    /// fake success or leaves queued operations from a poisoned realm.
    pub fn dispatch_one(&mut self, realm: &mut Realm, budget: Duration) -> BridgeResult<bool> {
        if !self.alive() {
            return Err(BindingError::Retired);
        }
        if realm.key() != &self.key || realm.poisoned() {
            self.retire();
            return Err(BindingError::WrongRealm);
        }
        if budget.is_zero() {
            return Ok(false);
        }
        let start = Instant::now();
        let event = match with_host(&self.host, &self.registry, |h, r| h.poll(r, self.token)) {
            Ok(v) => v,
            Err(e) => {
                self.retire();
                return Err(e.into());
            }
        };
        let Some(event) = event else { return Ok(false) };
        let wire = event.wire();
        let Some(remaining) = budget.checked_sub(start.elapsed()).filter(|d| !d.is_zero()) else {
            self.retire();
            return Err(BindingError::Engine(space_browser_js::Error::Deadline));
        };
        match realm.invoke_callback_bounded(&self.key, self.callback, &wire, remaining) {
            Ok(ResultValue::Json(v)) if v == json!(true) => Ok(true),
            Ok(_) => {
                self.retire();
                Err(BindingError::InvalidCallback)
            }
            Err(e) => {
                self.retire();
                Err(e.into())
            }
        }
    }
}
impl Drop for Binding {
    fn drop(&mut self) {
        self.retire();
    }
}
