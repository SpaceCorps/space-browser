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
fn color<'a>(s: &'a css::StyleTable, d: &html::Document, name: &str) -> &'a str {
    s.get(id(d, name), Property::Color).unwrap()
}
#[test]
fn actual_element_siblings_ignore_text_comments_and_preserve_scope() {
    let d = doc(
        r#"<style>p{color:black}section > p:first-child{color:#123}p:last-child{color:blue}
      h2 + p {color:red}h2 ~ p {background-color:#abc}section > p:only-child{color:green}
      h2 + p + p {color:purple}</style>
      <section>text<!--comment--><p id=first>First</p><h2>Heading</h2> text <!--gap--><p id=next>Next</p>
      <p id=third>Third</p><aside><p id=nested>Nested</p></aside><p id=last>Last</p></section>
      <section> whitespace <!--gap--><p id=only>Only</p>text</section>"#,
    );
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(color(&s, &d, "first"), "#123");
    assert_eq!(color(&s, &d, "next"), "red");
    assert_eq!(color(&s, &d, "third"), "purple");
    assert_eq!(color(&s, &d, "last"), "blue");
    assert_eq!(color(&s, &d, "only"), "green");
    assert_eq!(
        s.get(id(&d, "nested"), Property::BackgroundColor),
        Some("transparent")
    );
    assert_eq!(
        s.get(id(&d, "last"), Property::BackgroundColor),
        Some("#abc")
    );
    let list = layout::layout(
        &d,
        &s,
        Viewport {
            width: 360,
            height: 640,
        },
        layout::Limits::default(),
    )
    .unwrap();
    assert!(list.commands().iter().any(|c|matches!(c.kind,DrawKind::Text{content,color:Color(255,0,0,255),..} if list.text(content)==Some("Next"))));
    // Existing trusted query API intentionally remains its old restrictive grammar.
    assert_eq!(css::query_basic(&d, "h2 + p", 16).unwrap(), None);
    assert_eq!(css::query_basic(&d, "p:first-child", 16).unwrap(), None);
}
#[test]
fn fostered_element_siblings_follow_tree_order() {
    let d = doc(
        "<style>#host > p:first-child{color:red}#foster + table{background-color:#abc}table + #end{color:green}#foster ~ #end{font-size:21px}</style><div id=host>Before<table>Outside<p id=foster>Foster<span> child</span><tr><td>Cell</td></tr>After</table><p id=end>End</p></div>",
    );
    assert!(d.validate_links());
    assert_eq!(
        d.node(id(&d, "foster")).unwrap().parent,
        Some(id(&d, "host"))
    );
    let style = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(color(&style, &d, "foster"), "red");
    assert_eq!(
        style.get(d.first_element("table").unwrap(), Property::BackgroundColor),
        Some("#abc")
    );
    assert_eq!(color(&style, &d, "end"), "green");
    assert_eq!(style.get(id(&d, "end"), Property::FontSize), Some("21px"));
}
#[test]
fn complex_matching_backtracks_to_earlier_sibling_and_invalid_lists_ignored() {
    let d = doc(
        "<style>p{color:black}.anchor + .match ~ p.target{color:green}p.target{color:red}p.target, p:unsupported{color:blue}p:first-child(){color:yellow}p + + p{color:yellow}</style><div><i class=anchor>A</i><i class=match>M</i><i class=match>N</i><p id=target class=target>Target</p></div><div><p id=other class=target>Other</p></div>",
    );
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(color(&s, &d, "target"), "green");
    assert_eq!(color(&s, &d, "other"), "red");
}
#[test]
fn siblings_are_document_local_in_parsed_author_cache() {
    let sheet = "<style>h2 + p{color:red}p:first-child{font-size:23px}</style>";
    let a = doc(&format!("{sheet}<div><h2>A</h2><p id=x>Text</p></div>"));
    let b = doc(&format!("{sheet}<div><p id=x>Text</p><h2>A</h2></div>"));
    let scope = css::CacheScope::new(
        "https://example.com",
        "https://example.com/page",
        "static-v1",
    )
    .unwrap();
    let mut cache = css::AuthorSheetCache::default();
    for (d, expected) in [(&a, "red"), (&b, "black"), (&a, "red")] {
        let cached = cache
            .compute(&scope, d, &[], css::Limits::default(), None)
            .unwrap();
        assert_eq!(
            cached,
            css::compute(d, &[], css::Limits::default()).unwrap()
        );
        assert_eq!(color(&cached, d, "x"), expected);
    }
    assert_eq!(cache.stats().hits, 2);
}
#[test]
fn sibling_traversal_is_bounded_and_adjacency_remains_linear() {
    let body = "<p>Text</p>".repeat(1000);
    let source = format!("<style>p + p{{color:green}}</style><div>{body}</div>");
    let limits = css::Limits {
        max_match_work: 160_000,
        ..Default::default()
    };
    assert!(css::compute(&doc(&source), &[], limits).is_ok());
    let source = format!("<style>.absent ~ p{{color:green}}</style><div>{body}</div>");
    assert!(matches!(
        css::compute(&doc(&source), &[], limits),
        Err(css::Error::Limit("selector/cascade work"))
    ));
}
