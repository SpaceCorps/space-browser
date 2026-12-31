use super::*;
use serde_json::json;
use space_browser::html::{self, ScanMode};
use space_browser_js::Limits;
use space_browser_webmcp::{Caller, FrameId, Origin, UserDecision};
const COUNTER: &str = r#"let counter=0;
let original = input => {counter += input.delta;return {value:counter, label:document.getElementById('summary').textContent}};
let receipt = spaceBrowserFixture.registerTool({name:'advance',description:'Advance local fixture counter',
 inputSchema:{type:'object',properties:{delta:{type:'integer',minimum:1,maximum:5}},required:['delta'],additionalProperties:false},
 outputSchema:{type:'object',properties:{value:{type:'integer'},label:{type:'string'}},required:['value','label'],additionalProperties:false},
 annotations:{readOnlyHint:true,untrustedContentHint:true}}, original);
original = () => ({value:-999,label:'wrong callback'});
receipt"#;
const SIMPLE: &str = r#"{name:'local',description:'Local fixture action',inputSchema:{type:'object',additionalProperties:false},outputSchema:{type:'integer'}}"#;
fn make_realm(doc: DocumentHandle, name: &str) -> Realm {
    let key = DocumentKey::new(
        doc.frame().0,
        doc.generation(),
        RealmOrigin::fixture(name).unwrap(),
    )
    .unwrap();
    let html = html::parse(
        b"<main id='summary'>Irdell fixture</main>",
        html::Limits::default(),
        ScanMode::Auto,
    )
    .unwrap();
    Realm::new_fixture(
        key,
        &html,
        Limits {
            turn: Duration::from_millis(300),
            ..Default::default()
        },
    )
    .unwrap()
}
fn setup() -> (
    SharedRegistry,
    DocumentHandle,
    Caller,
    Realm,
    FixtureBinding,
) {
    let r = Rc::new(RefCell::new(Registry::new()));
    let doc = r
        .borrow_mut()
        .navigate(FrameId(1), Origin::fixture("approved").unwrap(), None, true)
        .unwrap()
        .document;
    let c = Caller::Browser(r.borrow_mut().grant_agent(doc).unwrap());
    let mut realm = make_realm(doc, "approved");
    let b = FixtureBinding::install(r.clone(), doc, &mut realm).unwrap();
    (r, doc, c, realm, b)
}
fn tool(r: &SharedRegistry, d: DocumentHandle, c: &Caller, name: &str) -> ToolHandle {
    r.borrow()
        .discover(c, d)
        .unwrap()
        .into_iter()
        .find(|t| t.name == name)
        .unwrap()
        .handle
}
fn approved(r: &SharedRegistry, c: &Caller, t: ToolHandle, input: Value, now: u64) -> Execution {
    let req = r.borrow_mut().prepare(c.clone(), t, input, now).unwrap();
    let approval = r
        .borrow_mut()
        .decide(req.id, UserDecision::Approve, now + 1)
        .unwrap();
    r.borrow_mut().begin(approval, now + 2).unwrap()
}
#[test]
fn actual_retained_js_dom_callback_requires_approval_and_never_replays() {
    let (r, d, c, mut realm, mut bridge) = setup();
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, COUNTER).unwrap(),
        ResultValue::Json(json!(1))
    );
    let t = tool(&r, d, &c, "advance");
    assert_eq!(bridge.retained_count(), 1);
    assert!(
        r.borrow_mut()
            .prepare(c.clone(), t, json!({"delta":0}), 0)
            .is_err()
    );
    let req = r
        .borrow_mut()
        .prepare(c.clone(), t, json!({"delta":3}), 0)
        .unwrap();
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, "counter").unwrap(),
        ResultValue::Json(json!(0))
    );
    assert_eq!(
        r.borrow_mut().decide(req.id, UserDecision::Deny, 1),
        Err(RegistryError::Denied)
    );
    let e = approved(&r, &c, t, json!({"delta":3}), 10);
    let DispatchOutcome::Completed(result) = bridge.dispatch(&mut realm, &e, 13).unwrap() else {
        panic!("expected real callback")
    };
    assert!(result.untrusted_content);
    assert_eq!(result.origin, Origin::fixture("approved").unwrap());
    assert_eq!(result.value, json!({"value":3,"label":"Irdell fixture"}));
    assert!(matches!(
        bridge.dispatch(&mut realm, &e, 1000),
        Err(Error::Registry(RegistryError::UnknownExecution))
    ));
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, "counter").unwrap(),
        ResultValue::Json(json!(3))
    );
    let e = approved(&r, &c, t, json!({"delta":2}), 2000);
    r.borrow_mut().cancel(e.id()).unwrap();
    assert!(matches!(
        bridge.dispatch(&mut realm, &e, 2003),
        Err(Error::Registry(RegistryError::UnknownExecution))
    ));
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, "counter").unwrap(),
        ResultValue::Json(json!(3))
    );
    let e = approved(&r, &c, t, json!({"delta":2}), 3000);
    let DispatchOutcome::Completed(result) = bridge.dispatch(&mut realm, &e, 3003).unwrap() else {
        panic!()
    };
    assert_eq!(result.value["value"], 5);
}
#[test]
fn registration_duplicate_schema_reject_rolls_back_retained_function() {
    let (r, d, c, mut realm, mut bridge) = setup();
    let script = format!(
        "let first=spaceBrowserFixture.registerTool({SIMPLE},()=>7); let rejected=0; for(let i=0;i<20;i++){{try{{spaceBrowserFixture.registerTool({SIMPLE},()=>99)}}catch(e){{rejected++}}}}; try{{spaceBrowserFixture.registerTool({{name:'bad',description:'bad',inputSchema:{{type:'string',pattern:'x'}}}},()=>1)}}catch(e){{rejected++}}; rejected"
    );
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, &script).unwrap(),
        ResultValue::Json(json!(21))
    );
    assert_eq!(bridge.retained_count(), 1);
    assert_eq!(r.borrow().discover(&c, d).unwrap().len(), 1);
    let t = tool(&r, d, &c, "local");
    let e = approved(&r, &c, t, json!({}), 0);
    let DispatchOutcome::Completed(result) = bridge.dispatch(&mut realm, &e, 3).unwrap() else {
        panic!()
    };
    assert_eq!(result.value, 7);
}
#[test]
fn self_unregistration_drops_result_and_old_receipt_cannot_remove_replacement() {
    let (r, d, c, mut realm, mut bridge) = setup();
    let script = format!(
        "let calls=0; let first=spaceBrowserFixture.registerTool({SIMPLE},()=>{{calls++;spaceBrowserFixture.unregisterTool(first);return calls;}}); first"
    );
    bridge.evaluate_fixture(&mut realm, &script).unwrap();
    let t = tool(&r, d, &c, "local");
    let e = approved(&r, &c, t, json!({}), 0);
    assert!(matches!(
        bridge.dispatch(&mut realm, &e, 3),
        Err(Error::Registry(RegistryError::UnknownExecution))
    ));
    assert_eq!(bridge.take_cancelled(), vec![e.id()]);
    assert_eq!(bridge.retained_count(), 0);
    assert!(r.borrow().discover(&c, d).unwrap().is_empty());
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, "calls").unwrap(),
        ResultValue::Json(json!(1))
    );
    assert!(bridge.dispatch(&mut realm, &e, 1000).is_err());
    let s = format!(
        "let second=spaceBrowserFixture.registerTool({SIMPLE},()=>9); spaceBrowserFixture.unregisterTool(first)"
    );
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, &s).unwrap(),
        ResultValue::Json(json!(false))
    );
    let replacement = tool(&r, d, &c, "local");
    assert_ne!(t, replacement);
    let e = approved(&r, &c, replacement, json!({}), 2000);
    let DispatchOutcome::Completed(out) = bridge.dispatch(&mut realm, &e, 2003).unwrap() else {
        panic!()
    };
    assert_eq!(out.value, 9);
}
#[test]
fn invalid_output_schema_is_rejected_without_retrying_actual_callback() {
    let (r, d, c, mut realm, mut bridge) = setup();
    let s = format!(
        "let actualCalls=0; spaceBrowserFixture.registerTool({SIMPLE},()=>{{actualCalls++; return 'invalid';}})"
    );
    bridge.evaluate_fixture(&mut realm, &s).unwrap();
    let t = tool(&r, d, &c, "local");
    let e = approved(&r, &c, t, json!({}), 0);
    assert!(matches!(
        bridge.dispatch(&mut realm, &e, 3),
        Err(Error::Registry(RegistryError::Schema(_)))
    ));
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, "actualCalls").unwrap(),
        ResultValue::Json(json!(1))
    );
    assert!(bridge.dispatch(&mut realm, &e, 1000).is_err());
}
#[test]
fn wrong_realm_and_navigation_never_execute_stale_function() {
    let (r, d, c, mut realm, mut bridge) = setup();
    bridge.evaluate_fixture(&mut realm, COUNTER).unwrap();
    let t = tool(&r, d, &c, "advance");
    let e = approved(&r, &c, t, json!({"delta":2}), 0);
    let other = r
        .borrow_mut()
        .navigate(FrameId(2), Origin::fixture("second").unwrap(), None, true)
        .unwrap()
        .document;
    let mut other_realm = make_realm(other, "second");
    assert!(matches!(
        FixtureBinding::install(r.clone(), d, &mut other_realm),
        Err(Error::WrongRealm)
    ));
    assert!(matches!(
        bridge.dispatch(&mut other_realm, &e, 3),
        Err(Error::WrongRealm)
    ));
    let nav = r
        .borrow_mut()
        .navigate(FrameId(1), Origin::fixture("approved").unwrap(), None, true)
        .unwrap();
    assert_eq!(nav.cancelled, vec![e.id()]);
    assert_ne!(d, nav.document);
    assert!(bridge.dispatch(&mut realm, &e, 1000).is_err());
    assert!(realm.cancellation().cancelled());
    let mut next = make_realm(nav.document, "approved");
    let mut next_binding = FixtureBinding::install(r.clone(), nav.document, &mut next).unwrap();
    next_binding.evaluate_fixture(&mut next, COUNTER).unwrap();
    let c2 = Caller::Browser(r.borrow_mut().grant_agent(nav.document).unwrap());
    let next_tool = tool(&r, nav.document, &c2, "advance");
    assert_ne!(next_tool, t);
    assert!(next_binding.dispatch(&mut next, &e, 2000).is_err());
    assert_eq!(
        next_binding.evaluate_fixture(&mut next, "counter").unwrap(),
        ResultValue::Json(json!(0))
    );
}

#[test]
fn poisoned_registration_turn_revokes_all_actual_tools_and_owner() {
    let (r, d, c, mut realm, mut bridge) = setup();
    bridge.evaluate_fixture(&mut realm, COUNTER).unwrap();
    let script = format!(
        "spaceBrowserFixture.registerTool({SIMPLE},()=>7); throw new Error('not returned to agent')"
    );
    assert!(matches!(
        bridge.evaluate_fixture(&mut realm, &script),
        Err(Error::Runtime(JsRuntimeError::Script))
    ));
    assert!(!bridge.active());
    assert!(realm.cancellation().cancelled());
    assert_eq!(r.borrow().document_count(), 0);
    assert!(r.borrow().discover(&c, d).is_err());
}
#[test]
fn callback_exception_and_engine_deadline_retire_real_realm_and_pending_calls() {
    for body in ["throw new Error('private exception')", "while(true){}"] {
        let (r, d, c, mut realm, mut bridge) = setup();
        let s = format!("spaceBrowserFixture.registerTool({SIMPLE},()=>{{{body}}})");
        bridge.evaluate_fixture(&mut realm, &s).unwrap();
        let t = tool(&r, d, &c, "local");
        let e = approved(&r, &c, t, json!({}), 0);
        let another = approved(&r, &c, t, json!({}), 10);
        let DispatchOutcome::Failed(out) = bridge.dispatch(&mut realm, &e, 13).unwrap() else {
            panic!()
        };
        assert!(matches!(
            out.kind,
            FailureKind::ScriptException | FailureKind::ProviderAborted
        ));
        assert_eq!(bridge.take_cancelled(), vec![another.id()]);
        assert!(!bridge.active());
        assert!(realm.poisoned());
        assert!(realm.cancellation().cancelled());
        assert_eq!(r.borrow().pending_count(), 0);
        assert!(r.borrow().discover(&c, d).is_err());
    }
}
#[test]
fn dead_lifetime_is_fail_closed_even_when_registry_is_borrowed_during_drop() {
    let (r, d, c, mut realm, mut bridge) = setup();
    bridge.evaluate_fixture(&mut realm, COUNTER).unwrap();
    let t = tool(&r, d, &c, "advance");
    let e = approved(&r, &c, t, json!({"delta":1}), 0);
    // Simulate host accidentally dropping the bridge while an immutable/
    // mutable registry borrow is held. Guard must invalidate first, without
    // depending on a successful RefCell cleanup in Drop.
    let mut registry = r.borrow_mut();
    drop(bridge);
    assert!(!registry.is_registered(t));
    assert!(registry.discover(&c, d).unwrap().is_empty());
    assert!(matches!(
        registry.claim_dispatch(e.id(), e.provider(), 3),
        Err(RegistryError::NotExposed)
    ));
    assert_eq!(registry.close(d).unwrap(), vec![e.id()]);
}
#[test]
fn fixture_only_binding_and_explicit_detach_retire_callbacks() {
    let (r, d, c, mut realm, mut bridge) = setup();
    bridge.evaluate_fixture(&mut realm, COUNTER).unwrap();
    let t = tool(&r, d, &c, "advance");
    let e = approved(&r, &c, t, json!({"delta":1}), 1);
    assert_eq!(bridge.detach(&mut realm).unwrap(), vec![e.id()]);
    assert!(!bridge.active());
    assert_eq!(bridge.retained_count(), 0);
    assert!(r.borrow().discover(&c, d).unwrap().is_empty());
    // Realm itself is still alive after explicit detach, but native binding is inert.
    assert!(!realm.cancellation().cancelled());
    assert_eq!(
        bridge.evaluate_fixture(&mut realm, "1"),
        Err(Error::StaleBinding)
    );
    assert!(!realm.cancellation().cancelled());
    assert_eq!(r.borrow().document_count(), 1);

    let web = r
        .borrow_mut()
        .navigate(
            FrameId(2),
            Origin::web("https://example.test").unwrap(),
            None,
            true,
        )
        .unwrap()
        .document;
    let key = DocumentKey::new(
        2,
        web.generation(),
        RealmOrigin::canonical_web("https://example.test").unwrap(),
    )
    .unwrap();
    let d = html::parse(
        b"<main>fixture</main>",
        html::Limits::default(),
        ScanMode::Auto,
    )
    .unwrap();
    let mut web_realm = Realm::new_fixture(key, &d, Limits::default()).unwrap();
    assert!(matches!(
        FixtureBinding::install(r.clone(), web, &mut web_realm),
        Err(Error::WrongRealm)
    ));
}

#[test]
fn actual_promise_return_is_not_misrepresented_as_supported_webmcp() {
    let (r, d, c, mut realm, mut bridge) = setup();
    let script = format!("spaceBrowserFixture.registerTool({SIMPLE},()=>Promise.resolve(7))");
    bridge.evaluate_fixture(&mut realm, &script).unwrap();
    let t = tool(&r, d, &c, "local");
    let e = approved(&r, &c, t, json!({}), 0);
    let DispatchOutcome::Failed(out) = bridge.dispatch(&mut realm, &e, 3).unwrap() else {
        panic!("async WebMCP is not implemented")
    };
    assert_eq!(out.kind, FailureKind::ScriptException);
    assert!(!bridge.active());
    assert!(r.borrow().discover(&c, d).is_err());
}
