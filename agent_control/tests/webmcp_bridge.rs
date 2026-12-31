use serde_json::{Value, json};
use space_browser::layout::Viewport;
use space_browser_agent_control::{Scopes, Session};
fn session() -> Session {
    Session::new(
        [
            ("first".into(), b"<p>First</p>".to_vec()),
            ("second".into(), b"<p>Second</p>".to_vec()),
        ]
        .into(),
        "first",
        Viewport {
            width: 200,
            height: 200,
        },
        Scopes {
            navigate: true,
            ..Default::default()
        },
    )
    .unwrap()
}
fn context(s: &mut Session) -> Value {
    s.call("browser.session", &json!({})).unwrap()["context"].clone()
}
fn prepare(s: &mut Session, c: &Value, name: &str, input: Value) -> u64 {
    s.call(
        "webmcp.prepare",
        &json!({"context":c,"name":name,"input":input}),
    )
    .unwrap()["request"]
        .as_u64()
        .unwrap()
}
#[test]
fn actual_registry_fixture_requires_trusted_approval_and_exact_input() {
    let mut s = session();
    let c = context(&mut s);
    assert!(s.call("webmcp.discover", &json!({"context":c})).is_err());
    s.enable_webmcp_fixture("first", "original".into()).unwrap();
    let discovered = s.call("webmcp.discover", &json!({"context":c})).unwrap();
    let tools = discovered["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert!(tools.iter().all(|t| t["requires_host_approval"] == true));
    assert!(
        s.call(
            "webmcp.prepare",
            &json!({"context":c,"name":"replace_note","input":{"wrong":42}})
        )
        .is_err()
    );
    let write = prepare(&mut s, &c, "replace_note", json!({"note":"next"}));
    let p = s
        .call("webmcp.status", &json!({"context":c,"request":write}))
        .unwrap();
    assert_eq!(p["status"], "pending_host_approval");
    assert!(
        s.call("webmcp.approve", &json!({"context":c,"request":write}))
            .is_err()
    );
    assert!(
        s.call(
            "webmcp.status",
            &json!({"context":c,"request":write,"approve":true})
        )
        .is_err()
    );
    let read = prepare(&mut s, &c, "read_note", json!({}));
    let review = s.review_webmcp(&c, read).unwrap();
    assert_eq!(review.origin(), "local:first");
    assert_eq!(
        s.decide_webmcp(&review, true).unwrap()["result"]["note"],
        "original"
    );
    let review = s.review_webmcp(&c, write).unwrap();
    assert_eq!(review.input(), &json!({"note":"next"}));
    assert_eq!(review.tool(), "replace_note");
    assert_eq!(
        s.decide_webmcp(&review, true).unwrap()["status"],
        "complete"
    );
    assert!(s.decide_webmcp(&review, true).is_err());
    let out = s
        .call("webmcp.status", &json!({"context":c,"request":write}))
        .unwrap();
    assert_eq!(out["result"]["note"], "next");
    assert_eq!(out["untrusted_content"], true);
    let read = prepare(&mut s, &c, "read_note", json!({}));
    let review = s.review_webmcp(&c, read).unwrap();
    assert_eq!(
        s.decide_webmcp(&review, true).unwrap()["result"]["note"],
        "next"
    );
}
#[test]
fn deny_cross_session_navigation_and_stale_review_are_fail_closed() {
    let mut s = session();
    s.enable_webmcp_fixture("first", "original".into()).unwrap();
    s.enable_webmcp_fixture("second", "other".into()).unwrap();
    let c = context(&mut s);
    let denied = prepare(&mut s, &c, "replace_note", json!({"note":"denied"}));
    let review = s.review_webmcp(&c, denied).unwrap();
    assert_eq!(s.decide_webmcp(&review, false).unwrap()["status"], "denied");
    assert!(s.decide_webmcp(&review, true).is_err());
    let pending = prepare(&mut s, &c, "replace_note", json!({"note":"stale"}));
    let review = s.review_webmcp(&c, pending).unwrap();
    let mut foreign = session();
    foreign
        .enable_webmcp_fixture("first", "foreign".into())
        .unwrap();
    let fc = context(&mut foreign);
    assert_ne!(fc, c);
    let _foreign = prepare(&mut foreign, &fc, "replace_note", json!({"note":"other"}));
    assert!(foreign.decide_webmcp(&review, true).is_err());
    let nav = s
        .call("browser.navigate", &json!({"context":c,"page":"second"}))
        .unwrap();
    let nc = nav["context"].clone();
    assert!(s.decide_webmcp(&review, true).is_err());
    assert!(
        s.call("webmcp.status", &json!({"context":c,"request":pending}))
            .is_err()
    );
    assert!(
        s.call("webmcp.status", &json!({"context":nc,"request":pending}))
            .is_err()
    );
    let read = prepare(&mut s, &nc, "read_note", json!({}));
    let review = s.review_webmcp(&nc, read).unwrap();
    assert_eq!(
        s.decide_webmcp(&review, true).unwrap()["result"]["note"],
        "other"
    );
}
#[test]
fn request_capacity_is_bounded_even_if_host_does_not_decide() {
    let mut s = session();
    s.enable_webmcp_fixture("first", "note".into()).unwrap();
    let c = context(&mut s);
    for _ in 0..16 {
        prepare(&mut s, &c, "read_note", json!({}));
    }
    assert!(
        s.call(
            "webmcp.prepare",
            &json!({"context":c,"name":"read_note","input":{}})
        )
        .is_err()
    );
}
