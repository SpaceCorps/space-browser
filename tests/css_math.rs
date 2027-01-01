use space_browser::{
    css,
    html::{self, Document, NodeId, NodeKind, ScanMode},
    layout::{self, Color, DisplayList, DrawKind, Viewport},
};
fn render(source: &str, width: u32, height: u32) -> (Document, css::StyleTable, DisplayList) {
    let doc = html::parse(source.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap();
    let styles = css::compute_with_viewport(
        &doc,
        &[],
        css::Limits::default(),
        css::MediaViewport { width, height },
    )
    .unwrap();
    let paint = layout::layout(
        &doc,
        &styles,
        Viewport { width, height },
        layout::Limits::default(),
    )
    .unwrap();
    (doc, styles, paint)
}
fn id(doc: &Document, name: &str) -> NodeId {
    NodeId::from_index(doc.nodes().iter().position(|node|matches!(&node.kind,NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id"&&a.value==name))).unwrap() as u32).unwrap()
}
fn fill(doc: &Document, paint: &DisplayList, name: &str) -> layout::Rect {
    paint
        .commands()
        .iter()
        .find(|c| c.node == id(doc, name) && matches!(c.kind, DrawKind::Fill(_)))
        .unwrap()
        .rect
}
const RESPONSIVE: &str = "<style>body{margin:0;font-size:16px}#card{width:min(80vw, 300px);box-sizing:border-box;padding:clamp(8px, 2vw, 16px) max(10px, 2vw);background:red}#heading{font-size:clamp(1.5rem, 5vw, 3rem);line-height:1;margin:0}</style><div id=card><p id=heading><span id=child>Title</span></p></div>";
#[test]
fn actual_responsive_box_padding_font_and_inheritance_geometry() {
    for (width, pad_y, pad_x, font) in [(411, 8, 10, 24), (620, 12, 12, 31), (1024, 16, 20, 48)] {
        let (d, s, p) = render(RESPONSIVE, width, 587);
        assert_eq!(fill(&d, &p, "card").width, 300);
        assert_eq!(
            s.get(id(&d, "child"), css::Property::FontSize),
            Some(format!("{font}.000px").as_str())
        );
        let text = p
            .commands()
            .iter()
            .find(|c| matches!(c.kind,DrawKind::Text{content,..} if p.text(content)==Some("Title")))
            .unwrap();
        assert_eq!((text.rect.x, text.rect.y), (pad_x, pad_y));
        assert!(matches!(text.kind,DrawKind::Text{font_px,..} if font_px==font));
    }
}
#[test]
fn malformed_math_retains_previous_longhand_and_atomic_shorthand() {
    let source = "<style>body{margin:0}#card{width:100px;width:min(10px,0);padding:4px;padding:clamp(1px,2px) 20px;background:red}#heading{font-size:20px;font-size:max(12px,1svh)}</style><div id=card><span id=heading>Title</span></div>";
    let (d, s, p) = render(source, 411, 587);
    assert_eq!(s.get(id(&d, "card"), css::Property::Width), Some("100px"));
    assert_eq!(
        s.get(id(&d, "card"), css::Property::PaddingLeft),
        Some("4px")
    );
    assert_eq!(
        s.get(id(&d, "heading"), css::Property::FontSize),
        Some("20px")
    );
    assert_eq!(fill(&d, &p, "card").width, 108);
}
#[test]
fn whole_variable_font_math_and_context_free_fallback() {
    let source = "<style>#a{font-size:20px;font-size:clamp(1rem,5vw,3rem)}#b{--size:clamp(1rem,4vw,3rem);font-size:var(--size)}</style><p id=a>A</p><p id=b><span id=c>B</span></p>";
    let (d, s, _) = render(source, 620, 587);
    assert_eq!(
        s.get(id(&d, "a"), css::Property::FontSize),
        Some("31.000px")
    );
    assert_eq!(
        s.get(id(&d, "b"), css::Property::FontSize),
        Some("24.800px")
    );
    assert_eq!(
        s.get(id(&d, "c"), css::Property::FontSize),
        Some("24.800px")
    );
    let plain = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(
        plain.get(id(&d, "a"), css::Property::FontSize),
        Some("20px")
    );
}
#[test]
fn real_gap_components_and_percent_guard_preserve_grid_fallback() {
    let source = "<style>body{margin:0}#flex{display:flex;flex-wrap:wrap;width:100px;gap:clamp(6px, 2vw, 12px) max(4px, 2vw)}#flex div{width:45px;height:20px;background:red}#grid{display:grid;width:100px;grid-template-columns:1fr 1fr;gap:min(5%,8px)}#grid div{height:20px;background:blue}</style><div id=flex><div id=a></div><div id=b></div><div id=c></div></div><div id=grid><div id=d></div><div id=e></div></div>";
    let (d, _, p) = render(source, 411, 587);
    assert_eq!(fill(&d, &p, "a").x, 0);
    assert_eq!(fill(&d, &p, "b").x, 53);
    assert_eq!(fill(&d, &p, "c").y, 28);
    let a = fill(&d, &p, "d");
    let b = fill(&d, &p, "e");
    assert_eq!(a.width, 100);
    assert_eq!(b.y, a.y + 20);
    assert!(
        p.commands()
            .iter()
            .any(|c| c.kind == DrawKind::Fill(Color(255, 0, 0, 255)))
    );
}

#[test]
fn invalid_float_spelling_preserves_declaration_and_oversize_font_math_is_bounded() {
    let (d, s, _) = render(
        "<style>body{font-size:20px}#a{width:80px;width:min(1.px,20px);font-size:max(1000px,1vw)}</style><div id=a><span id=b>Text</span></div>",
        411,
        587,
    );
    assert_eq!(s.get(id(&d, "a"), css::Property::Width), Some("80px"));
    assert_eq!(s.get(id(&d, "a"), css::Property::FontSize), Some("20px"));
    assert_eq!(s.get(id(&d, "b"), css::Property::FontSize), Some("20px"));
}
