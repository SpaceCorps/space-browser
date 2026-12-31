use super::*;
use rquickjs::{Error as JsError, function::Func};
use serde_json::json;
use space_browser::html::{self, ScanMode};
fn key(n: u64, origin: &str) -> DocumentKey {
    DocumentKey::new(1, n, Origin::canonical_web(origin).unwrap()).unwrap()
}
fn doc(source: &str) -> Document {
    html::parse(source.as_bytes(), html::Limits::default(), ScanMode::Auto).unwrap()
}
fn limits() -> Limits {
    Limits {
        turn: Duration::from_millis(500),
        ..Default::default()
    }
}
fn realm(k: &DocumentKey) -> Realm {
    Realm::new_fixture(k.clone(),&doc("<main id='summary'>World <b>content</b></main><p id='summary'>duplicate</p><p id='__proto__'>safe key</p>"),limits()).unwrap()
}
fn value(v: Value) -> Result<ResultValue, Error> {
    Ok(ResultValue::Json(v))
}
#[test]
fn actual_javascript_closures_class_and_arithmetic() {
    let k = key(1, "https://one.example");
    let mut r = realm(&k);
    assert_eq!(
        r.evaluate(
            &k,
            "let counter = 0; const advance = (n) => { counter += n; return counter; }; advance(3)"
        ),
        value(json!(3))
    );
    assert_eq!(r.evaluate(&k, "advance(4)"), value(json!(7)));
    assert_eq!(r.evaluate(&k,"class Crew { constructor(x){this.x=x;} total(){return this.x.map(v => v*2).reduce((a,b)=>a+b,0);} }; new Crew([1,2,3]).total()"),value(json!(12)));
}
#[test]
fn actual_dom_projection_reads_tree_order_and_does_not_mutate_host() {
    let k = key(1, "https://one.example");
    let d = doc(
        "<main id='summary'>World <b>content</b></main><p id='summary'>duplicate</p><i id='__proto__'>safe key</i>",
    );
    let mut r = Realm::new_fixture(k.clone(), &d, limits()).unwrap();
    assert_eq!(r.evaluate(&k,"[document.getElementById('summary').tagName, document.getElementById('summary').textContent, document.getElementById('missing'), document.getElementById('__proto__').textContent]"),value(json!(["MAIN","World content",null,"safe key"])));
    assert_eq!(
        r.evaluate(
            &k,
            "'use strict'; document.getElementById('summary').textContent = 'injected'"
        ),
        Err(Error::Script)
    );
    assert!(r.poisoned());
    assert_eq!(
        d.text_content(d.first_element("main").unwrap()).as_deref(),
        Some("World content")
    );
}
#[test]
fn fresh_runtime_and_document_origin_refuse_stale_navigation() {
    let old = key(1, "https://one.example");
    let same_origin_new = key(2, "https://one.example");
    let other = key(3, "https://two.example");
    let mut a = realm(&old);
    a.evaluate(&old, "globalThis.sessionOnly = 42").unwrap();
    assert_eq!(
        a.evaluate(&same_origin_new, "sessionOnly"),
        Err(Error::StaleDocument)
    );
    assert_eq!(a.evaluate(&other, "sessionOnly"), Err(Error::StaleDocument));
    let mut b = realm(&same_origin_new);
    assert_eq!(
        b.evaluate(&same_origin_new, "typeof sessionOnly"),
        value(json!("undefined"))
    );
    let mut c = realm(&other);
    assert_eq!(
        c.evaluate(&other, "typeof sessionOnly"),
        value(json!("undefined"))
    );
}
#[test]
fn no_host_capabilities_or_blocking_atomics() {
    let k = key(1, "https://one.example");
    let mut r = realm(&k);
    assert_eq!(r.evaluate(&k,"[typeof require,typeof process,typeof std,typeof os,typeof fetch,typeof XMLHttpRequest,typeof WebSocket,typeof SharedArrayBuffer,typeof Atomics,typeof setTimeout,typeof localStorage,typeof console,typeof loadScript]"),value(json!(vec!["undefined";13])));
}
#[test]
fn engine_interrupt_stops_infinite_loop_and_poisoned_realm_fails_closed() {
    let k = key(1, "https://one.example");
    let mut r = realm(&k);
    assert_eq!(r.evaluate(&k, "while (true) {}"), Err(Error::Deadline));
    assert!(r.poisoned());
    assert_eq!(r.evaluate(&k, "1+1"), Err(Error::Poisoned));
}
#[test]
fn cancellation_interrupts_actual_engine_and_stale_handle_does_not_affect_new_realm() {
    let k = key(1, "https://one.example");
    let next = key(2, "https://one.example");
    let mut r = Realm::new_fixture(
        k.clone(),
        &doc("<p>fixture</p>"),
        Limits {
            turn: Duration::from_secs(2),
            ..limits()
        },
    )
    .unwrap();
    let cancel = r.cancellation();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        cancel.cancel()
    });
    assert_eq!(r.evaluate(&k, "for (;;) {}"), Err(Error::Cancelled));
    thread.join().unwrap();
    let mut b = realm(&next);
    assert_eq!(b.evaluate(&next, "2+2"), value(json!(4)));
}
#[test]
fn source_result_heap_and_dom_quotas() {
    let k = key(1, "https://one.example");
    let d = doc("<p id='x'>hello</p>");
    let l = Limits {
        source_bytes: 256,
        result_bytes: 20,
        heap_bytes: 2 * 1024 * 1024,
        ..limits()
    };
    let mut r = Realm::new_fixture(k.clone(), &d, l).unwrap();
    assert_eq!(r.evaluate(&k, &"x".repeat(257)), Err(Error::SourceQuota));
    assert_eq!(r.evaluate(&k, "'a'.repeat(100)"), Err(Error::ResultQuota));
    let mut r = Realm::new_fixture(k.clone(), &d, l).unwrap();
    assert_eq!(
        r.evaluate(&k, "'x'.repeat(20 * 1024 * 1024)"),
        Err(Error::Script)
    );
    let over = doc(&format!("<p id='x'>{}</p>", "x".repeat(4097)));
    assert!(matches!(
        Realm::new_fixture(k.clone(), &over, limits()),
        Err(Error::DomQuota)
    ));
}
#[test]
fn async_jobs_are_never_silently_executed() {
    let k = key(1, "https://one.example");
    let mut r = realm(&k);
    assert_eq!(
        r.evaluate(
            &k,
            "Promise.resolve(1).then(() => { globalThis.leak = true }); 0"
        ),
        Err(Error::PendingJobs)
    );
    assert!(r.poisoned());
    let mut r = realm(&k);
    assert_eq!(
        r.evaluate(&k, "Promise.resolve(5)"),
        Err(Error::UnsupportedValue)
    );
}
fn binding(r: &mut Realm, k: &DocumentKey) -> Rc<RefCell<Vec<CallbackId>>> {
    let ids = Rc::new(RefCell::new(Vec::new()));
    let out = ids.clone();
    r.install_binding(k, move |ctx, registrar| {
        ctx.globals().set(
            "registerFixture",
            Func::from(move |f: Function<'_>| -> rquickjs::Result<()> {
                let owner = f.ctx().clone();
                let id = registrar.retain(&owner, f).map_err(|_| JsError::Unknown)?;
                out.borrow_mut().push(id);
                Ok(())
            }),
        )?;
        Ok(())
    })
    .unwrap();
    ids
}
#[test]
fn actual_script_registration_retains_exact_function_and_closure_in_realm() {
    let k = key(1, "https://one.example");
    let other = key(2, "https://one.example");
    let mut a = realm(&k);
    let ids = binding(&mut a, &k);
    a.evaluate(&k,"let original = (() => { let calls=0; return input => ({n:input.n+1,calls:++calls}); })(); registerFixture(original)").unwrap();
    let id = ids.borrow()[0];
    a.evaluate(&k, "original = () => ({n:-1}); null").unwrap();
    assert_eq!(
        a.invoke_callback(&k, id, &json!({"n":3})),
        value(json!({"n":4,"calls":1}))
    );
    assert_eq!(
        a.invoke_callback(&k, id, &json!({"n":7})),
        value(json!({"n":8,"calls":2}))
    );
    assert_eq!(
        a.invoke_callback(&other, id, &json!({})),
        Err(Error::StaleDocument)
    );
    let mut b = realm(&other);
    let newids = binding(&mut b, &other);
    b.evaluate(&other, "registerFixture(input => input)")
        .unwrap();
    assert_eq!(newids.borrow()[0].serial(), id.serial());
    assert_eq!(
        b.invoke_callback(&other, id, &json!({})),
        Err(Error::UnknownCallback)
    );
    assert!(a.remove_callback(&k, id).unwrap());
    assert_eq!(
        a.invoke_callback(&k, id, &json!({})),
        Err(Error::UnknownCallback)
    );
}
#[test]
fn callback_registration_quota_is_enforced() {
    let k = key(1, "https://one.example");
    let mut r = realm(&k);
    let ids = binding(&mut r, &k);
    assert_eq!(
        r.evaluate(&k, "for(let i=0;i<65;i++)registerFixture(() => i); null"),
        Err(Error::Script)
    );
    assert_eq!(ids.borrow().len(), 64);
    assert!(r.poisoned());
}
#[test]
fn identity_rejects_noncanonical_authority_and_zero_ids() {
    for bad in [
        "file:///tmp/x",
        "https://user@one.example",
        "https://one.example/path",
        "https://One.example",
        "https://one.example:443",
        "https://one.example:0",
        "https://one.example:0044",
        "https://one.example?x=y",
    ] {
        assert!(Origin::canonical_web(bad).is_err(), "{bad}")
    }
    assert!(Origin::canonical_web("https://[::1]:8443").is_ok());
    assert!(DocumentKey::new(0, 1, Origin::Opaque(1)).is_err());
    assert!(DocumentKey::new(1, 1, Origin::Opaque(0)).is_err());
}

#[test]
fn exact_retained_callback_honors_remaining_host_deadline() {
    let k = key(1, "https://one.example");
    let mut r = realm(&k);
    let ids = binding(&mut r, &k);
    r.evaluate(&k, "registerFixture(() => { while(true){} })")
        .unwrap();
    let id = ids.borrow()[0];
    assert_eq!(
        r.invoke_callback_bounded(&k, id, &json!({}), Duration::ZERO),
        Err(Error::Deadline)
    );
    assert!(!r.poisoned());
    assert_eq!(
        r.invoke_callback_bounded(&k, id, &json!({}), Duration::from_millis(40)),
        Err(Error::Deadline)
    );
    assert!(r.poisoned());
}

#[test]
fn prepared_fixture_function_retains_actual_closure_and_exact_source() {
    let k = DocumentKey::new(1, 1, Origin::fixture("compiled").unwrap()).unwrap();
    let mut r = realm(&k);
    let source = "(() => { let n = 0; return x => { n += x; return n; }; })()";
    let f = r.prepare_fixture_function(&k, source).unwrap();
    assert_eq!(f.source(), source);
    assert!(f.preparation().engine_heap_after > 0);
    assert_eq!(
        r.invoke_fixture_function(&k, &f, &json!(3)).unwrap().0,
        ResultValue::Json(json!(3))
    );
    assert_eq!(
        r.invoke_fixture_function(&k, &f, &json!(4)).unwrap().0,
        ResultValue::Json(json!(7))
    );
    // Preparing identical source again creates a fresh closure; no observable evaluation is skipped.
    let other = r.prepare_fixture_function(&k, source).unwrap();
    assert_eq!(
        r.invoke_fixture_function(&k, &other, &json!(2)).unwrap().0,
        ResultValue::Json(json!(2))
    );
    assert!(r.release_fixture_function(&k, f).unwrap());
}

#[test]
fn prepared_function_refuses_foreign_realm_generation_web_and_overquota() {
    let k = DocumentKey::new(1, 1, Origin::fixture("compiled").unwrap()).unwrap();
    let next = DocumentKey::new(1, 2, Origin::fixture("compiled").unwrap()).unwrap();
    let mut first = realm(&k);
    let f = first.prepare_fixture_function(&k, "x => x + 1").unwrap();
    let mut foreign = realm(&k);
    assert_eq!(
        foreign
            .invoke_fixture_function(&k, &f, &json!(1))
            .unwrap_err(),
        Error::UnknownCallback
    );
    let mut replacement = realm(&next);
    assert_eq!(
        replacement
            .invoke_fixture_function(&next, &f, &json!(1))
            .unwrap_err(),
        Error::StaleDocument
    );
    let web = key(3, "https://example.test");
    assert_eq!(
        realm(&web)
            .prepare_fixture_function(&web, "x=>x")
            .unwrap_err(),
        Error::Identity
    );
    assert_eq!(
        first
            .prepare_fixture_function(&k, &"x".repeat(limits().source_bytes + 1))
            .unwrap_err(),
        Error::SourceQuota
    );
    assert!(first.release_fixture_function(&k, f).unwrap());
}

#[test]
fn prepared_fixture_reuse_obeys_deadline_cancel_and_callback_quota() {
    let k = DocumentKey::new(1, 1, Origin::fixture("compiled").unwrap()).unwrap();
    let mut r = realm(&k);
    let f = r.prepare_fixture_function(&k, "x=>x").unwrap();
    r.cancellation().cancel();
    assert_eq!(
        r.invoke_fixture_function(&k, &f, &json!(1)).unwrap_err(),
        Error::Cancelled
    );
    let mut timed = Realm::new_fixture(
        k.clone(),
        &doc("<p>fixture</p>"),
        Limits {
            turn: Duration::from_millis(20),
            ..Default::default()
        },
    )
    .unwrap();
    let f = timed
        .prepare_fixture_function(&k, "x=>{while(true){}} ")
        .unwrap();
    assert_eq!(
        timed
            .invoke_fixture_function(&k, &f, &json!(0))
            .unwrap_err(),
        Error::Deadline
    );
    assert!(timed.poisoned());
    let mut quota = realm(&k);
    let mut handles = Vec::new();
    for _ in 0..64 {
        handles.push(quota.prepare_fixture_function(&k, "x=>x").unwrap());
    }
    assert!(
        quota
            .release_fixture_function(&k, handles.pop().unwrap())
            .unwrap()
    );
    handles.push(quota.prepare_fixture_function(&k, "x=>x").unwrap());
    assert_eq!(
        quota.prepare_fixture_function(&k, "x=>x").unwrap_err(),
        Error::CallbackQuota
    );
}

#[test]
fn trusted_fixture_script_discards_completion_but_preserves_state_and_limits() {
    let k = DocumentKey::new(1, 1, Origin::fixture("script").unwrap()).unwrap();
    let mut r = realm(&k);
    r.evaluate_fixture_script(&k, "globalThis.counter=3; (()=>42)")
        .unwrap();
    assert_eq!(r.evaluate(&k, "counter"), value(json!(3)));
    let web = key(2, "https://example.test");
    assert_eq!(
        realm(&web).evaluate_fixture_script(&web, "1"),
        Err(Error::Identity)
    );
    assert_eq!(
        r.evaluate_fixture_script(&k, &"x".repeat(limits().source_bytes + 1)),
        Err(Error::SourceQuota)
    );
}
