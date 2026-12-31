use serde_json::{Value, json};
use space_browser_extension_api::*;
use space_browser_extensions::{
    ExtensionKey, InstallApproval, OptionalApproval, PackageLimits, Permission, Registry,
    preview_package,
};
use std::{collections::BTreeSet, path::PathBuf};
fn install(registry: &mut Registry, name: &str, grant_optional: bool) -> ExtensionKey {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    let preview = preview_package(path, PackageLimits::default()).unwrap();
    let approval = InstallApproval {
        id: preview.id().clone(),
        digest: preview.digest(),
        required_permissions: preview.manifest().permissions().clone(),
        required_hosts: preview.manifest().required_hosts(),
        optional_permissions: if grant_optional {
            preview.manifest().optional_permissions().clone()
        } else {
            BTreeSet::new()
        },
        optional_hosts: BTreeSet::new(),
        approve_broad_hosts: false,
    };
    registry.install(preview, approval).unwrap()
}
fn context(frame: u64, kind: ContextKind) -> DocumentIdentity {
    DocumentIdentity {
        frame,
        navigation: 1,
        kind,
    }
}
fn op(v: Value) -> Operation {
    Operation::from_wire(&v.to_string()).unwrap()
}
fn complete(
    r: &mut Runtime,
    registry: &Registry,
    t: ContextToken,
    id: RequestId,
) -> std::result::Result<Value, ApiError> {
    match r.poll(registry, t).unwrap().unwrap() {
        Event::Completed { request, result } => {
            assert_eq!(request, id);
            result
        }
        other => panic!("expected completion, got {other:?}"),
    }
}
#[test]
fn actual_storage_isolated_transactional_permission_and_event_dispatch() {
    let mut reg = Registry::new();
    let a = install(&mut reg, "alpha", false);
    let b = install(&mut reg, "beta", false);
    let denied = install(&mut reg, "optional", false);
    assert_ne!(a.id(), b.id());
    let mut r = Runtime::new(&reg).unwrap();
    assert_eq!(
        r.attach(&reg, &a, context(100, ContextKind::ContentScript)),
        Err(ApiError::PermissionDenied)
    );
    let a1 = r.attach(&reg, &a, context(1, ContextKind::Worker)).unwrap();
    let a2 = r
        .attach(&reg, &a, context(2, ContextKind::ExtensionPage))
        .unwrap();
    let b1 = r.attach(&reg, &b, context(3, ContextKind::Worker)).unwrap();
    let d = r
        .attach(&reg, &denied, context(4, ContextKind::Worker))
        .unwrap();
    assert_eq!(
        r.submit(&reg, d, op(json!({"op":"set","items":{"secret":1}}))),
        Err(ApiError::PermissionDenied)
    );
    assert_eq!(
        r.listen(&reg, d, Listener::StorageChanged, true),
        Err(ApiError::PermissionDenied)
    );
    r.listen(&reg, a2, Listener::StorageChanged, true).unwrap();
    r.listen(&reg, b1, Listener::StorageChanged, true).unwrap();
    let req = r
        .submit(
            &reg,
            a1,
            op(json!({"op":"set","items":{"x":1,"nested":{"a":[true,null]}}})),
        )
        .unwrap();
    assert_eq!(r.storage_usage(&reg, a1).unwrap(), 0);
    assert_eq!(r.poll(&reg, a1).unwrap(), None);
    assert_eq!(r.pump(&reg, 1, 1).unwrap(), 1);
    assert_eq!(complete(&mut r, &reg, a1, req), Ok(Value::Null));
    assert!(r.storage_usage(&reg, a1).unwrap() > 0);
    match r.poll(&reg, a2).unwrap().unwrap() {
        Event::StorageChanged { changes } => assert_eq!(changes["x"], json!({"newValue":1})),
        e => panic!("{e:?}"),
    }
    assert_eq!(r.poll(&reg, b1).unwrap(), None);
    let x = r
        .submit(&reg, a2, op(json!({"op":"get","keys":{"x":0,"missing":5}})))
        .unwrap();
    let y = r
        .submit(&reg, b1, op(json!({"op":"get","keys":null})))
        .unwrap();
    r.pump(&reg, 2, 2).unwrap();
    assert_eq!(
        complete(&mut r, &reg, a2, x),
        Ok(json!({"x":1,"missing":5}))
    );
    assert_eq!(complete(&mut r, &reg, b1, y), Ok(json!({})));
    let change = r
        .submit(&reg, a1, op(json!({"op":"remove","keys":"x"})))
        .unwrap();
    r.pump(&reg, 3, 1).unwrap();
    assert_eq!(complete(&mut r, &reg, a1, change), Ok(Value::Null));
    match r.poll(&reg, a2).unwrap().unwrap() {
        Event::StorageChanged { changes } => assert_eq!(changes["x"], json!({"oldValue":1})),
        e => panic!("{e:?}"),
    }
}
#[test]
fn actual_messages_first_response_timeout_receiver_and_namespace_boundaries() {
    let mut reg = Registry::new();
    let a = install(&mut reg, "alpha", false);
    let b = install(&mut reg, "beta", false);
    let mut r = Runtime::new(&reg).unwrap();
    let sender = r
        .attach(&reg, &a, context(1, ContextKind::ExtensionPage))
        .unwrap();
    let first = r.attach(&reg, &a, context(2, ContextKind::Worker)).unwrap();
    let other = r
        .attach(&reg, &a, context(3, ContextKind::ExtensionPage))
        .unwrap();
    let third = r.attach(&reg, &b, context(4, ContextKind::Worker)).unwrap();
    for t in [first, other, third] {
        r.listen(&reg, t, Listener::Message, true).unwrap();
    }
    let req = r
        .submit(&reg, sender, Operation::SendMessage(json!({"ask":7})))
        .unwrap();
    assert_eq!(r.poll(&reg, first).unwrap(), None);
    r.pump(&reg, 1, 1).unwrap();
    for t in [first, other] {
        match r.poll(&reg, t).unwrap().unwrap() {
            Event::Message {
                request,
                sender_id,
                message,
            } => {
                assert_eq!(request, req);
                assert_eq!(&sender_id, a.id());
                assert_eq!(message, json!({"ask":7}));
            }
            e => panic!("{e:?}"),
        }
    }
    assert_eq!(r.poll(&reg, third).unwrap(), None);
    assert_eq!(
        r.respond(&reg, third, req, json!(0)),
        Err(ApiError::StaleContext)
    );
    assert_eq!(r.respond(&reg, first, req, json!(8)), Ok(true));
    assert_eq!(r.respond(&reg, other, req, json!(9)), Ok(false));
    assert_eq!(complete(&mut r, &reg, sender, req), Ok(json!(8)));
    let timed = r
        .submit(&reg, sender, Operation::SendMessage(json!("timeout")))
        .unwrap();
    r.pump(&reg, 2, 1).unwrap();
    r.pump(&reg, 10_002, 0).unwrap();
    assert_eq!(
        complete(&mut r, &reg, sender, timed),
        Err(ApiError::MessageTimeout)
    );
    assert_eq!(r.pump(&reg, 10_001, 1), Err(ApiError::InvalidClock));
    let no = r
        .submit(&reg, third, Operation::SendMessage(json!("x")))
        .unwrap();
    r.pump(&reg, 10_003, 1).unwrap();
    assert_eq!(complete(&mut r, &reg, third, no), Err(ApiError::NoReceiver));
    assert!(
        Operation::from_wire(r#"{"op":"sendMessage","message":1,"extensionId":"foreign"}"#)
            .is_err()
    );
}
#[test]
fn actual_snapshot_install_epoch_and_generation_invalidation() {
    let mut reg = Registry::new();
    let key = install(&mut reg, "optional", true);
    let mut r = Runtime::new(&reg).unwrap();
    let token = r
        .attach(&reg, &key, context(1, ContextKind::Worker))
        .unwrap();
    let req = r
        .submit(
            &reg,
            token,
            op(json!({"op":"set","items":{"persist":"yes"}})),
        )
        .unwrap();
    r.pump(&reg, 1, 1).unwrap();
    complete(&mut r, &reg, token, req).unwrap();
    let bytes = r.snapshot(&reg).unwrap();
    let mut wrong_process: Value = serde_json::from_slice(&bytes).unwrap();
    wrong_process["process_scope"] = json!("foreign-process");
    assert_eq!(
        Runtime::new(&reg)
            .unwrap()
            .restore(&reg, &serde_json::to_vec(&wrong_process).unwrap()),
        Err(ApiError::InvalidSnapshot)
    );
    let mut replacement = Runtime::new(&reg).unwrap();
    replacement.restore(&reg, &bytes).unwrap();
    let live = replacement
        .attach(&reg, &key, context(2, ContextKind::Worker))
        .unwrap();
    let req = replacement
        .submit(&reg, live, op(json!({"op":"get","keys":"persist"})))
        .unwrap();
    replacement.pump(&reg, 1, 1).unwrap();
    assert_eq!(
        complete(&mut replacement, &reg, live, req),
        Ok(json!({"persist":"yes"}))
    );
    assert_eq!(replacement.poll(&reg, token), Err(ApiError::StaleContext));
    let stale = replacement
        .submit(
            &reg,
            live,
            op(json!({"op":"set","items":{"persist":"should not commit"}})),
        )
        .unwrap();
    let newkey = reg.revoke_permission(&key, &Permission::Storage).unwrap();
    assert_ne!(key, newkey);
    assert_eq!(replacement.poll(&reg, live), Err(ApiError::StaleContext));
    assert_eq!(replacement.pump(&reg, 2, 4).unwrap(), 0);
    let approval = OptionalApproval {
        key: newkey.clone(),
        digest: reg.package(&newkey).unwrap().digest(),
        permissions: BTreeSet::from([Permission::Storage]),
        hosts: BTreeSet::new(),
        approve_broad_hosts: false,
    };
    let regranted = reg.set_optional(&newkey, approval).unwrap();
    let t = replacement
        .attach(&reg, &regranted, context(3, ContextKind::Worker))
        .unwrap();
    let req = replacement
        .submit(&reg, t, op(json!({"op":"get","keys":"persist"})))
        .unwrap();
    assert_ne!(req, stale);
    replacement.pump(&reg, 3, 1).unwrap();
    assert_eq!(
        complete(&mut replacement, &reg, t, req),
        Ok(json!({"persist":"yes"}))
    );
    reg.uninstall(&regranted).unwrap();
    let again = install(&mut reg, "optional", true);
    let mut fresh = Runtime::new(&reg).unwrap();
    assert_eq!(fresh.restore(&reg, &bytes), Err(ApiError::InvalidSnapshot));
    assert!(replacement.snapshot(&reg).unwrap().len() < bytes.len());
    let t = replacement
        .attach(&reg, &again, context(4, ContextKind::Worker))
        .unwrap();
    assert_eq!(replacement.storage_usage(&reg, t).unwrap(), 0);
}
#[test]
fn actual_quota_atomicity_graph_and_queue_limits() {
    let mut reg = Registry::new();
    let a = install(&mut reg, "alpha", false);
    let mut r = Runtime::new(&reg).unwrap();
    let t = r.attach(&reg, &a, context(1, ContextKind::Worker)).unwrap();
    for _ in 0..16 {
        r.submit(&reg, t, Operation::StorageClear).unwrap();
    }
    assert_eq!(
        r.submit(&reg, t, Operation::StorageClear),
        Err(ApiError::Busy)
    );
    assert_eq!(r.pump(&reg, 1, 128).unwrap(), 16);
    for _ in 0..16 {
        assert!(matches!(
            r.poll(&reg, t).unwrap(),
            Some(Event::Completed { .. })
        ));
    }
    let payload = "x".repeat(60 * 1024);
    let mut last_usage = 0;
    for i in 0..220 {
        let req = r
            .submit(
                &reg,
                t,
                op(json!({"op":"set","items":{(format!("k{i}")):payload}})),
            )
            .unwrap();
        r.pump(&reg, 2 + i, 1).unwrap();
        match complete(&mut r, &reg, t, req) {
            Ok(_) => {
                let usage = r.storage_usage(&reg, t).unwrap();
                assert!(usage > last_usage && usage <= LOCAL_QUOTA_BYTES);
                last_usage = usage;
            }
            Err(ApiError::Quota) => {
                assert_eq!(r.storage_usage(&reg, t).unwrap(), last_usage);
                assert!(last_usage > LOCAL_QUOTA_BYTES - 70 * 1024);
                return;
            }
            err => panic!("{err:?}"),
        }
    }
    panic!("expected actual local storage quota");
}

#[test]
fn actual_backpressure_no_partial_storage_mutation_and_sender_retirement() {
    let mut reg = Registry::new();
    let a = install(&mut reg, "alpha", false);
    let mut r = Runtime::new(&reg).unwrap();
    let sender = r
        .attach(&reg, &a, context(1, ContextKind::ExtensionPage))
        .unwrap();
    let listener = r.attach(&reg, &a, context(2, ContextKind::Worker)).unwrap();
    r.listen(&reg, listener, Listener::StorageChanged, true)
        .unwrap();
    for i in 0..64 {
        let req = r
            .submit(&reg, sender, op(json!({"op":"set","items":{"value":i}})))
            .unwrap();
        r.pump(&reg, 1 + i, 1).unwrap();
        complete(&mut r, &reg, sender, req).unwrap();
    }
    let req = r
        .submit(&reg, sender, op(json!({"op":"set","items":{"value":999}})))
        .unwrap();
    r.pump(&reg, 65, 1).unwrap();
    assert_eq!(complete(&mut r, &reg, sender, req), Err(ApiError::Busy));
    let req = r
        .submit(&reg, sender, op(json!({"op":"get","keys":"value"})))
        .unwrap();
    r.pump(&reg, 66, 1).unwrap();
    assert_eq!(complete(&mut r, &reg, sender, req), Ok(json!({"value":63})));
    for _ in 0..64 {
        assert!(matches!(
            r.poll(&reg, listener).unwrap(),
            Some(Event::StorageChanged { .. })
        ));
    }
    r.listen(&reg, listener, Listener::Message, true).unwrap();
    let req = r
        .submit(
            &reg,
            sender,
            Operation::SendMessage(json!("retired sender")),
        )
        .unwrap();
    r.pump(&reg, 67, 1).unwrap();
    r.detach(sender);
    assert_eq!(r.poll(&reg, listener).unwrap(), None);
    assert_eq!(r.respond(&reg, listener, req, json!(true)), Ok(false));
    assert_eq!(r.poll(&reg, sender), Err(ApiError::StaleContext));
    let oversized = "a".repeat(65 * 1024);
    assert_eq!(Operation::from_wire(&oversized), Err(ApiError::Quota));
    let mut deep = Value::Null;
    for _ in 0..40 {
        deep = json!([deep]);
    }
    assert_eq!(
        r.submit(&reg, listener, Operation::SendMessage(deep)),
        Err(ApiError::Quota)
    );
}

#[test]
fn actual_foreign_registry_cannot_prune_storage_or_advance_clock() {
    let mut reg = Registry::new();
    let a = install(&mut reg, "alpha", false);
    let mut foreign = Registry::new();
    let f = install(&mut foreign, "alpha", false);
    assert_eq!(a.id(), f.id());
    assert_ne!(reg.identity(), foreign.identity());
    let mut r = Runtime::new(&reg).unwrap();
    let t = r.attach(&reg, &a, context(1, ContextKind::Worker)).unwrap();
    let req = r
        .submit(&reg, t, op(json!({"op":"set","items":{"keep":7}})))
        .unwrap();
    r.pump(&reg, 1, 1).unwrap();
    complete(&mut r, &reg, t, req).unwrap();
    assert_eq!(
        r.attach(&foreign, &f, context(2, ContextKind::Worker)),
        Err(ApiError::ForeignRegistry)
    );
    assert_eq!(r.poll(&foreign, t), Err(ApiError::ForeignRegistry));
    assert_eq!(r.snapshot(&foreign), Err(ApiError::ForeignRegistry));
    assert_eq!(
        r.pump(&foreign, 1_000_000, 1),
        Err(ApiError::ForeignRegistry)
    );
    let req = r
        .submit(&reg, t, op(json!({"op":"get","keys":"keep"})))
        .unwrap();
    r.pump(&reg, 2, 1).unwrap();
    assert_eq!(complete(&mut r, &reg, t, req), Ok(json!({"keep":7})));
    let snapshot = r.snapshot(&reg).unwrap();
    let mut other = Runtime::new(&foreign).unwrap();
    assert_eq!(
        other.restore(&reg, &snapshot),
        Err(ApiError::ForeignRegistry)
    );
    assert_eq!(
        other.restore(&foreign, &snapshot),
        Err(ApiError::InvalidSnapshot)
    );
}

// Actual QuickJS integration of checked-in trusted fixtures only. The existing
// production JS realm deliberately rejects pending Promise jobs. We preserve
// that policy: traditional callback APIs settle via explicit host event drain.
mod fixture_js {
    use super::*;
    use rquickjs::{Ctx, Exception, Function, Object, function::Func};
    use space_browser::html;
    use space_browser_js::{CallbackId, DocumentKey, Limits, Origin, Realm, ResultValue};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    type Host = Rc<RefCell<Runtime>>;
    type Authority = Rc<RefCell<Registry>>;
    fn reply(res: std::result::Result<Value, ApiError>) -> String {
        match res {
            Ok(v) => json!({"ok":true,"request":v["request"],"accepted":v["accepted"]}),
            Err(e) => json!({"ok":false,"error":e.code()}),
        }
        .to_string()
    }
    fn with_host<T>(
        host: &Host,
        registry: &Authority,
        f: impl FnOnce(&mut Runtime, &Registry) -> std::result::Result<T, ApiError>,
    ) -> std::result::Result<T, ApiError> {
        let reg = registry.try_borrow().map_err(|_| ApiError::Busy)?;
        let mut h = host.try_borrow_mut().map_err(|_| ApiError::Busy)?;
        f(&mut h, &reg)
    }
    struct Fixture {
        realm: Realm,
        key: DocumentKey,
        token: ContextToken,
        callback: CallbackId,
        host: Host,
        registry: Authority,
    }
    impl Fixture {
        fn new(
            host: Host,
            registry: Authority,
            extension: &ExtensionKey,
            identity: DocumentIdentity,
            name: &str,
        ) -> Self {
            let token = host
                .borrow_mut()
                .attach(&registry.borrow(), extension, identity)
                .unwrap();
            let key = DocumentKey::new(
                identity.frame,
                identity.navigation,
                Origin::fixture(name).unwrap(),
            )
            .unwrap();
            let doc = html::parse(
                b"<main>Trusted extension runtime test</main>",
                html::Limits::default(),
                html::ScanMode::Scalar,
            )
            .unwrap();
            let mut realm = Realm::new_fixture(key.clone(), &doc, Limits::default()).unwrap();
            let id = host
                .borrow()
                .extension_id(&registry.borrow(), token)
                .unwrap()
                .as_str()
                .to_owned();
            let callback = Rc::new(Cell::new(None));
            let out = callback.clone();
            let h = host.clone();
            let r = registry.clone();
            realm
                .install_binding(&key, move |ctx, registrar| {
                    let obj = Object::new(ctx.clone())?;
                    obj.set("id", id)?;
                    let hh = h.clone();
                    let rr = r.clone();
                    let charge = registrar.clone();
                    obj.set(
                        "submit",
                        Func::from(
                            move |ctx: Ctx<'_>, raw: String| -> rquickjs::Result<String> {
                                charge.charge(&ctx).map_err(|_| {
                                    Exception::throw_message(
                                        &ctx,
                                        "fixture callback budget exhausted",
                                    )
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
                            move |ctx: Ctx<'_>,
                                  kind: String,
                                  enabled: bool|
                                  -> rquickjs::Result<String> {
                                charge.charge(&ctx).map_err(|_| {
                                    Exception::throw_message(
                                        &ctx,
                                        "fixture callback budget exhausted",
                                    )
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
                            move |ctx: Ctx<'_>,
                                  id: String,
                                  raw: String|
                                  -> rquickjs::Result<String> {
                                charge.charge(&ctx).map_err(|_| {
                                    Exception::throw_message(
                                        &ctx,
                                        "fixture callback budget exhausted",
                                    )
                                })?;
                                let parsed = if raw.len() > 64 * 1024 {
                                    Err(ApiError::Quota)
                                } else {
                                    serde_json::from_str::<Value>(&raw)
                                        .map_err(|_| ApiError::InvalidRequest)
                                };
                                Ok(reply(RequestId::parse_wire(&id).and_then(|id| {
                                    parsed.and_then(|v| {
                                        with_host(&hh, &rr, |h, r| {
                                            h.respond(r, token, id, v)
                                                .map(|x| json!({"accepted":x}))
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
                                    Exception::throw_message(
                                        &ctx,
                                        "fixture callback budget exhausted",
                                    )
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
                                Exception::throw_message(
                                    &owner,
                                    "fixture callback retention rejected",
                                )
                            })?;
                            out.set(Some(id));
                            Ok(true)
                        }),
                    )?;
                    ctx.globals().set("__spaceExtensionFixtureHost", obj)?;
                    ctx.eval::<(), _>(include_str!("../fixtures/bootstrap.js"))?;
                    Ok(())
                })
                .unwrap();
            Self {
                realm,
                key,
                token,
                callback: callback.get().unwrap(),
                host,
                registry,
            }
        }
        fn eval(&mut self, source: &str) -> ResultValue {
            self.realm.evaluate(&self.key, source).unwrap()
        }
        fn json(&mut self, source: &str) -> Value {
            match self.eval(source) {
                ResultValue::Json(v) => v,
                x => panic!("{x:?}"),
            }
        }
        fn drain(&mut self) {
            for _ in 0..64 {
                let event =
                    with_host(&self.host, &self.registry, |h, r| h.poll(r, self.token)).unwrap();
                let Some(event) = event else {
                    return;
                };
                assert_eq!(
                    self.realm
                        .invoke_callback(&self.key, self.callback, &event.wire())
                        .unwrap(),
                    ResultValue::Json(json!(true))
                );
            }
            panic!("fixture bounded event drain exhausted");
        }
    }
    #[test]
    fn actual_mv3_js_callback_storage_and_runtime_messages_across_realms() {
        let mut reg = Registry::new();
        let a = install(&mut reg, "alpha", false);
        let b = install(&mut reg, "beta", false);
        let id = a.id().as_str().to_owned();
        let authority = Rc::new(RefCell::new(reg));
        let host = Rc::new(RefCell::new(Runtime::new(&authority.borrow()).unwrap()));
        let mut worker = Fixture::new(
            host.clone(),
            authority.clone(),
            &a,
            context(1, ContextKind::Worker),
            "extension-api-alpha-worker",
        );
        let mut page = Fixture::new(
            host.clone(),
            authority.clone(),
            &a,
            context(2, ContextKind::ExtensionPage),
            "extension-api-alpha-page",
        );
        let mut unrelated = Fixture::new(
            host.clone(),
            authority.clone(),
            &b,
            context(3, ContextKind::ExtensionPage),
            "extension-api-beta",
        );
        assert_eq!(worker.json("chrome.runtime.id"), json!(id));
        assert_eq!(
            worker.json("typeof __spaceExtensionFixtureHost"),
            json!("undefined")
        );
        assert_ne!(unrelated.json("chrome.runtime.id"), json!(id));
        worker.eval(include_str!("../fixtures/alpha/worker.js"));
        assert_eq!(page.json("globalThis.finished = false; chrome.storage.local.set({value:5},()=>{finished=true}); finished"),json!(false));
        with_host(&host, &authority, |h, r| h.pump(r, 1, 1)).unwrap();
        page.drain();
        worker.drain();
        assert_eq!(page.json("finished"), json!(true));
        assert_eq!(
            worker.json("changes[0]"),
            json!([{"value":{"newValue":5}},"local"])
        );
        worker.eval("globalThis.result = null; chrome.storage.local.get('value',x=>{result=x});");
        unrelated
            .eval("globalThis.result = null; chrome.storage.local.get('value',x=>{result=x});");
        with_host(&host, &authority, |h, r| h.pump(r, 2, 2)).unwrap();
        worker.drain();
        unrelated.drain();
        assert_eq!(worker.json("result"), json!({"value":5}));
        assert_eq!(unrelated.json("result"), json!({}));
        page.eval("globalThis.answer=null; chrome.runtime.sendMessage({ask:9},x=>{answer=x});");
        assert_eq!(worker.json("received.length"), json!(0));
        with_host(&host, &authority, |h, r| h.pump(r, 3, 1)).unwrap();
        worker.drain();
        page.drain();
        assert_eq!(page.json("answer"), json!({"answer":10,"sender":id}));
        page.eval("answer=null; chrome.runtime.sendMessage({defer:true},x=>{answer=x});");
        with_host(&host, &authority, |h, r| h.pump(r, 4, 1)).unwrap();
        worker.drain();
        page.drain();
        assert_eq!(page.json("answer"), Value::Null);
        worker.eval("replyLater({delayed:true})");
        page.drain();
        assert_eq!(page.json("answer"), json!({"delayed":true}));
        unrelated.eval("globalThis.err='';chrome.runtime.sendMessage({},()=>{err=chrome.runtime.lastError.message});");
        with_host(&host, &authority, |h, r| h.pump(r, 5, 1)).unwrap();
        unrelated.drain();
        assert_eq!(unrelated.json("err"), json!("no_receiver"));
        assert_eq!(
            unrelated.json("typeof chrome.runtime.lastError"),
            json!("undefined")
        );
        assert_eq!(unrelated.json("(() => { try { chrome.storage.local.get(null); } catch (e) { return e.message.includes('Callback required'); } return false; })()"),json!(true));
        assert!(!page.realm.poisoned() && !worker.realm.poisoned() && !unrelated.realm.poisoned());
    }
}
