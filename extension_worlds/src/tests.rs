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
