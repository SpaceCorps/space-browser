use super::*;
use serde_json::json;
use space_browser_extensions::{InstallApproval, PackageLimits, preview_package};
use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(1);
struct Fixture {
    root: PathBuf,
    files: Vec<PathBuf>,
}
impl Fixture {
    fn new(
        scripts: &[(&str, &str)],
        matches: &str,
        exclude: Option<&str>,
        run_at: &str,
        storage: bool,
        css: bool,
    ) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "space-browser-extension-world-{}-{}-{stamp}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let mut f = Self {
            root,
            files: Vec::new(),
        };
        let mut declaration = json!({"matches":[matches],"js":scripts.iter().map(|(name,_)|*name).collect::<Vec<_>>(),"run_at":run_at});
        if let Some(exclusion) = exclude {
            declaration["exclude_matches"] = json!([exclusion]);
        }
        if css {
            declaration["css"] = json!(["style.css"]);
            f.write("style.css", "p { color: red; }");
        }
        let manifest = json!({"manifest_version":3,"name":"Space Browser original fixture","version":"1.0.0","permissions":if storage {vec!["storage"]}else{vec![]},"content_scripts":[declaration]});
        f.write("manifest.json", &manifest.to_string());
        for (name, script) in scripts {
            f.write(name, script);
        }
        f
    }
    fn write(&mut self, name: &str, source: &str) {
        let p = self.root.join(name);
        fs::write(&p, source).unwrap();
        self.files.push(p);
    }
    fn install(&self, registry: &mut Registry) -> ExtensionKey {
        let preview = preview_package(&self.root, PackageLimits::default()).unwrap();
        let m = preview.manifest();
        let approval = InstallApproval {
            id: preview.id().clone(),
            digest: preview.digest(),
            required_permissions: m.permissions().clone(),
            required_hosts: m.required_hosts(),
            optional_permissions: BTreeSet::new(),
            optional_hosts: BTreeSet::new(),
            approve_broad_hosts: false,
        };
        registry.install(preview, approval).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        for path in &self.files {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(&self.root);
    }
}
fn inject(
    host: &mut Worlds,
    registry: &Registry,
    document: &DocumentHandle,
    extension: &ExtensionKey,
) -> Result<Injection, Error> {
    let approval = host.approve_fixture_execution(
        registry,
        document,
        extension,
        FixtureSource::OriginalLocalFixture,
    )?;
    host.inject(registry, approval)
}
fn fixture_url() -> &'static str {
    "https://example.com/fixture"
}
fn page(worlds: &mut Worlds, n: u64) -> DocumentHandle {
    worlds
        .navigate(
            1,
            n,
            fixture_url(),
            b"<p id='sample'>Original fixture</p>",
            true,
            Policy::TrustedLocalFixture,
        )
        .unwrap()
}
#[test]
fn exact_approved_content_files_have_distinct_globals_and_same_readonly_document() {
    let mut registry = Registry::new();
    let a = Fixture::new(
        &[
            (
                "a.js",
                "if(typeof pageSecret!=='undefined'||typeof shared!=='undefined'||document.getElementById('sample').textContent!=='Original fixture') throw Error('isolation'); globalThis.shared='A';",
            ),
            (
                "next.js",
                "if(shared!=='A'||typeof eval!=='undefined'||typeof Function!=='undefined'||(()=>{}).constructor!==undefined||typeof fetch!=='undefined'||typeof require!=='undefined'||typeof os!=='undefined'||typeof chrome!=='undefined') throw Error('capability');",
            ),
        ],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let b = Fixture::new(
        &[(
            "b.js",
            "if(typeof shared!=='undefined'||typeof pageSecret!=='undefined') throw Error('other world'); globalThis.shared='B';",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        false,
        false,
    );
    let ka = a.install(&mut registry);
    let kb = b.install(&mut registry);
    let mut worlds = Worlds::new(&registry).unwrap();
    let page = page(&mut worlds, 1);
    worlds
        .evaluate_page_fixture(
            &page,
            "globalThis.pageSecret='private-page-global'; globalThis.shared='page'; undefined",
        )
        .unwrap();
    let first = inject(&mut worlds, &registry, &page, &ka).unwrap();
    let second = inject(&mut worlds, &registry, &page, &kb).unwrap();
    assert_eq!(first.executed_files, 2);
    assert_eq!(second.executed_files, 1);
    assert_ne!(
        first.world.extension_origin(),
        second.world.extension_origin()
    );
    assert!(worlds.authorize(&registry, &first.world, Permission::Storage));
    assert!(!worlds.authorize(&registry, &second.world, Permission::Storage));
    assert!(!worlds.authorize(&registry, &first.world, Permission::Cookies));
    assert_eq!(
        worlds
            .evaluate_page_fixture(
                &page,
                "[pageSecret,shared,document.getElementById('sample').textContent]"
            )
            .unwrap(),
        ResultValue::Json(json!(["private-page-global", "page", "Original fixture"]))
    );
    assert_eq!(
        inject(&mut worlds, &registry, &page, &ka),
        Err(Error::AlreadyInjected)
    );
}
#[test]
fn navigation_and_revocation_retire_old_worlds_and_refuse_foreign_host() {
    let mut registry = Registry::new();
    let f = Fixture::new(
        &[(
            "a.js",
            "if(typeof prior!=='undefined')throw Error('old realm'); globalThis.prior=1;",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let key = f.install(&mut registry);
    let mut host = Worlds::new(&registry).unwrap();
    let old = page(&mut host, 1);
    let a = inject(&mut host, &registry, &old, &key).unwrap().world;
    let mut foreign = Worlds::new(&registry).unwrap();
    let _ = page(&mut foreign, 1);
    assert!(!foreign.is_live(&registry, &a));
    assert_eq!(
        inject(&mut foreign, &registry, &old, &key),
        Err(Error::StaleDocument)
    );
    let next = page(&mut host, 2);
    assert!(!host.is_live(&registry, &a));
    assert_eq!(
        inject(&mut host, &registry, &old, &key),
        Err(Error::StaleDocument)
    );
    let b = inject(&mut host, &registry, &next, &key).unwrap().world;
    let changed = registry
        .revoke_permission(&key, &Permission::Storage)
        .unwrap();
    assert!(!host.authorize(&registry, &b, Permission::Storage));
    assert_eq!(host.synchronize_registry(&registry).unwrap(), 1);
    assert_eq!(
        inject(&mut host, &registry, &next, &key),
        Err(Error::StaleExtension)
    );
    let c = inject(&mut host, &registry, &next, &changed).unwrap().world;
    assert!(!host.authorize(&registry, &c, Permission::Storage));
    host.close(&next).unwrap();
    assert!(!host.is_live(&registry, &c));
    assert_eq!(
        host.navigate(1, 2, fixture_url(), b"", true, Policy::TrustedLocalFixture),
        Err(Error::StaleDocument)
    );
}
#[test]
fn remote_child_unmatched_excluded_css_and_start_phase_fail_closed() {
    let mut registry = Registry::new();
    let excluded = Fixture::new(
        &[("a.js", "throw Error('must never run')")],
        "https://example.com/*",
        Some("https://example.com/fixture"),
        "document_idle",
        false,
        false,
    )
    .install(&mut registry);
    let mismatch = Fixture::new(
        &[("a.js", "throw Error('must never run')")],
        "https://example.org/*",
        None,
        "document_idle",
        false,
        false,
    )
    .install(&mut registry);
    let css = Fixture::new(
        &[("a.js", "throw Error('must never run')")],
        "https://example.com/*",
        None,
        "document_idle",
        false,
        true,
    )
    .install(&mut registry);
    let start = Fixture::new(
        &[("a.js", "throw Error('must never run')")],
        "https://example.com/*",
        None,
        "document_start",
        false,
        false,
    )
    .install(&mut registry);
    let mut host = Worlds::new(&registry).unwrap();
    assert_eq!(
        host.navigate(1, 1, fixture_url(), b"", false, Policy::TrustedLocalFixture),
        Err(Error::UnsupportedExecution)
    );
    assert_eq!(
        host.navigate(
            1,
            1,
            fixture_url(),
            b"",
            true,
            Policy::RemotePageOrThirdParty
        ),
        Err(Error::UnsupportedExecution)
    );
    let page = page(&mut host, 1);
    for key in [&excluded, &mismatch] {
        assert_eq!(
            inject(&mut host, &registry, &page, key),
            Err(Error::NoMatchingDeclaration)
        );
    }
    for key in [&css, &start] {
        assert_eq!(
            inject(&mut host, &registry, &page, key),
            Err(Error::UnsupportedDeclaration)
        );
    }
}
#[test]
fn engine_error_or_private_dom_mutation_never_creates_live_world() {
    let mut registry = Registry::new();
    let f = Fixture::new(
        &[(
            "a.js",
            "'use strict'; document.getElementById('sample').textContent='unexpected';",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        false,
        false,
    );
    let key = f.install(&mut registry);
    let mut host = Worlds::new(&registry).unwrap();
    let page = page(&mut host, 1);
    assert_eq!(
        inject(&mut host, &registry, &page, &key),
        Err(Error::Engine(space_browser_js::Error::Script))
    );
    assert_eq!(host.realm_count(), 1);
    assert_eq!(
        host.evaluate_page_fixture(&page, "document.getElementById('sample').textContent")
            .unwrap(),
        ResultValue::Json(json!("Original fixture"))
    );
}

#[test]
fn exact_registry_and_original_fixture_execution_approval_are_required() {
    let mut registry = Registry::new();
    let own = Fixture::new(
        &[("a.js", "globalThis.fixture=1;")],
        "https://example.com/*",
        None,
        "document_idle",
        false,
        false,
    );
    let key = own.install(&mut registry);
    let mut host = Worlds::new(&registry).unwrap();
    let doc = page(&mut host, 1);
    assert_eq!(
        host.approve_fixture_execution(
            &registry,
            &doc,
            &key,
            FixtureSource::DownloadedOrThirdParty
        )
        .unwrap_err(),
        Error::UnsupportedExecution
    );
    let approval = host
        .approve_fixture_execution(&registry, &doc, &key, FixtureSource::OriginalLocalFixture)
        .unwrap();
    let next = page(&mut host, 2);
    assert_eq!(host.inject(&registry, approval), Err(Error::StaleDocument));
    let world = inject(&mut host, &registry, &next, &key).unwrap().world;
    let mut foreign = Registry::new();
    let other = own.install(&mut foreign);
    assert!(foreign.is_current(&other));
    assert_eq!(
        host.approve_fixture_execution(
            &foreign,
            &next,
            &other,
            FixtureSource::OriginalLocalFixture
        )
        .unwrap_err(),
        Error::ForeignRegistry
    );
    assert_eq!(
        host.synchronize_registry(&foreign),
        Err(Error::ForeignRegistry)
    );
    assert!(host.is_live(&registry, &world));
    assert!(!host.is_live(&foreign, &world));
    // Approval becomes stale even without navigation if the exact package generation rotates.
    let old = host
        .approve_fixture_execution(&registry, &next, &key, FixtureSource::OriginalLocalFixture)
        .unwrap();
    registry.uninstall(&key).unwrap();
    assert_eq!(host.inject(&registry, old), Err(Error::StaleExtension));
}

fn read_fixture_world(
    worlds: &mut Worlds,
    handle: &WorldHandle,
    source: &str,
) -> serde_json::Value {
    // Unit-test access only; no public arbitrary extension evaluation API.
    let world = worlds
        .frame_mut(handle.document())
        .unwrap()
        .extensions
        .get_mut(handle.extension())
        .unwrap();
    let key = world.realm.key().clone();
    match world.realm.evaluate(&key, source).unwrap() {
        ResultValue::Json(v) => v,
        other => panic!("expected fixture JSON result: {other:?}"),
    }
}

#[test]
fn actual_admitted_content_scripts_receive_live_storage_callbacks_in_isolated_worlds() {
    use space_browser_extension_api::Runtime;
    use std::{cell::RefCell, rc::Rc};
    let mut reg = Registry::new();
    let source = |value: &str| {
        format!(
            r#"
        globalThis.bridgeState={{id:chrome.runtime.id, value:null,wrote:false,changes:[],error:null}};
        chrome.storage.onChanged.addListener((changes,area)=>bridgeState.changes.push([changes,area]));
        chrome.storage.local.set({{value:{}}},()=>{{
            bridgeState.wrote=true;
            chrome.storage.local.get("value",items=>{{bridgeState.value=items.value;}});
        }});
        chrome.runtime.sendMessage({{ping:1}},()=>{{bridgeState.error=chrome.runtime.lastError.message;}});
        undefined
    "#,
            serde_json::to_string(value).unwrap()
        )
    };
    let sa = source("alpha");
    let sb = source("beta");
    let a = Fixture::new(
        &[("a.js", &sa)],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let b = Fixture::new(
        &[("b.js", &sb)],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let denied = Fixture::new(
        &[(
            "d.js",
            "globalThis.noStorage=[typeof chrome.storage,chrome.runtime.id,typeof __spaceExtensionFixtureHost]; undefined",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        false,
        false,
    );
    let ka = a.install(&mut reg);
    let kb = b.install(&mut reg);
    let kd = denied.install(&mut reg);
    let authority = Rc::new(RefCell::new(reg));
    let host = Rc::new(RefCell::new(Runtime::new(&authority.borrow()).unwrap()));
    let mut first = Worlds::with_runtime(authority.clone(), host.clone()).unwrap();
    let mut second = Worlds::with_runtime(authority.clone(), host.clone()).unwrap();
    let p1 = page(&mut first, 1);
    let p2 = page(&mut second, 1);
    let wa = inject(&mut first, &authority.borrow(), &p1, &ka)
        .unwrap()
        .world;
    let wb = inject(&mut first, &authority.borrow(), &p1, &kb)
        .unwrap()
        .world;
    let wd = inject(&mut first, &authority.borrow(), &p1, &kd)
        .unwrap()
        .world;
    // Same extension, same numerical frame/navigation, distinct trusted Worlds
    // namespace; both real contexts are independently live.
    let wa2 = inject(&mut second, &authority.borrow(), &p2, &ka)
        .unwrap()
        .world;
    assert!(first.is_live(&authority.borrow(), &wa));
    assert!(second.is_live(&authority.borrow(), &wa2));
    assert!(!first.is_live(&authority.borrow(), &wa2));
    assert_eq!(
        read_fixture_world(&mut first, &wa, "bridgeState.wrote"),
        json!(false)
    );
    assert_eq!(
        read_fixture_world(&mut second, &wa2, "bridgeState.value"),
        serde_json::Value::Null
    );
    assert_eq!(
        first.evaluate_page_fixture(&p1, "typeof chrome").unwrap(),
        ResultValue::Json(json!("undefined"))
    );
    assert_eq!(
        read_fixture_world(&mut first, &wd, "noStorage"),
        json!(["undefined", kd.id().as_str(), "undefined"])
    );
    let mut delivered = 0;
    let mut processed = 0;
    for now in 1..=8 {
        for worlds in [&mut first, &mut second] {
            let report = worlds
                .pump_runtime(&authority.borrow(), now, 32, 64, Duration::from_millis(100))
                .unwrap();
            assert!(report.failures.is_empty(), "{:?}", report.failures);
            delivered += report.delivered_events;
            processed += report.processed_requests;
        }
    }
    assert!(delivered >= 9 && processed >= 9);
    for (world, key, value) in [(&wa, &ka, "alpha"), (&wb, &kb, "beta")] {
        let state = read_fixture_world(&mut first, world, "bridgeState");
        assert_eq!(state["id"], json!(key.id().as_str()));
        assert_eq!(state["value"], json!(value));
        assert_eq!(state["wrote"], json!(true));
        assert_eq!(state["error"], json!("no_receiver"));
        assert_eq!(
            state["changes"][0],
            json!([{"value":{"newValue":value}},"local"])
        );
    }
    assert_eq!(
        read_fixture_world(&mut second, &wa2, "bridgeState.value"),
        json!("alpha")
    );
    assert_eq!(
        read_fixture_world(&mut second, &wa2, "typeof chrome.runtime.lastError"),
        json!("undefined")
    );
    assert_eq!(
        first
            .evaluate_page_fixture(&p1, "typeof bridgeState")
            .unwrap(),
        ResultValue::Json(json!("undefined"))
    );
}

#[test]
fn actual_fixture_retirement_and_failed_injection_cancel_unprocessed_storage_requests() {
    use space_browser_extension_api::Runtime;
    use std::{cell::RefCell, rc::Rc};
    let mut reg = Registry::new();
    let pending = Fixture::new(
        &[(
            "a.js",
            "chrome.storage.local.set({mustNotCommit:1},()=>{}); undefined",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let bad = Fixture::new(
        &[(
            "b.js",
            "chrome.storage.local.set({mustNotCommit:2},()=>{}); throw new Error('fixture failure')",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let key = pending.install(&mut reg);
    let bad_key = bad.install(&mut reg);
    let authority = Rc::new(RefCell::new(reg));
    let host = Rc::new(RefCell::new(Runtime::new(&authority.borrow()).unwrap()));
    let mut worlds = Worlds::with_runtime(authority.clone(), host.clone()).unwrap();
    let doc = page(&mut worlds, 1);
    let world = inject(&mut worlds, &authority.borrow(), &doc, &key)
        .unwrap()
        .world;
    // Hold actual host mutable borrow during close, forcing Binding Drop to
    // use its independent lifetime bit rather than immediate detach.
    let held = host.borrow_mut();
    worlds.close(&doc).unwrap();
    drop(held);
    assert!(!worlds.is_live(&authority.borrow(), &world));
    let report = worlds
        .pump_runtime(&authority.borrow(), 1, 32, 64, Duration::from_millis(100))
        .unwrap();
    assert_eq!(report.processed_requests, 0);
    assert_eq!(report.delivered_events, 0);
    let snap: serde_json::Value =
        serde_json::from_slice(&host.borrow_mut().snapshot(&authority.borrow()).unwrap()).unwrap();
    assert_eq!(snap["partitions"], json!([]));
    let doc = page(&mut worlds, 2);
    assert!(matches!(
        inject(&mut worlds, &authority.borrow(), &doc, &bad_key),
        Err(Error::Engine(_))
    ));
    assert_eq!(worlds.realm_count(), 1);
    let report = worlds
        .pump_runtime(&authority.borrow(), 2, 32, 64, Duration::from_millis(100))
        .unwrap();
    assert_eq!(report.processed_requests, 0);
    let snap: serde_json::Value =
        serde_json::from_slice(&host.borrow_mut().snapshot(&authority.borrow()).unwrap()).unwrap();
    assert_eq!(snap["partitions"], json!([]));
}

#[test]
fn actual_runtime_world_permission_rotation_retires_binding_before_queue_commit() {
    use space_browser_extension_api::Runtime;
    use std::{cell::RefCell, rc::Rc};
    let mut reg = Registry::new();
    let fixture = Fixture::new(
        &[(
            "a.js",
            "chrome.storage.local.set({mustNotCommit:3},()=>{}); undefined",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let key = fixture.install(&mut reg);
    let authority = Rc::new(RefCell::new(reg));
    let host = Rc::new(RefCell::new(Runtime::new(&authority.borrow()).unwrap()));
    let foreign = Rc::new(RefCell::new(Registry::new()));
    assert!(matches!(
        Worlds::with_runtime(foreign, host.clone()),
        Err(Error::ForeignRegistry)
    ));
    let mut worlds = Worlds::with_runtime(authority.clone(), host.clone()).unwrap();
    let doc = page(&mut worlds, 1);
    let world = inject(&mut worlds, &authority.borrow(), &doc, &key)
        .unwrap()
        .world;
    let newkey = authority
        .borrow_mut()
        .revoke_permission(&key, &Permission::Storage)
        .unwrap();
    assert_ne!(key, newkey);
    assert!(!worlds.authorize(&authority.borrow(), &world, Permission::Storage));
    let report = worlds
        .pump_runtime(&authority.borrow(), 1, 32, 64, Duration::from_millis(100))
        .unwrap();
    assert_eq!(report.retired_worlds, 1);
    assert_eq!(report.processed_requests, 0);
    assert!(!worlds.is_live(&authority.borrow(), &world));
    let snap: serde_json::Value =
        serde_json::from_slice(&host.borrow_mut().snapshot(&authority.borrow()).unwrap()).unwrap();
    assert_eq!(snap["partitions"], json!([]));
}

#[test]
fn actual_failed_event_callback_retires_world_and_cancels_nested_request() {
    use space_browser_extension_api::Runtime;
    use std::{cell::RefCell, rc::Rc};
    let mut reg = Registry::new();
    let fixture = Fixture::new(
        &[(
            "a.js",
            "chrome.storage.local.get(null,()=>{chrome.storage.local.set({mustNotCommit:4},()=>{}); throw new Error('fixture callback failure');}); undefined",
        )],
        "https://example.com/*",
        None,
        "document_idle",
        true,
        false,
    );
    let key = fixture.install(&mut reg);
    let authority = Rc::new(RefCell::new(reg));
    let host = Rc::new(RefCell::new(Runtime::new(&authority.borrow()).unwrap()));
    let mut worlds = Worlds::with_runtime(authority.clone(), host.clone()).unwrap();
    let doc = page(&mut worlds, 1);
    let world = inject(&mut worlds, &authority.borrow(), &doc, &key)
        .unwrap()
        .world;
    let report = worlds
        .pump_runtime(&authority.borrow(), 1, 32, 64, Duration::from_millis(100))
        .unwrap();
    assert_eq!(report.processed_requests, 1);
    assert_eq!(report.delivered_events, 0);
    assert_eq!(report.retired_worlds, 1);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].world, world);
    assert!(!worlds.is_live(&authority.borrow(), &world));
    let report = worlds
        .pump_runtime(&authority.borrow(), 2, 32, 64, Duration::from_millis(100))
        .unwrap();
    assert_eq!(report.processed_requests, 0);
    let snap: serde_json::Value =
        serde_json::from_slice(&host.borrow_mut().snapshot(&authority.borrow()).unwrap()).unwrap();
    assert_eq!(snap["partitions"], json!([]));
}
