use space_browser::{
    css::{self, AuthorSheetCache, CacheLimits, CacheScope, CancelToken, Property},
    html::{self, Document, NodeId, ScanMode},
};
fn doc(s: &str) -> Document {
    html::parse(s.as_bytes(), html::Limits::default(), ScanMode::Auto).unwrap()
}
fn scope(origin: &str, base: &str, policy: &str) -> CacheScope {
    CacheScope::new(origin, base, policy).unwrap()
}
fn same(doc: &Document, a: &css::StyleTable, b: &css::StyleTable) {
    assert_eq!(a.stats(), b.stats());
    assert_eq!(a.style_record_bytes(), b.style_record_bytes());
    assert_eq!(a.node_style_index_bytes(), b.node_style_index_bytes());
    assert_eq!(a.value_payload_bytes(), b.value_payload_bytes());
    for i in 0..doc.nodes().len() {
        let id = NodeId::from_index(i as u32).unwrap();
        assert_eq!(a.style_id(id), b.style_id(id));
        for &p in Property::ALL {
            assert_eq!(a.get(id, p), b.get(id, p), "node {i} property {p:?}")
        }
    }
}
const EMBED: &str = r#"<style>body{color:navy}.item{margin:2px 3px;color:green}p.item{font-size:15px}.card > .item[data-x='yes']{color:purple!important}#special{color:orange!important} @import url('/ignored.css'); .item { background-color:currentColor; } malformed }</style>"#;
#[test]
fn actual_reference_cascade_identical_on_same_raw_sheets_changed_dom_and_inline() {
    let a = doc(&format!(
        "{EMBED}<style media='print'>p{{color:yellow}}</style><div class='card'><p class='item' data-x='yes' id='special' style='font-size:21px'>One</p></div>"
    ));
    let b = doc(&format!(
        "{EMBED}<div><p class='item' data-x='no' style='color:red!important;font-size:19px'>Two</p><p class='item' hidden>Hidden</p></div><div class='card'><p class='item' data-x='yes'>Three</p></div>"
    ));
    let extras = [
        "p.item { color: blue; padding: 3px }",
        ".item { font-size: 17px; color: teal }",
    ];
    let limits = css::Limits::default();
    let sc = scope(
        "https://example.com",
        "https://example.com/final",
        "verified-author-sources-v1",
    );
    let mut cache = AuthorSheetCache::default();
    let base_a = css::compute(&a, &extras, limits).unwrap();
    let miss = cache.compute(&sc, &a, &extras, limits, None).unwrap();
    same(&a, &base_a, &miss);
    let base_b = css::compute(&b, &extras, limits).unwrap();
    let hit = cache.compute(&sc, &b, &extras, limits, None).unwrap();
    same(&b, &base_b, &hit);
    let again = cache.compute(&sc, &a, &extras, limits, None).unwrap();
    same(&a, &base_a, &again);
    let stats = cache.stats();
    assert_eq!(stats.misses, 1);
    assert_eq!(stats.hits, 2);
    assert!(stats.reused_source_bytes > stats.parsed_source_bytes);
    assert!(stats.retained_source_bytes > 0);
    assert!(stats.retained_cost <= CacheLimits::default().max_retained_cost);
}
#[test]
fn exact_scope_source_order_kind_limit_identity_and_raw_bytes_never_alias() {
    let d = doc("<p class='x'>text</p>");
    let mut cache = AuthorSheetCache::default();
    let a = scope("https://example.com", "https://example.com/a", "csp-sri-A");
    let base = css::Limits::default();
    let first = [".x{color:red}", ".x{color:blue}"];
    let reversed = [first[1], first[0]];
    for (s, extra, limits) in [
        (&a, first, base),
        (&a, reversed, base),
        (&a, [".x {color:red}", first[1]], base),
        (
            &a,
            first,
            css::Limits {
                max_rules: 100,
                ..base
            },
        ),
    ] {
        let got = cache.compute(s, &d, &extra, limits, None).unwrap();
        same(&d, &css::compute(&d, &extra, limits).unwrap(), &got);
    }
    let different_policy = scope("https://example.com", "https://example.com/a", "csp-sri-B");
    let different_base = scope("https://example.com", "https://example.com/b", "csp-sri-A");
    let different_origin = scope(
        "https://other.example.com",
        "https://other.example.com/a",
        "csp-sri-A",
    );
    for s in [&different_policy, &different_base, &different_origin] {
        cache.compute(s, &d, &first, base, None).unwrap();
    }
    assert_eq!(cache.stats().hits, 0);
    assert_eq!(cache.stats().misses, 7);
    assert!(cache.stats().evictions >= 3);
    let embedded = doc("<style>.x{color:red}</style><p class='x'>text</p>");
    let mut c = AuthorSheetCache::default();
    c.compute(&a, &d, &[first[0]], base, None).unwrap();
    c.compute(&a, &embedded, &[], base, None).unwrap();
    assert_eq!(c.stats().misses, 2);
    assert_eq!(c.stats().hits, 0);
    assert!(CacheScope::new("bad scope", "x", "p").is_err());
}
#[test]
fn lru_storage_caps_bypass_cancel_and_hit_logical_work_budget() {
    let small = doc("<p class='x'>text</p>");
    let big = doc(&"<p class='x'>text</p>".repeat(30));
    let extra = [".x{color:red;padding:2px}.y{color:blue}"];
    let s = scope("local:fixture", "local:fixture", "local-author-v1");
    let base = css::Limits::default();
    let baseline = css::compute(&small, &extra, base).unwrap();
    let limits = css::Limits {
        max_match_work: baseline.stats().match_work + 100,
        ..base
    };
    let mut cache = AuthorSheetCache::new(CacheLimits {
        entries: 2,
        max_source_bytes: 1024,
        max_sources: 4,
        max_retained_cost: 1024 * 1024,
    })
    .unwrap();
    cache.compute(&s, &small, &extra, limits, None).unwrap();
    assert!(css::compute(&big, &extra, limits).is_err());
    assert!(cache.compute(&s, &big, &extra, limits, None).is_err());
    assert_eq!(cache.stats().hits, 1);
    let cancel = CancelToken::new();
    cancel.cancel();
    let before = cache.stats();
    assert_eq!(
        cache
            .compute(&s, &small, &extra, limits, Some(&cancel))
            .unwrap_err(),
        css::Error::Cancelled
    );
    assert_eq!(
        css::compute_cancellable(&small, &extra, limits, &cancel).unwrap_err(),
        css::Error::Cancelled
    );
    assert_eq!(cache.stats(), before);
    for value in [".x{color:blue}", ".x{color:green}", ".x{color:orange}"] {
        cache.compute(&s, &small, &[value], base, None).unwrap();
    }
    assert!(cache.stats().entries <= 2);
    assert!(cache.stats().evictions >= 2);
    let hits = cache.stats().hits;
    cache
        .compute(&s, &small, &[".x{color:green}"], base, None)
        .unwrap();
    assert_eq!(cache.stats().hits, hits + 1);
    cache.clear();
    assert_eq!(cache.stats().entries, 0);
    assert_eq!(cache.stats().retained_cost, 0);
    let mut tiny = AuthorSheetCache::new(CacheLimits {
        entries: 1,
        max_source_bytes: 32,
        max_sources: 1,
        max_retained_cost: 128,
    })
    .unwrap();
    let many = [".x{color:red}", ".x{color:blue}"];
    let got = tiny.compute(&s, &small, &many, base, None).unwrap();
    same(&small, &css::compute(&small, &many, base).unwrap(), &got);
    assert_eq!(tiny.stats().bypasses, 1);
    assert_eq!(tiny.stats().entries, 0);
    let got = tiny.compute(&s, &small, &[many[0]], base, None).unwrap();
    same(
        &small,
        &css::compute(&small, &[many[0]], base).unwrap(),
        &got,
    );
    assert_eq!(tiny.stats().entries, 0);
}

#[test]
fn exact_document_order_linked_sources_and_cache_reuse() {
    use css::LinkedStylesheet as L;
    use space_browser::html::NodeKind;
    let d = doc(
        "<style>p{color:red}</style><link rel=stylesheet href='/one.css'><style>p{color:blue}</style><link rel=stylesheet href='/two.css'><p>Target</p>",
    );
    let ids: Vec<_> = d
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, n)| matches!(&n.kind, NodeKind::Element{name,..} if name == "link"))
        .map(|(i, _)| NodeId::from_index(i as u32).unwrap())
        .collect();
    let p = d
        .nodes()
        .iter()
        .enumerate()
        .find_map(|(i, n)| {
            matches!(&n.kind, NodeKind::Element{name,..} if name == "p")
                .then(|| NodeId::from_index(i as u32).unwrap())
        })
        .unwrap();
    let linked = [
        L {
            node: ids[0],
            text: "p{color:green}",
        },
        L {
            node: ids[1],
            text: "p{padding:9px}",
        },
    ];
    let limits = css::Limits::default();
    let base = css::compute_linked(&d, &linked, limits).unwrap();
    let expected = css::compute(&doc("<style>p{color:blue;padding:9px}</style><link rel=stylesheet href='/one.css'><style>p{color:blue}</style><link rel=stylesheet href='/two.css'><p>Target</p>"), &[], limits).unwrap();
    for &prop in Property::ALL {
        assert_eq!(base.get(p, prop), expected.get(p, prop));
    }
    let scope = scope(
        "https://example.test",
        "https://example.test/index",
        "linked-v1",
    );
    let mut cache = AuthorSheetCache::default();
    for _ in 0..2 {
        same(
            &d,
            &base,
            &cache
                .compute_linked(&scope, &d, &linked, &[], limits, None)
                .unwrap(),
        );
    }
    assert_eq!(cache.stats().hits, 1);
    assert_eq!(
        css::compute_linked(&d, &[linked[1], linked[0]], limits).unwrap_err(),
        css::Error::InvalidLinkedSheet
    );
    assert_eq!(
        css::compute_linked(
            &d,
            &[L {
                node: p,
                text: "p{}"
            }],
            limits
        )
        .unwrap_err(),
        css::Error::InvalidLinkedSheet
    );
}
#[test]
fn linked_anonymous_attribute_never_authorizes_credentialed_or_unknown_values() {
    use css::LinkedStylesheet as L;
    use html::NodeKind;
    for (attr, accepted) in [
        ("", true),
        ("crossorigin", true),
        ("crossorigin='anonymous'", true),
        ("crossorigin='use-credentials'", false),
        ("crossorigin='other'", false),
        ("crossorigin integrity='sha256-x'", false),
        ("crossorigin disabled", false),
    ] {
        let d = doc(&format!(
            "<head><link rel=stylesheet href=/a.css {attr}></head><p>Text</p>"
        ));
        let id = d
            .nodes()
            .iter()
            .enumerate()
            .find_map(|(i, n)| {
                matches!(&n.kind, NodeKind::Element{name,..} if name == "link")
                    .then(|| NodeId::from_index(i as u32).unwrap())
            })
            .unwrap();
        let linked = [L {
            node: id,
            text: "p{color:red}",
        }];
        let result = css::compute_linked(&d, &linked, css::Limits::default());
        if accepted {
            assert!(result.is_ok());
        } else {
            assert_eq!(result.unwrap_err(), css::Error::InvalidLinkedSheet);
        }
    }
}

#[test]
fn cached_author_sheet_never_retains_class_attribute_slots_from_another_document() {
    let a =
        doc("<section class=ancestor><p id=x data-other=a class='target needed'>One</p></section>");
    let b = doc("<section class=other><p class=targetish id=x data-other=a>Two</p></section>");
    let scope = scope(
        "https://example.test",
        "https://example.test/index",
        "classes-v1",
    );
    let sheet = ["p{color:blue}.ancestor .target.needed{color:red}.target{padding:5px}"];
    let limits = css::Limits::default();
    let mut cache = AuthorSheetCache::default();
    for (d, expected) in [(&a, "red"), (&b, "blue"), (&a, "red")] {
        let cached = cache.compute(&scope, d, &sheet, limits, None).unwrap();
        let direct = css::compute(d, &sheet, limits).unwrap();
        same(d, &cached, &direct);
        assert_eq!(
            cached.get(d.first_element("p").unwrap(), Property::Color),
            Some(expected)
        );
    }
    assert_eq!(cache.stats().hits, 2);
}
