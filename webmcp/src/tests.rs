use super::*;
use serde_json::json;
fn origin(s: &str) -> Origin {
    Origin::web(s).unwrap()
}
fn spec(name: &str) -> ToolSpec {
    ToolSpec{name:name.into(),description:"Untrusted page description".into(),input_schema:Schema::compile(json!({"type":"object","properties":{"count":{"type":"integer","minimum":1,"maximum":3}},"required":["count"],"additionalProperties":false})).unwrap(),output_schema:Some(Schema::compile(json!({"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"],"additionalProperties":false})).unwrap()),annotations:Annotations{read_only_hint:true,..Default::default()},exposed_to_origins:BTreeSet::new(),composed_under_ancestor_origins:BTreeSet::new()}
}
fn setup() -> (Registry, DocumentHandle, Caller, ToolHandle) {
    let mut r = Registry::new();
    let d = r
        .navigate(FrameId(1), origin("https://a.example"), None, true)
        .unwrap()
        .document;
    let a = r.grant_agent(d).unwrap();
    let t = r.register(d, spec("read"), ProviderId(17)).unwrap();
    (r, d, Caller::Browser(a), t)
}
fn approve(r: &mut Registry, caller: Caller, t: ToolHandle, now: u64) -> ApprovalId {
    let req = r.prepare(caller, t, json!({"count":2}), now).unwrap();
    r.decide(req.id, UserDecision::Approve, now + 1).unwrap()
}
#[test]
fn origin_parsing_is_canonical_and_fail_closed() {
    assert_eq!(
        origin("https://EXAMPLE.com:443"),
        origin("https://example.com/")
    );
    assert_eq!(
        origin("https://bücher.example"),
        origin("https://xn--bcher-kva.example")
    );
    assert!(Origin::web("http://127.0.0.1:8080").is_ok());
    assert!(Origin::web("http://[::1]:8080").is_ok());
    for x in [
        "*",
        "null",
        "file:///tmp/x",
        "javascript:hi",
        "data:text/html,x",
        "http://example.com",
        "https://user:pass@example.com",
        "https://example.com/x/..",
        "https://example.com?",
        "https://example.com#",
        "https://example.com\\x",
        "local:approved",
        "https://evil.example @example.com",
    ] {
        assert!(Origin::web(x).is_err(), "{x}")
    }
    assert!(Origin::fixture("approved").unwrap().is_fixture());
    assert!(Origin::fixture("../private").is_err());
}
#[test]
fn schemas_fail_closed_on_remote_refs_and_unsupported_assertions() {
    for v in [
        json!({"$ref":"https://evil.example/schema"}),
        json!({"type":"string","pattern":"x"}),
        json!({"type":"object","oneOf":[]}),
        json!({"type":"object","properties":7}),
        json!({"type":"integer","minimum":4,"maximum":2}),
        json!({"type":"object","additionalProperties":{"type":"string"}}),
    ] {
        assert!(Schema::compile(v).is_err())
    }
    let v=Schema::compile(json!({"type":"object","properties":{"items":{"type":"array","maxItems":2,"items":{"type":"object","properties":{"label":{"type":"string","minLength":1,"maxLength":2},"score":{"type":"number","minimum":0,"maximum":2}},"required":["label","score"],"additionalProperties":false}}},"required":["items"],"additionalProperties":false})).unwrap();
    assert!(
        v.validate(&json!({"items":[{"label":"å😀","score":1.5}]}))
            .is_ok()
    );
    for x in [
        json!({"items":[{"label":"","score":1}]}),
        json!({"items":[{"label":"a","score":3}]}),
        json!({"items":[{"label":"a","score":1,"extra":false}]}),
        json!({"items":[{"label":1,"score":1}]}),
        json!({"items":[{}, {},{}]}),
        json!({"items":"bad"}),
        json!({"wrong":[]} ),
    ] {
        assert!(v.validate(&x).is_err())
    }
    assert!(bounded_value(&json!("x".repeat(9000))).is_err());
    assert!(bounded_value(&json!(9007199254740993u64)).is_err());
}
#[test]
fn exact_approval_one_time_and_result_provider_binding() {
    let (mut r, _d, c, t) = setup();
    assert!(r.prepare(c.clone(), t, json!({"count":4}), 0).is_err());
    let req = r.prepare(c.clone(), t, json!({"count":2}), 0).unwrap();
    assert!(req.tool.untrusted_metadata);
    assert!(req.tool.annotations.read_only_hint);
    assert_eq!(r.decide(req.id, UserDecision::Deny, 1), Err(Error::Denied));
    assert_eq!(
        r.decide(req.id, UserDecision::Approve, 1),
        Err(Error::UnknownRequest)
    );
    let approval = approve(&mut r, c, t, 2);
    let e = r.begin(approval, 4).unwrap();
    assert_eq!(e.input, json!({"count":2}));
    assert!(matches!(r.begin(approval, 4), Err(Error::Unauthorized)));
    assert_eq!(
        r.finish(e.id, ProviderId(99), json!({"ok":true}), 5),
        Err(Error::Unauthorized)
    );
    assert_eq!(r.pending_count(), 1);
    let out = r
        .finish(e.id, ProviderId(17), json!({"ok":true}), 5)
        .unwrap();
    assert!(out.untrusted_content);
    assert_eq!(out.origin, origin("https://a.example"));
    assert_eq!(
        r.finish(e.id, ProviderId(17), json!({"ok":true}), 5),
        Err(Error::UnknownExecution)
    );
}
#[test]
fn same_document_duplicates_and_stale_snapshots_never_alias() {
    let (mut r, d, c, t) = setup();
    assert_eq!(
        r.register(d, spec("read"), ProviderId(17)),
        Err(Error::DuplicateName)
    );
    let other = r
        .navigate(FrameId(2), origin("https://a.example"), None, true)
        .unwrap()
        .document;
    assert_eq!(r.unregister(other, t), Err(Error::Unauthorized));
    let app = approve(&mut r, c.clone(), t, 1);
    let e = r.begin(app, 3).unwrap();
    assert_eq!(r.unregister(d, t).unwrap(), vec![e.id]);
    let newer = r.register(d, spec("read"), ProviderId(17)).unwrap();
    assert_ne!(t, newer);
    assert!(r.prepare(c.clone(), t, json!({"count":1}), 3).is_err());
    assert_eq!(
        r.finish(e.id, ProviderId(17), json!({"ok":true}), 4),
        Err(Error::UnknownExecution)
    );
    assert_eq!(r.discover(&c, d).unwrap()[0].handle, newer);
}
#[test]
fn cross_origin_requires_two_opt_ins_and_every_ancestor_permission() {
    let mut r = Registry::new();
    let top = r
        .navigate(FrameId(1), origin("https://top.example"), None, true)
        .unwrap()
        .document;
    let mid = r
        .navigate(FrameId(2), origin("https://mid.example"), Some(top), true)
        .unwrap()
        .document;
    let child = r
        .navigate(FrameId(3), origin("https://tool.example"), Some(mid), true)
        .unwrap()
        .document;
    let agent = Caller::Browser(r.grant_agent(top).unwrap());
    let mut s = spec("query");
    s.exposed_to_origins.insert(origin("https://top.example"));
    s.composed_under_ancestor_origins
        .insert(origin("https://mid.example"));
    let t = r.register(child, s.clone(), ProviderId(1)).unwrap();
    assert!(r.discover(&agent, child).unwrap().is_empty());
    let page = Caller::Page {
        document: top,
        from_origins: BTreeSet::new(),
    };
    assert!(r.discover(&page, child).unwrap().is_empty());
    let page = Caller::Page {
        document: top,
        from_origins: BTreeSet::from([origin("https://tool.example")]),
    };
    assert_eq!(r.discover(&page, child).unwrap().len(), 1);
    r.unregister(child, t).unwrap();
    s.composed_under_ancestor_origins
        .insert(origin("https://top.example"));
    let t = r.register(child, s, ProviderId(1)).unwrap();
    assert_eq!(r.discover(&agent, child).unwrap().len(), 1);
    let other = r
        .navigate(FrameId(4), origin("https://top.example"), None, true)
        .unwrap()
        .document;
    assert!(
        r.discover(
            &Caller::Page {
                document: other,
                from_origins: BTreeSet::from([origin("https://tool.example")])
            },
            child
        )
        .unwrap()
        .is_empty()
    );
    let app = approve(&mut r, agent.clone(), t, 0);
    let e = r.begin(app, 2).unwrap();
    let nav = r
        .navigate(FrameId(2), origin("https://mid.example"), Some(top), false)
        .unwrap();
    assert_eq!(nav.cancelled, vec![e.id]);
    assert!(matches!(
        r.discover(&agent, child),
        Err(Error::StaleDocument)
    ));
    let child2 = r
        .navigate(
            FrameId(3),
            origin("https://tool.example"),
            Some(nav.document),
            true,
        )
        .unwrap()
        .document;
    let mut s = spec("query");
    s.composed_under_ancestor_origins =
        BTreeSet::from([origin("https://top.example"), origin("https://mid.example")]);
    r.register(child2, s, ProviderId(1)).unwrap();
    assert!(r.discover(&agent, child2).unwrap().is_empty());
}

#[test]
fn navigation_retires_sessions_requests_pending_and_same_origin_generations() {
    let (mut r, d, c, t) = setup();
    let req = r.prepare(c.clone(), t, json!({"count":1}), 0).unwrap();
    let a = approve(&mut r, c.clone(), t, 0);
    let e = r.begin(a, 2).unwrap();
    let nav = r
        .navigate(d.frame(), origin("https://a.example"), None, true)
        .unwrap();
    assert_ne!(d, nav.document);
    assert_eq!(nav.cancelled, vec![e.id]);
    assert_eq!(
        r.decide(req.id, UserDecision::Approve, 3),
        Err(Error::UnknownRequest)
    );
    let t2 = r
        .register(nav.document, spec("read"), ProviderId(17))
        .unwrap();
    assert_ne!(t, t2);
    assert!(r.discover(&c, nav.document).unwrap().is_empty());
    assert!(matches!(
        r.prepare(c, t2, json!({"count":2}), 3),
        Err(Error::Unauthorized)
    ));
}
#[test]
fn expiry_and_cancellation_drop_late_result_and_invalid_output() {
    let (mut r, _, c, t) = setup();
    let req = r.prepare(c.clone(), t, json!({"count":1}), 1).unwrap();
    assert_eq!(
        r.decide(req.id, UserDecision::Approve, APPROVAL_TTL_MS + 1),
        Err(Error::Expired)
    );
    let app = approve(&mut r, c.clone(), t, APPROVAL_TTL_MS + 1);
    let now = APPROVAL_TTL_MS + 3;
    let e = r.begin(app, now).unwrap();
    assert!(matches!(
        r.finish(e.id, ProviderId(17), json!({"ok":"yes"}), now),
        Err(Error::Schema(_))
    ));
    assert_eq!(r.pending_count(), 0);
    let a = approve(&mut r, c.clone(), t, now);
    let e = r.begin(a, now + 2).unwrap();
    r.cancel(e.id).unwrap();
    assert_eq!(
        r.finish(e.id, ProviderId(17), json!({"ok":true}), now + 3),
        Err(Error::UnknownExecution)
    );
    let a = approve(&mut r, c, t, now + 3);
    let e = r.begin(a, now + 5).unwrap();
    let cutoff = e.deadline_ms;
    assert_eq!(r.expire(cutoff).unwrap(), vec![e.id]);
    assert_eq!(r.expire(cutoff - 1), Err(Error::ClockRegression));
}
#[test]
fn local_fixture_executes_exact_approved_input_and_nothing_after_cancel() {
    let mut r = Registry::new();
    let d = r
        .navigate(FrameId(1), Origin::fixture("approved").unwrap(), None, true)
        .unwrap()
        .document;
    let c = Caller::Browser(r.grant_agent(d).unwrap());
    let mut fixture = fixtures::FixtureStore::default();
    let (read, write) = fixture.install(&mut r, d, "original".into()).unwrap();
    let req = r
        .prepare(c.clone(), write, json!({"note":"approved replacement"}), 0)
        .unwrap();
    let app = r.decide(req.id, UserDecision::Approve, 1).unwrap();
    let mut e = r.begin(app, 2).unwrap();
    e.input = json!({"note":"adulterated"});
    let out = fixture.run(&mut r, e.id, 3).unwrap();
    assert_eq!(out.value, json!({"note":"approved replacement"}));
    assert_eq!(fixture.run(&mut r, e.id, 3), Err(Error::UnknownExecution));
    let req = r
        .prepare(c.clone(), write, json!({"note":"cancelled"}), 4)
        .unwrap();
    let a = r.decide(req.id, UserDecision::Approve, 5).unwrap();
    let e = r.begin(a, 6).unwrap();
    r.cancel(e.id).unwrap();
    assert_eq!(fixture.run(&mut r, e.id, 7), Err(Error::UnknownExecution));
    let req = r.prepare(c, read, json!({}), 7).unwrap();
    let a = r.decide(req.id, UserDecision::Approve, 8).unwrap();
    let e = r.begin(a, 9).unwrap();
    assert_eq!(
        fixture.run(&mut r, e.id, 10).unwrap().value,
        json!({"note":"approved replacement"})
    );
    r.close(d).unwrap();
    fixture.prune(&r);
    assert_eq!(r.document_count(), 0);
}
#[test]
fn limits_and_cross_registry_tokens() {
    let (mut r, d, c, t) = setup();
    for i in 0..MAX_TOOLS_PER_DOCUMENT - 1 {
        r.register(d, spec(&format!("tool-{i}")), ProviderId(1))
            .unwrap();
    }
    assert_eq!(
        r.register(d, spec("overflow"), ProviderId(1)),
        Err(Error::Limit)
    );
    for _ in 0..MAX_REQUESTS {
        r.prepare(c.clone(), t, json!({"count":2}), 0).unwrap();
    }
    assert!(matches!(
        r.prepare(c, t, json!({"count":2}), 0),
        Err(Error::Limit)
    ));
    let (_r2, d2, _, t2) = setup();
    assert_ne!(d, d2);
    assert_ne!(t, t2);
}

#[test]
fn readiness_waits_bounded_and_ui_reads_canonical_request() {
    let (mut r, d, c, t) = setup();
    r.set_ready(d, false).unwrap();
    assert!(!r.is_ready(d).unwrap());
    r.expire(MAX_READY_WAIT_MS - 1).unwrap();
    r.set_ready(d, false).unwrap();
    assert!(!r.is_ready(d).unwrap());
    r.expire(MAX_READY_WAIT_MS).unwrap();
    assert!(r.is_ready(d).unwrap());
    let mut req = r
        .prepare(c, t, json!({"count":2}), MAX_READY_WAIT_MS)
        .unwrap();
    req.input = json!({"count":3});
    assert_eq!(
        r.approval_request(req.id).unwrap().input,
        json!({"count":2})
    );
}

#[test]
fn rejection_is_bound_to_provider_without_untrusted_exception_text() {
    let (mut r, _, c, t) = setup();
    let a = approve(&mut r, c, t, 0);
    let e = r.begin(a, 2).unwrap();
    assert_eq!(
        r.reject(e.id, ProviderId(90), FailureKind::ScriptException, 3),
        Err(Error::Unauthorized)
    );
    let out = r
        .reject(e.id, e.provider, FailureKind::ScriptException, 3)
        .unwrap();
    assert_eq!(out.kind, FailureKind::ScriptException);
    assert_eq!(out.origin, origin("https://a.example"));
    assert_eq!(r.pending_count(), 0);
    assert_eq!(
        r.reject(e.id, e.provider, FailureKind::ProviderAborted, 3),
        Err(Error::UnknownExecution)
    );
}

#[test]
fn pending_execution_document_and_agent_bounds_are_enforced() {
    let (mut r, d, c, t) = setup();
    let mut ids = Vec::new();
    for i in 0..MAX_PENDING {
        let n = i as u64 * 3;
        let a = approve(&mut r, c.clone(), t, n);
        ids.push(r.begin(a, n + 2).unwrap().id());
    }
    let n = MAX_PENDING as u64 * 3;
    let a = approve(&mut r, c.clone(), t, n);
    assert!(matches!(r.begin(a, n + 2), Err(Error::Limit)));
    let Caller::Browser(agent) = c else {
        unreachable!()
    };
    assert_eq!(r.revoke_agent(agent).unwrap(), ids);
    assert_eq!(r.pending_count(), 0);
    assert!(matches!(r.begin(a, n + 2), Err(Error::Unauthorized)));
    for i in 0..MAX_AGENT_SESSIONS {
        let _ = i;
        r.grant_agent(d).unwrap();
    }
    assert_eq!(r.grant_agent(d), Err(Error::Limit));
    for i in 2..=MAX_DOCUMENTS {
        r.navigate(FrameId(i as u64), origin("https://a.example"), None, true)
            .unwrap();
    }
    assert!(matches!(
        r.navigate(FrameId(999), origin("https://a.example"), None, true),
        Err(Error::Limit)
    ));
}

#[test]
fn actual_provider_dispatch_claim_is_one_shot_and_navigation_safe() {
    let (mut r, d, c, t) = setup();
    let a = approve(&mut r, c.clone(), t, 0);
    let e = r.begin(a, 2).unwrap();
    assert!(matches!(
        r.claim_dispatch(e.id(), ProviderId(90), 3),
        Err(Error::Unauthorized)
    ));
    let claimed = r.claim_dispatch(e.id(), e.provider(), 3).unwrap();
    assert_eq!(claimed.input(), &json!({"count":2}));
    assert!(matches!(
        r.claim_dispatch(e.id(), e.provider(), 3),
        Err(Error::AlreadyDispatched)
    ));
    assert!(r.is_registered(t));
    r.navigate(d.frame(), origin("https://a.example"), None, true)
        .unwrap();
    assert!(!r.is_registered(t));
    assert!(matches!(
        r.claim_dispatch(e.id(), e.provider(), 4),
        Err(Error::UnknownExecution)
    ));
}

#[test]
fn retired_provider_guard_blocks_discovery_pending_claim_and_old_approval() {
    let (mut r, d, c, _) = setup();
    let live = ProviderLifetime::default();
    let t = r
        .register_guarded(d, spec("guarded"), ProviderId(72), live.clone())
        .unwrap();
    let a = approve(&mut r, c.clone(), t, 0);
    let e = r.begin(a, 2).unwrap();
    let a2 = approve(&mut r, c.clone(), t, 3);
    live.retire();
    assert!(!r.is_registered(t));
    assert!(r.discover(&c, d).unwrap().iter().all(|v| v.handle != t));
    assert!(matches!(
        r.claim_dispatch(e.id(), e.provider(), 5),
        Err(Error::NotExposed)
    ));
    assert!(matches!(r.begin(a2, 5), Err(Error::NotExposed)));
    assert_eq!(r.unregister(d, t).unwrap(), vec![e.id()]);
}

#[test]
fn guarded_provider_cannot_complete_without_dispatch_claim() {
    let (mut r, d, c, _) = setup();
    let t = r
        .register_guarded(
            d,
            spec("guarded"),
            ProviderId(72),
            ProviderLifetime::default(),
        )
        .unwrap();
    let a = approve(&mut r, c, t, 0);
    let e = r.begin(a, 2).unwrap();
    assert_eq!(
        r.finish(e.id(), e.provider(), json!({"ok":true}), 3),
        Err(Error::Unauthorized)
    );
    assert_eq!(
        r.reject(e.id(), e.provider(), FailureKind::ScriptException, 3),
        Err(Error::Unauthorized)
    );
    r.claim_dispatch(e.id(), e.provider(), 3).unwrap();
    assert!(
        r.finish(e.id(), e.provider(), json!({"ok":true}), 3)
            .is_ok()
    );
}
