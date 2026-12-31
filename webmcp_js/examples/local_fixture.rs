//! Explicit trusted local operator demonstration. No remote listener/JS eval
//! endpoint and no approval from browser script.
use serde_json::json;
use space_browser::html::{self, ScanMode};
use space_browser_js::{DocumentKey, Limits, Origin as RealmOrigin, Realm};
use space_browser_webmcp::{Caller, FrameId, Origin, Registry, UserDecision};
use space_browser_webmcp_js::{DispatchOutcome, FixtureBinding};
use std::{
    cell::RefCell,
    io::{self, Write},
    rc::Rc,
    time::{Duration, Instant},
};
fn main() {
    let registry = Rc::new(RefCell::new(Registry::new()));
    let doc = registry
        .borrow_mut()
        .navigate(
            FrameId(1),
            Origin::fixture("local-demo").unwrap(),
            None,
            true,
        )
        .unwrap()
        .document;
    let key = DocumentKey::new(
        doc.frame().0,
        doc.generation(),
        RealmOrigin::fixture("local-demo").unwrap(),
    )
    .unwrap();
    let dom = html::parse(
        include_bytes!("../fixtures/local.html"),
        html::Limits::default(),
        ScanMode::Auto,
    )
    .unwrap();
    let mut realm = Realm::new_fixture(
        key,
        &dom,
        Limits {
            turn: Duration::from_millis(500),
            ..Default::default()
        },
    )
    .unwrap();
    let mut binding = FixtureBinding::install(registry.clone(), doc, &mut realm).unwrap();
    binding
        .evaluate_fixture(&mut realm, include_str!("../fixtures/provider.js"))
        .unwrap();
    let agent = Caller::Browser(registry.borrow_mut().grant_agent(doc).unwrap());
    let tool = registry.borrow().discover(&agent, doc).unwrap().remove(0);
    let start = Instant::now();
    let time = || u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let req = registry
        .borrow_mut()
        .prepare(agent, tool.handle, json!({"delta":3}), time())
        .unwrap();
    {
        let r = registry.borrow();
        let canonical = r.approval_request(req.id).unwrap();
        println!("Origin (trusted host): {}", canonical.tool.origin.as_str());
        println!("Tool: {}", canonical.tool.name);
        println!("Input: {}", canonical.input);
        println!(
            "Description (untrusted page metadata): {}",
            canonical.tool.description
        );
    }
    print!(
        "Type APPROVE to perform this one in-memory local call within 30 seconds; anything else denies: "
    );
    io::stdout().flush().unwrap();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    let decision = if line.trim() == "APPROVE" {
        UserDecision::Approve
    } else {
        UserDecision::Deny
    };
    let result = registry.borrow_mut().decide(req.id, decision, time());
    let Ok(approval) = result else {
        println!("Denied or expired; no callback executed.");
        return;
    };
    let execution = registry.borrow_mut().begin(approval, time()).unwrap();
    match binding.dispatch(&mut realm, &execution, time()).unwrap() {
        DispatchOutcome::Completed(result) => {
            println!("Result (untrusted page content): {}", result.value)
        }
        DispatchOutcome::Failed(result) => println!("Provider failed: {:?}", result.kind),
    }
}
