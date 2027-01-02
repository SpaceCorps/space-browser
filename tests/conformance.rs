use space_browser::{
    css,
    html::{self, Document, NodeId, NodeKind, ScanMode},
    layout::{self, DrawKind, Rect, Viewport},
};
use std::collections::BTreeSet;

// Original minimal fixtures, derived from standards behavior, not copied WPT tests.
// A known gap records an exact observed value, not just "anything except expected".
// Panics and unexpected parse/style/layout errors are never expected failures.
#[derive(Clone, Copy)]
enum Probe {
    Text(&'static str),
    Parent(&'static str),
    Exists(&'static str),
    Attribute(&'static str, &'static str),
    Style(&'static str, css::Property),
    PaintText(&'static str),
    FillRect(&'static str),
    SameRow(&'static str, &'static str),
    SameColumn(&'static str, &'static str),
}
struct Case {
    id: &'static str,
    html: &'static str,
    probe: Probe,
    expected: &'static str,
    gap: Option<&'static str>,
}
const fn pass(id: &'static str, html: &'static str, probe: Probe, expected: &'static str) -> Case {
    Case {
        id,
        html,
        probe,
        expected,
        gap: None,
    }
}
const fn gap(
    id: &'static str,
    html: &'static str,
    probe: Probe,
    expected: &'static str,
    observed: &'static str,
) -> Case {
    Case {
        id,
        html,
        probe,
        expected,
        gap: Some(observed),
    }
}
use Probe::*;
use css::Property::*;
const CASES: &[Case] = &[
    pass(
        "html.implied-document",
        "<title>Title</title><p id=x>Body",
        Parent("x"),
        "body",
    ),
    pass(
        "html.implied-head",
        "<title id=x>Title</title><p>Body",
        Parent("x"),
        "head",
    ),
    pass(
        "html.character-reference",
        "<p id=x>A&amp;B &#x20AC; &lt;</p>",
        Text("x"),
        "A&B \u{20ac} <",
    ),
    pass(
        "html.duplicate-attribute",
        "<p id=x data-a=first DATA-A=second>Text",
        Attribute("x", "data-a"),
        "first",
    ),
    pass(
        "html.rcdata",
        "<textarea id=x>&amp;<em>literal</textarea>",
        Text("x"),
        "&<em>literal",
    ),
    pass(
        "html.void-element",
        "<img><p id=x>Body",
        Parent("x"),
        "body",
    ),
    pass(
        "html.optional-p-end",
        "<p>First<p id=x>Second",
        Parent("x"),
        "body",
    ),
    pass(
        "html.table-implied-tbody",
        "<table><tr id=x><td>Cell</td></tr></table>",
        Parent("x"),
        "tbody",
    ),
    pass(
        "html.table-foster-parent",
        "<table><p id=x>Outside</p><tr><td>Cell</td></tr></table>",
        Parent("x"),
        "body",
    ),
    pass(
        "html.adoption-agency",
        "<p><b><i>One</b><span id=x>Two</span></i></p>",
        Parent("x"),
        "i",
    ),
    // A separate known gap keeps the actual unsupported furthest-block
    // relocation visible; Phase A deliberately leaves the old tree intact.
    gap(
        "html.adoption-furthest-block",
        "<b><p id=x>One</b>Two</p>",
        Parent("x"),
        "body",
        "b",
    ),
    // Current WHATWG HTML parsing preserves customizable select content;
    // the historical in-select removal expectation was stale, not a bug fix.
    pass(
        "html.customizable-select-content",
        "<select><div id=x>Custom</div><option>Choice</option></select>",
        Parent("x"),
        "select",
    ),
    pass(
        "html.nested-select-closes-outer",
        "<select><option>One<select><p id=x>After",
        Parent("x"),
        "body",
    ),
    pass(
        "html.select-input-closes-outer",
        "<select><option>One<input id=x>",
        Parent("x"),
        "body",
    ),
    pass(
        "html.select-hr-ends-option",
        "<select><optgroup><option>One<hr id=x></select>",
        Parent("x"),
        "select",
    ),
    pass(
        "html.stray-table-cell",
        "<td id=x>Outside",
        Exists("x"),
        "false",
    ),
    pass(
        "css.specificity",
        "<style>p{color:red}.c{color:blue}#x{color:green}</style><p id=x class=c>Text",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.important",
        "<style>#x{color:green!important}</style><p id=x style='color:red'>Text",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.inheritance",
        "<div style='color:green'><span id=x>Text</span></div>",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.child-selector",
        "<style>div>span{color:green}</style><div><span id=x>Text</span></div>",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.attribute-selector",
        "<style>[data-test=yes]{color:green}</style><p id=x data-test=yes>Text",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.adjacent-sibling",
        "<style>h1+p{color:green}</style><h1>Title</h1><p id=x>Text",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.first-child",
        "<style>p:first-child{color:green}</style><div><p id=x>Text</p></div>",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.media-width",
        "<style>@media (min-width: 300px){p{color:green}}</style><p id=x>Text",
        Style("x", Color),
        "green",
    ),
    pass(
        "css.custom-property",
        "<style>p{--accent:green;color:var(--accent)}</style><p id=x>Text",
        Style("x", Color),
        "green",
    ),
    pass(
        "layout.display-none",
        "<p>Visible</p><p style='display:none'>Hidden</p>",
        PaintText("Hidden"),
        "false",
    ),
    pass(
        "layout.relative-inline",
        "<div><span id=a>One</span><span id=b>Two</span></div>",
        SameRow("a", "b"),
        "true",
    ),
    pass(
        "layout.normal-block-flow",
        "<div><p id=a>One</p><p id=b>Two</p></div>",
        SameColumn("a", "b"),
        "true",
    ),
    pass(
        "layout.fixed-box",
        "<body style='margin:0'><div id=x style='width:40px;height:20px;background:#123456'></div>",
        FillRect("x"),
        "0,0,40,20",
    ),
    pass(
        "layout.flex-row",
        "<div style='display:flex'><div id=a>One</div><div id=b>Two</div></div>",
        SameRow("a", "b"),
        "true",
    ),
    pass(
        "layout.grid-columns",
        "<div style='display:grid;grid-template-columns:1fr 1fr'><div id=a>One</div><div id=b>Two</div></div>",
        SameRow("a", "b"),
        "true",
    ),
    pass(
        "layout.absolute-offset",
        "<body style='margin:0'><div id=x style='position:absolute;left:100px;top:50px;width:40px;height:20px;background:#123456'></div>",
        FillRect("x"),
        "100,50,40,20",
    ),
    pass(
        "safety.script-inert",
        "<p>Visible</p><script>VISIBLE_SCRIPT_SOURCE</script>",
        PaintText("VISIBLE_SCRIPT_SOURCE"),
        "false",
    ),
    pass(
        "safety.style-inert",
        "<style>p{color:red} SECRET_CSS_SOURCE{color:red}</style><p>Visible</p>",
        PaintText("SECRET_CSS_SOURCE"),
        "false",
    ),
];

fn by_id(doc: &Document, id: &str) -> Option<NodeId> {
    doc.nodes().iter().position(|node|matches!(&node.kind,NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id" && a.value==id))).and_then(|i| NodeId::from_index(i as u32))
}
fn required(doc: &Document, id: &str) -> Result<NodeId, String> {
    by_id(doc, id).ok_or_else(|| format!("missing fixture node {id}"))
}
fn observe(case: &Case) -> Result<String, String> {
    let limits = html::Limits {
        max_input_bytes: 4096,
        max_nodes: 256,
        max_depth: 32,
        max_dom_bytes: 16384,
        ..html::Limits::default()
    };
    let bytes = case.html.as_bytes();
    let doc = html::parse(bytes, limits, ScanMode::Scalar).map_err(|e| format!("parse: {e}"))?;
    let mut streaming = html::Parser::new(limits, ScanMode::Auto).map_err(|e| e.to_string())?;
    for chunk in bytes.chunks(7) {
        streaming.push(chunk).map_err(|e| e.to_string())?;
    }
    let streamed = streaming.finish().map_err(|e| e.to_string())?;
    if doc != streamed {
        return Err("scalar and chunked DOM disagree".into());
    }
    let styles = css::compute_with_viewport(
        &doc,
        &[],
        css::Limits {
            max_source_bytes: 4096,
            max_match_work: 250_000,
            max_styles: 256,
            ..css::Limits::default()
        },
        css::MediaViewport {
            width: 360,
            height: 640,
        },
    )
    .map_err(|e| format!("cascade: {e}"))?;
    let paint = layout::layout(
        &doc,
        &styles,
        Viewport {
            width: 360,
            height: 640,
        },
        layout::Limits {
            max_nodes: 256,
            max_depth: 32,
            max_draw_items: 512,
            max_text_bytes: 16384,
            max_retained_bytes: 65536,
            max_extent: 8192,
        },
    )
    .map_err(|e| format!("layout: {e}"))?;
    let text_rect = |id: &str| -> Result<Rect, String> {
        let id = required(&doc, id)?;
        paint
            .commands()
            .iter()
            .find(|c| {
                matches!(c.kind, DrawKind::Text { .. })
                    && doc.node(c.node).is_some_and(|n| n.parent == Some(id))
            })
            .map(|c| c.rect)
            .ok_or_else(|| "missing direct text draw".into())
    };
    Ok(match case.probe {
        Text(id) => doc
            .text_content(required(&doc, id)?)
            .ok_or("missing text")?,
        Parent(id) => {
            let p = doc
                .node(required(&doc, id)?)
                .and_then(|n| n.parent)
                .and_then(|p| doc.node(p))
                .ok_or("missing parent")?;
            match &p.kind {
                NodeKind::Element { name, .. } => name.clone(),
                _ => "<non-element>".into(),
            }
        }
        Exists(id) => by_id(&doc, id).is_some().to_string(),
        Attribute(id, key) => {
            let n = doc.node(required(&doc, id)?).ok_or("missing node")?;
            match &n.kind {
                NodeKind::Element { attributes, .. } => attributes
                    .iter()
                    .find(|a| a.name == key)
                    .ok_or("missing attribute")?
                    .value
                    .clone(),
                _ => return Err("not an element".into()),
            }
        }
        Style(id, p) => styles
            .get(required(&doc, id)?, p)
            .unwrap_or("<missing>")
            .into(),
        PaintText(s) => paint
            .commands()
            .iter()
            .any(|c| match c.kind {
                DrawKind::Text { content, .. } => {
                    paint.text(content).is_some_and(|t| t.contains(s))
                }
                _ => false,
            })
            .to_string(),
        FillRect(id) => {
            let id = required(&doc, id)?;
            let r = paint
                .commands()
                .iter()
                .find(|c| {
                    c.node == id && c.kind == DrawKind::Fill(layout::Color(0x12, 0x34, 0x56, 255))
                })
                .ok_or("missing expected fill")?
                .rect;
            format!("{},{},{},{}", r.x, r.y, r.width, r.height)
        }
        SameRow(a, b) => {
            let (a, b) = (text_rect(a)?, text_rect(b)?);
            (a.y == b.y && a.x < b.x).to_string()
        }
        SameColumn(a, b) => {
            let (a, b) = (text_rect(a)?, text_rect(b)?);
            (a.x == b.x && a.y < b.y).to_string()
        }
    })
}
#[test]
fn static_web_conformance() {
    let mut names = BTreeSet::new();
    let (mut passed, mut known_gaps, mut unexpected) = (0, 0, Vec::new());
    for c in CASES {
        assert!(names.insert(c.id), "duplicate fixture {}", c.id);
        let got = observe(c).unwrap_or_else(|e| panic!("{} unexpected engine error: {e}", c.id));
        let status = match (got == c.expected, c.gap) {
            (true, None) => {
                passed += 1;
                "PASS"
            }
            (false, Some(previous)) if got == previous => {
                known_gaps += 1;
                "KNOWN_GAP"
            }
            (true, Some(_)) => {
                unexpected.push(c.id);
                "NEW_PASS"
            }
            _ => {
                unexpected.push(c.id);
                "REGRESSION"
            }
        };
        println!(
            "{status}\t{}\texpected={:?}\tobserved={:?}",
            c.id, c.expected, got
        );
    }
    println!(
        "static fixture summary: {passed} pass, {known_gaps} known gaps, {} unexpected of {}",
        unexpected.len(),
        CASES.len()
    );
    assert!(
        unexpected.is_empty(),
        "review fixture baseline changes: {unexpected:?}"
    );
}
