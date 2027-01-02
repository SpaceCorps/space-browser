use space_browser::{
    css,
    html::{self, ScanMode},
    layout::{self, DrawKind, Rect, Scroll, Viewport},
};
fn id(d: &html::Document, name: &str) -> html::NodeId {
    html::NodeId::from_index(d.nodes().iter().position(|n|matches!(&n.kind,html::NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id" && a.value==name))).unwrap() as u32).unwrap()
}
fn prepare(s: &str, w: u32, h: u32) -> (html::Document, css::StyleTable) {
    let d = html::parse(s.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap();
    let t = css::compute_with_viewport(
        &d,
        &[],
        css::Limits::default(),
        css::MediaViewport {
            width: w,
            height: h,
        },
    )
    .unwrap();
    (d, t)
}
fn render(s: &str, w: u32, h: u32) -> (html::Document, layout::DisplayList) {
    let (d, t) = prepare(s, w, h);
    let list = layout::layout(
        &d,
        &t,
        Viewport {
            width: w,
            height: h,
        },
        layout::Limits::default(),
    )
    .unwrap();
    (d, list)
}
fn fill(d: &html::Document, list: &layout::DisplayList, name: &str) -> Rect {
    list.commands()
        .iter()
        .find(|c| c.node == id(d, name) && matches!(c.kind, DrawKind::Fill(_)))
        .unwrap()
        .rect
}
#[test]
fn mixed_tracks_gaps_natural_rows_and_actual_box_stretch() {
    let (d, l) = render(
        "<style>body{margin:0}#g{display:grid;width:300px;grid-template-columns:60px 25% 1fr;gap:10px}#g>div{background:#abc}#b{height:40px}#c{height:30px}#e{height:25px}#after{height:20px;background:#123}</style><div id=g><div id=a>A</div><div id=b>B</div><div id=c>C</div><div id=d>D</div><div id=e>E</div></div><div id=after>After</div>",
        360,
        640,
    );
    assert_eq!(
        fill(&d, &l, "a"),
        Rect {
            x: 0,
            y: 0,
            width: 60,
            height: 40
        }
    );
    assert_eq!(
        fill(&d, &l, "b"),
        Rect {
            x: 70,
            y: 0,
            width: 75,
            height: 40
        }
    );
    assert_eq!(
        fill(&d, &l, "c"),
        Rect {
            x: 155,
            y: 0,
            width: 145,
            height: 30
        }
    );
    assert_eq!(
        fill(&d, &l, "d"),
        Rect {
            x: 0,
            y: 50,
            width: 60,
            height: 25
        }
    );
    assert_eq!(
        fill(&d, &l, "e"),
        Rect {
            x: 70,
            y: 50,
            width: 75,
            height: 25
        }
    );
    assert_eq!(fill(&d, &l, "after").y, 75);
}
#[test]
fn repeat_zero_min_fraction_and_mobile_media_card_grid() {
    let s = "<style>:root{--cols:repeat(2,minmax(0,1fr))}body{margin:0}#g{display:grid;grid-template-columns:var(--cols);gap:12px}#g>article{background:#abc;padding:8px;box-sizing:border-box} @media (max-width:250px){#g{grid-template-columns:1fr}}</style><div id=g><article id=a>North card</article><article id=b>South card</article><article id=c>Archive</article></div>";
    let (d, l) = render(s, 360, 600);
    let a = fill(&d, &l, "a");
    let b = fill(&d, &l, "b");
    let c = fill(&d, &l, "c");
    assert_eq!((a.x, a.width, b.x, b.width), (0, 174, 186, 174));
    assert_eq!(a.y, b.y);
    assert_eq!(c.y, a.height as i32 + 12);
    let (d, l) = render(s, 240, 600);
    assert_eq!(fill(&d, &l, "a").width, 240);
    assert!(fill(&d, &l, "b").y > fill(&d, &l, "a").y);
}
#[test]
fn fractional_tracks_under_one_and_deterministic_rounding() {
    let (d, l) = render(
        "<style>body{margin:0}#g{display:grid;width:201px;grid-template-columns:.25fr .25fr;gap:1px}#g div{background:#abc}</style><div id=g><div id=a>A</div><div id=b>B</div></div>",
        320,
        480,
    );
    assert_eq!(
        (
            fill(&d, &l, "a").width,
            fill(&d, &l, "b").x,
            fill(&d, &l, "b").width
        ),
        (50, 51, 50)
    );
    let (d, l) = render(
        "<style>body{margin:0}#g{display:grid;width:101px;grid-template-columns:repeat(3,1fr)}#g div{background:#abc}</style><div id=g><div id=a>A</div><div id=b>B</div><div id=c>C</div></div>",
        320,
        480,
    );
    assert_eq!(fill(&d, &l, "c").x + fill(&d, &l, "c").width as i32, 101);
}
#[test]
fn unsupported_placement_rows_and_tracks_fall_back_without_partial_grid() {
    for (extra, child) in [
        ("grid-auto-flow:column", ""),
        ("grid-template-rows:auto auto", ""),
        ("grid-template-areas:'a b'", ""),
        (
            "grid-template-columns:repeat(auto-fit,minmax(10px,1fr))",
            "",
        ),
        ("grid-auto-rows:40px", ""),
        ("gap:10%", ""),
        ("", "grid-column:span 3"),
        ("", "grid-row:span 2"),
        ("", "grid-column:2"),
        ("", "grid-column:span 1 / span 2"),
        ("", "grid-area:featured"),
        ("", "order:2"),
    ] {
        let s = format!(
            "<style>body{{margin:0}}#g{{display:grid;grid-template-columns:1fr 1fr;{extra}}}#g div{{background:#abc}}#a{{{child}}}</style><div id=g><div id=a>A</div><div id=b>B</div></div>"
        );
        let (d, l) = render(&s, 320, 480);
        assert_eq!(fill(&d, &l, "a").x, fill(&d, &l, "b").x, "{extra}/{child}");
        assert!(fill(&d, &l, "b").y > fill(&d, &l, "a").y, "{extra}/{child}");
    }
}
struct Measure;
impl layout::TextMeasure for Measure {
    fn width(&self, t: &str, font: u32) -> Result<u32, layout::Error> {
        Ok(t.chars().count() as u32 * font / 2)
    }
}
#[test]
fn measured_cards_keep_real_links_after_scroll_and_nested_flex() {
    let s = "<style>body{margin:0}#g{display:grid;grid-template-columns:1fr 1fr;gap:8px}article{background:#abc;padding:6px;min-height:180px}.actions{display:flex;gap:4px}</style><div id=g><article>One</article><article>Two</article><article>Three</article><article>Four</article><article>Five</article><article><div class=actions><a href='/archive'>Archive</a><span>Notes</span></div></article></div>";
    let (d, t) = prepare(s, 320, 320);
    let list = layout::layout_with_measurer(
        &d,
        &t,
        Viewport {
            width: 320,
            height: 320,
        },
        layout::Limits::default(),
        &Measure,
    )
    .unwrap();
    assert!(list.page_size().height > 320);
    let link = list
        .commands()
        .iter()
        .find(|c| matches!(c.kind,DrawKind::Text{content,..}if list.text(content)==Some("Archive")))
        .unwrap();
    let scroll = list.clamp_scroll(Scroll {
        x: 0,
        y: link.rect.y as u32,
    });
    let hit = list
        .hit_test(scroll, link.rect.x + 1, link.rect.y - scroll.y as i32 + 1)
        .unwrap();
    assert_eq!(
        d.node(hit.command.node).unwrap().parent,
        d.first_element("a")
    );
}
#[test]
fn hidden_items_do_not_take_cells_and_limits_fail_closed() {
    let (d, l) = render(
        "<style>body{margin:0}#g{display:grid;grid-template-columns:1fr 1fr}#g div{background:#abc}</style><div id=g><!-- only comment --> <div hidden>Hidden</div><div id=a>A</div> <div id=b>B</div></div>",
        320,
        480,
    );
    assert_eq!(fill(&d, &l, "a").y, fill(&d, &l, "b").y);
    assert_eq!(fill(&d, &l, "a").x, 0);
    assert!(
        !l.commands()
            .iter()
            .any(|c| matches!(c.kind,DrawKind::Text{content,..}if list_text(&l,content)=="Hidden"))
    );
    let (d, t) = prepare(
        "<style>body{margin:0}#g{display:grid;grid-template-columns:2000px 2000px}</style><div id=g><div>A</div><div>B</div></div>",
        320,
        480,
    );
    assert!(
        layout::layout(
            &d,
            &t,
            Viewport {
                width: 320,
                height: 480
            },
            layout::Limits {
                max_extent: 1000,
                ..Default::default()
            }
        )
        .is_err()
    );
    let (d, l) = render(
        "<style>body{margin:0}#g{display:grid;grid-template-columns:repeat(999999,1fr)}#g div{background:#abc}</style><div id=g><div id=a>A</div><div id=b>B</div></div>",
        320,
        480,
    );
    assert!(fill(&d, &l, "b").y > fill(&d, &l, "a").y);
}
fn list_text(l: &layout::DisplayList, r: layout::TextRange) -> &str {
    l.text(r).unwrap()
}

#[test]
fn malformed_grid_values_do_not_replace_valid_track_winner() {
    let (d, l) = render(
        "<style>body{margin:0}#g{display:grid;grid-template-columns:1fr 1fr;grid-template-columns:repeat(bad);grid-template-areas:'a' nonsense}#a{grid-column:span}#g div{background:#abc}</style><div id=g><div id=a>A</div><div id=b>B</div></div>",
        320,
        480,
    );
    assert_eq!(fill(&d, &l, "a").y, fill(&d, &l, "b").y);
    assert_eq!(fill(&d, &l, "b").x, 160);
}

#[test]
fn two_value_grid_gap_keeps_separate_axes() {
    let (d, p) = render(
        "<body style='margin:0'><div style='display:grid;width:100px;grid-template-columns:1fr 1fr;gap:8px 18px'><div id=a style='height:10px;background:red'></div><div id=b style='height:20px;background:blue'></div><div id=c style='height:10px;background:green'></div></div>",
        411,
        587,
    );
    assert_eq!(fill(&d, &p, "a").width, 41);
    assert_eq!(fill(&d, &p, "b").x, 59);
    assert_eq!(fill(&d, &p, "c").y, 28);
}

#[test]
fn actual_bento_column_spans_follow_responsive_source_order() {
    let source = "<style>body{margin:0}.bento{display:grid;grid-template-columns:repeat(12,1fr);gap:16px}.span-7{grid-column:span 7}.span-5{grid-column:span 5}.span-4{grid-column:span 4}@media(max-width:980px){.span-7,.span-5,.span-4{grid-column:span 12}}@media(min-width:981px) and (max-width:1180px){.span-4{grid-column:span 6}.span-4:last-child{grid-column:span 12}}article{height:40px;background:red;border-radius:8px}</style><main class=bento><article id=a class=span-7>A</article><article id=b class=span-5>B</article><article id=c class=span-4>C</article><article id=d class=span-4>D</article><article id=e class=span-4>E</article></main>";
    for (width, expected) in [
        (
            1200,
            [(0, 0, 693), (709, 0, 491), (0, 56, 389), (405, 56, 390), (811, 56, 389)],
        ),
        (
            1000,
            [(0, 0, 577), (593, 0, 407), (0, 56, 492), (508, 56, 492), (0, 112, 1000)],
        ),
        (
            411,
            [(0, 0, 411), (0, 56, 411), (0, 112, 411), (0, 168, 411), (0, 224, 411)],
        ),
    ] {
        let (doc, styles) = prepare(source, width, 587);
        let viewport = Viewport { width, height: 587 };
        let fallback =
            layout::layout(&doc, &styles, viewport, layout::Limits::default()).unwrap();
        let measured = layout::layout_with_measurer(
            &doc,
            &styles,
            viewport,
            layout::Limits::default(),
            &Measure,
        )
        .unwrap();
        for list in [&fallback, &measured] {
            for (name, (x, y, w)) in ["a", "b", "c", "d", "e"].into_iter().zip(expected) {
                let rect = fill(&doc, list, name);
                assert_eq!(
                    rect,
                    Rect { x, y, width: w, height: 40 },
                    "{width}/{name}"
                );
                let command = list
                    .commands()
                    .iter()
                    .find(|c| c.node == id(&doc, name) && matches!(c.kind, DrawKind::Fill(_)))
                    .unwrap();
                assert_eq!(list.rounded_background(command).unwrap().rect, rect);
            }
        }
    }
}

#[test]
fn sparse_spans_preserve_holes_actual_percentage_basis_and_measured_hits() {
    let s = "<style>body{margin:0}main{display:grid;width:320px;grid-template-columns:repeat(3,1fr);gap:10px}article{height:180px;background:#abc}#a,#b{grid-column:span 2}#b{width:50%}#d{grid-column:auto / span 3}</style><main><article id=a>A</article><article hidden style='grid-column:span 3'>Hidden</article><article id=b>B</article><article id=c>C</article><article id=d><a href='/archive'>Archive</a></article></main>";
    let (doc, style) = prepare(s, 320, 320);
    let list = layout::layout_with_measurer(
        &doc,
        &style,
        Viewport { width: 320, height: 320 },
        layout::Limits::default(),
        &Measure,
    )
    .unwrap();
    let a = fill(&doc, &list, "a");
    let b = fill(&doc, &list, "b");
    let c = fill(&doc, &list, "c");
    let d = fill(&doc, &list, "d");
    assert_eq!((a.x, a.y, a.width), (0, 0, 210));
    // The second span cannot fill the remainder of row zero, and its own
    // requested percentage width is resolved against both tracks plus gap.
    assert_eq!((b.x, b.y, b.width), (0, 190, 105));
    assert_eq!((c.x, c.y, c.width), (220, 190, 100));
    assert_eq!((d.x, d.y, d.width), (0, 380, 320));
    assert!(!list.commands().iter().any(
        |c| matches!(c.kind, DrawKind::Text {content, ..} if list.text(content) == Some("Hidden"))
    ));
    let link = list
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::Text {content, ..} if list.text(content) == Some("Archive")))
        .unwrap();
    let scroll = list.clamp_scroll(Scroll {
        x: 0,
        y: link.rect.y as u32,
    });
    let hit = list
        .hit_test(scroll, link.rect.x + 1, link.rect.y - scroll.y as i32 + 1)
        .unwrap();
    assert_eq!(doc.node(hit.command.node).unwrap().parent, doc.first_element("a"));
}
