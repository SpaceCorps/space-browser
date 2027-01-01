use space_browser::{
    css::{self, Property},
    html::{self, ScanMode},
    layout::{self, Color, DrawKind, Viewport},
};
fn doc(s: &str) -> html::Document {
    html::parse(s.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap()
}
fn id(d: &html::Document, name: &str) -> html::NodeId {
    html::NodeId::from_index(d.nodes().iter().position(|n|matches!(&n.kind,html::NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id" && a.value==name))).unwrap() as u32).unwrap()
}
fn get<'a>(s: &'a css::StyleTable, d: &html::Document, name: &str, p: Property) -> &'a str {
    s.get(id(d, name), p).unwrap()
}
#[test]
fn root_inheritance_case_sensitive_cascade_and_native_paint() {
    let d = doc(
        r#"<style>:root{--accent:#124;--Accent:green;--alias:var(--accent)}
 p{color:var(--alias);background-color:var(--Accent);width:var(--size,40px)}
 #outer{--accent:red;--Accent:#abc!important;--size:80px}
 #child{--Accent:blue;background-color:var(--Accent);color:var(--accent)}
 #inline{--accent:#345; color:var(--accent)}
 </style><div id=outer style='--Accent:yellow'><p id=first>First</p><p id=child>Child</p><p id=inline style='--accent:#456'>Inline</p></div><p id=outside>Outside</p>"#,
    );
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(get(&s, &d, "first", Property::Color), "#124"); // alias computed on root before inheriting, not rebound by descendant
    assert_eq!(get(&s, &d, "first", Property::BackgroundColor), "#abc");
    assert_eq!(get(&s, &d, "first", Property::Width), "80px");
    assert_eq!(get(&s, &d, "child", Property::Color), "red");
    assert_eq!(get(&s, &d, "child", Property::BackgroundColor), "blue");
    assert_eq!(get(&s, &d, "inline", Property::Color), "#456");
    assert_eq!(get(&s, &d, "outside", Property::BackgroundColor), "green");
    assert_eq!(get(&s, &d, "outside", Property::Width), "40px");
    let paint = layout::layout(
        &d,
        &s,
        Viewport {
            width: 320,
            height: 480,
        },
        layout::Limits::default(),
    )
    .unwrap();
    assert!(paint.commands().iter().any(|c| c.node == id(&d, "first")
        && c.kind == DrawKind::Fill(Color(170, 187, 204, 255))
        && c.rect.width == 80));
    assert!(paint.commands().iter().any(|c| matches!(c.kind,DrawKind::Text{color:Color(17,34,68,255),content,..} if paint.text(content).is_some_and(|t|t.contains("First")))));
}
#[test]
fn cycles_fallbacks_and_invalid_compute_do_not_reveal_old_winners() {
    let d = doc(r#"<style>body{color:purple;--parent:green}
 p{color:red;background-color:red}
 #cycle{--a:var(--b,orange);--b:var(--a,blue);--ok:green;--unused:var(--ok,var(--unused));--onerror:var(--a,#abc);
 color:var(--a,blue);background-color:var(--onerror);width:var(--unused,32px)}
 #invalid{--bad:20px;color:var(--bad);background-color:var(--missing);width:var(--missing)}
 #explicit{color:var(--missing,initial);--parent:initial;background-color:var(--parent,blue)}
 #inherit{--parent:unset;background-color:var(--parent)}
 #nested{color:var(--missing,var(--also-missing,green))}
 #unsupported{color:var(--missing) red}
 </style><p id=cycle>Cycle</p><p id=invalid>Invalid</p><p id=explicit>Explicit</p><p id=inherit>Inherit</p><p id=nested>Nested</p><p id=unsupported>Unsupported</p>"#);
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(get(&s, &d, "cycle", Property::Color), "blue");
    assert_eq!(get(&s, &d, "cycle", Property::BackgroundColor), "#abc");
    assert_eq!(get(&s, &d, "cycle", Property::Width), "32px");
    assert_eq!(get(&s, &d, "invalid", Property::Color), "purple"); // inherits rather than red
    assert_eq!(
        get(&s, &d, "invalid", Property::BackgroundColor),
        "transparent"
    );
    assert_eq!(get(&s, &d, "invalid", Property::Width), "auto");
    assert_eq!(get(&s, &d, "explicit", Property::Color), "black");
    assert_eq!(get(&s, &d, "explicit", Property::BackgroundColor), "blue");
    assert_eq!(get(&s, &d, "inherit", Property::BackgroundColor), "green");
    assert_eq!(get(&s, &d, "nested", Property::Color), "green");
    assert_eq!(get(&s, &d, "unsupported", Property::Color), "purple");
}
#[test]
fn resource_caps_and_no_exponential_expansion() {
    let mut source = String::from("<style>p{");
    for i in 0..161 {
        source.push_str(&format!("--name{i}:1px;"));
    }
    source.push_str("}</style><p>Text</p>");
    assert!(css::compute(&doc(&source), &[], css::Limits::default()).is_err());
    let huge =
        "<style>p{--a:".to_owned() + &"x".repeat(4097) + ";color:var(--a)}</style><p>Text</p>";
    assert!(css::compute(&doc(&huge), &[], css::Limits::default()).is_err());
    let mut chain = String::from("<style>p{--a0:green;");
    for i in 1..24 {
        chain.push_str(&format!("--a{i}:var(--a{});", i - 1));
    }
    chain.push_str("color:var(--a23)}</style><p>Text</p>");
    // Memoized aliases may resolve in topological order without exceeding depth;
    // either exact color or explicit resource error is permitted.
    match css::compute(&doc(&chain), &[], css::Limits::default()) {
        Ok(s) => {
            let d = doc(&chain);
            assert_eq!(
                s.get(d.first_element("p").unwrap(), Property::Color),
                Some("green")
            );
        }
        Err(css::Error::Limit(_)) => {}
        Err(e) => panic!("unexpected {e}"),
    }
    let bomb =
        doc("<style>p{--x:red;--y:var(--x) var(--x);color:var(--y,blue)}</style><p>Text</p>");
    let style = css::compute(&bomb, &[], css::Limits::default()).unwrap();
    assert_eq!(
        style.get(bomb.first_element("p").unwrap(), Property::Color),
        Some("blue")
    );
}

#[test]
fn parsed_author_cache_never_shares_computed_custom_values_between_documents() {
    let a = doc(
        "<html style='--shade:red'><style>:root{--alias:var(--shade)}p{color:var(--alias)}</style><p id=x>One</p></html>",
    );
    let b = doc(
        "<html style='--shade:blue'><style>:root{--alias:var(--shade)}p{color:var(--alias)}</style><p id=x>Two</p></html>",
    );
    let scope = css::CacheScope::new(
        "https://example.com",
        "https://example.com/page",
        "static-v1",
    )
    .unwrap();
    let mut cache = css::AuthorSheetCache::default();
    let limits = css::Limits::default();
    for (d, expected) in [(&a, "red"), (&b, "blue"), (&a, "red")] {
        let cached = cache.compute(&scope, d, &[], limits, None).unwrap();
        let direct = css::compute(d, &[], limits).unwrap();
        assert_eq!(cached, direct);
        assert_eq!(get(&cached, d, "x", Property::Color), expected);
    }
    assert_eq!(cache.stats().misses, 1);
    assert_eq!(cache.stats().hits, 2);
}

#[test]
fn malformed_var_calls_do_not_replace_valid_earlier_declarations() {
    let d = doc(
        "<style>#a{display:none;display:var(foo);color:red;color:var()}#b{color:green;color:var(--good,var(bad))}#c{display:none;display:var(--valid-but-absent)}</style><p id=a>Hidden</p><p id=b>Green</p><p id=c>Visible</p>",
    );
    let style = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(get(&style, &d, "a", Property::Display), "none");
    assert_eq!(get(&style, &d, "a", Property::Color), "red");
    assert_eq!(get(&style, &d, "b", Property::Color), "green");
    assert_eq!(get(&style, &d, "c", Property::Display), "inline");
    let list = layout::layout(
        &d,
        &style,
        Viewport {
            width: 320,
            height: 480,
        },
        layout::Limits::default(),
    )
    .unwrap();
    assert!(!list.commands().iter().any(|c|matches!(c.kind,DrawKind::Text{content,..} if list.text(content).is_some_and(|s|s.contains("Hidden")))));
}

#[test]
fn many_custom_names_keep_per_map_and_retained_entry_bounds() {
    let declarations = |count: usize| {
        (0..count)
            .map(|i| format!("--n{i}:red;"))
            .collect::<String>()
    };
    let d = doc(&format!(
        "<style>:root{{{}}}p{{color:var(--n159)}}</style><p id=x>Color</p>",
        declarations(160)
    ));
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(get(&s, &d, "x", Property::Color), "red");
    let too_many = doc(&format!(
        "<style>:root{{{}}}</style><p>Text</p>",
        declarations(161)
    ));
    assert_eq!(
        css::compute(&too_many, &[], css::Limits::default()).unwrap_err(),
        css::Error::Limit("custom property names")
    );
    let inherited = doc(&format!(
        "<style>:root{{{}}}p{{--extra:blue}}</style><p>Text</p>",
        declarations(160)
    ));
    assert_eq!(
        css::compute(&inherited, &[], css::Limits::default()).unwrap_err(),
        css::Error::Limit("custom property names")
    );
    let many = "<p></p>".repeat(411);
    let retained = doc(&format!("<style>p{{{}}}</style>{many}", declarations(160)));
    assert_eq!(
        css::compute(&retained, &[], css::Limits::default()).unwrap_err(),
        css::Error::Limit("custom property retained entries")
    );
}
