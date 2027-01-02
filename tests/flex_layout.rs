use space_browser::{
    css,
    html::{self, Document, NodeId, NodeKind, ScanMode},
    layout::{self, Color, DisplayList, DrawKind, Rect, Scroll, Viewport},
};

fn parse(markup: &str) -> Document {
    html::parse(markup.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap()
}
fn render(markup: &str, width: u32, height: u32) -> (Document, DisplayList) {
    let doc = parse(markup);
    let viewport = Viewport { width, height };
    let styles = css::compute_with_viewport(
        &doc,
        &[],
        css::Limits::default(),
        css::MediaViewport { width, height },
    )
    .unwrap();
    let paint = layout::layout(&doc, &styles, viewport, layout::Limits::default()).unwrap();
    (doc, paint)
}
fn id(doc: &Document, name: &str) -> NodeId {
    let i=doc.nodes().iter().position(|node|matches!(&node.kind,NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id" && a.value==name))).unwrap();
    NodeId::from_index(i as u32).unwrap()
}
fn fill(doc: &Document, paint: &DisplayList, name: &str, c: Color) -> Rect {
    paint
        .commands()
        .iter()
        .find(|item| item.node == id(doc, name) && item.kind == DrawKind::Fill(c))
        .unwrap()
        .rect
}
const RED: Color = Color(255, 0, 0, 255);
const BLUE: Color = Color(0, 0, 255, 255);
const GREEN: Color = Color(0, 128, 0, 255);

#[test]
fn row_box_sizing_gap_space_between_and_following_block_geometry() {
    let (d, p) = render(
        "<style>body{margin:0}#row{display:flex;width:240px;padding:5px;gap:10px;justify-content:space-between;background:#abc}#a{width:50px;height:20px;box-sizing:border-box;padding:2px;border:1px solid red;background:green;margin-left:5px}#b{width:25%;height:30px;background:blue;margin-right:5px}#tail{height:12px;background:red}</style><div id=row><div id=a></div><div id=b></div></div><div id=tail></div>",
        360,
        640,
    );
    assert_eq!(
        fill(&d, &p, "a", GREEN),
        Rect {
            x: 10,
            y: 5,
            width: 50,
            height: 20
        }
    );
    assert_eq!(
        fill(&d, &p, "b", BLUE),
        Rect {
            x: 180,
            y: 5,
            width: 60,
            height: 30
        }
    );
    assert_eq!(
        fill(&d, &p, "row", Color(170, 187, 204, 255)),
        Rect {
            x: 0,
            y: 0,
            width: 250,
            height: 40
        }
    );
    assert_eq!(
        fill(&d, &p, "tail", RED),
        Rect {
            x: 0,
            y: 40,
            width: 360,
            height: 12
        }
    );
    assert_eq!(
        p.page_size(),
        Viewport {
            width: 360,
            height: 640
        }
    );
}

#[test]
fn default_stretch_and_cross_center_use_actual_box_heights() {
    let (d, p) = render(
        "<body style='margin:0'><div style='display:flex;width:120px;height:60px;gap:10px'><div id=a style='width:30px;background:red;border:2px solid blue'>A</div><div id=b style='width:30px;height:30px;background:green'>B</div></div><div style='display:flex;width:120px;height:70px;gap:10px;align-items:center'><div id=c style='width:30px;height:20px;background:red'></div><div id=e style='width:30px;height:40px;background:blue'></div></div>",
        360,
        640,
    );
    assert_eq!(
        fill(&d, &p, "a", RED),
        Rect {
            x: 0,
            y: 0,
            width: 34,
            height: 60
        }
    );
    assert_eq!(
        fill(&d, &p, "b", GREEN),
        Rect {
            x: 44,
            y: 0,
            width: 30,
            height: 30
        }
    );
    assert!(p.commands().iter().any(|c| c.node == id(&d, "a")
        && c.kind == DrawKind::Fill(BLUE)
        && c.rect
            == Rect {
                x: 0,
                y: 58,
                width: 34,
                height: 2
            }));
    assert_eq!(
        fill(&d, &p, "c", RED),
        Rect {
            x: 0,
            y: 85,
            width: 30,
            height: 20
        }
    );
    assert_eq!(
        fill(&d, &p, "e", BLUE),
        Rect {
            x: 40,
            y: 75,
            width: 30,
            height: 40
        }
    );
}

#[test]
fn column_main_axis_gap_center_and_cross_end() {
    let (d, p) = render(
        "<body style='margin:0'><div style='display:flex;flex-direction:column;width:160px;height:180px;gap:10px;justify-content:center;align-items:flex-end'><div id=a style='width:50px;height:30px;background:red'></div><div id=b style='width:80px;height:40px;background:blue'></div></div><div id=tail style='height:10px;background:green'></div>",
        360,
        640,
    );
    assert_eq!(
        fill(&d, &p, "a", RED),
        Rect {
            x: 110,
            y: 50,
            width: 50,
            height: 30
        }
    );
    assert_eq!(
        fill(&d, &p, "b", BLUE),
        Rect {
            x: 80,
            y: 90,
            width: 80,
            height: 40
        }
    );
    assert_eq!(
        fill(&d, &p, "tail", GREEN),
        Rect {
            x: 0,
            y: 180,
            width: 360,
            height: 10
        }
    );
}

#[test]
fn main_axis_distribution_is_deterministic_for_multiple_items() {
    for (mode, positions) in [
        ("flex-start", [0, 30, 60]),
        ("center", [25, 55, 85]),
        ("flex-end", [50, 80, 110]),
        ("space-between", [0, 55, 110]),
        ("space-around", [8, 55, 101]),
        ("space-evenly", [12, 55, 97]),
    ] {
        let markup = format!(
            "<body style='margin:0'><div style='display:flex;width:130px;gap:10px;justify-content:{mode}'><div id=a style='width:20px;height:10px;background:red'></div><div id=b style='width:20px;height:10px;background:red'></div><div id=c style='width:20px;height:10px;background:red'></div></div>"
        );
        let (d, p) = render(&markup, 360, 640);
        assert_eq!(
            ["a", "b", "c"].map(|n| fill(&d, &p, n, RED).x),
            positions,
            "{mode}"
        );
    }
}

struct MobileMeasure;
impl layout::TextMeasure for MobileMeasure {
    fn width(&self, text: &str, font: u32) -> Result<u32, layout::Error> {
        Ok(text.chars().count() as u32 * font.div_ceil(2))
    }
}
#[test]
fn mobile_measured_row_and_nested_column_keep_real_link_hit() {
    let markup = "<body style='margin:0'><div style='height:120px'></div><nav style='display:flex;width:240px;gap:12px;justify-content:center'><a href='local:approved' id=a style='background:red;padding:4px'>Open</a> <a href='local:other' id=b style='background:blue;padding:4px'>Next</a><a style='display:none'>Hidden</a></nav><section style='display:flex;flex-direction:column;gap:5px'><div id=one style='height:10px;background:red'></div><div id=two style='height:10px;background:green'></div></section>";
    let doc = parse(markup);
    let viewport = Viewport {
        width: 240,
        height: 100,
    };
    let styles = css::compute(&doc, &[], css::Limits::default()).unwrap();
    let paint = layout::layout_with_measurer(
        &doc,
        &styles,
        viewport,
        layout::Limits::default(),
        &MobileMeasure,
    )
    .unwrap();
    assert_eq!(
        fill(&doc, &paint, "a", RED),
        Rect {
            x: 74,
            y: 120,
            width: 40,
            height: 28
        }
    );
    assert_eq!(
        fill(&doc, &paint, "b", BLUE),
        Rect {
            x: 126,
            y: 120,
            width: 40,
            height: 28
        }
    );
    assert_eq!(
        fill(&doc, &paint, "one", RED),
        Rect {
            x: 0,
            y: 148,
            width: 240,
            height: 10
        }
    );
    assert_eq!(
        fill(&doc, &paint, "two", GREEN),
        Rect {
            x: 0,
            y: 163,
            width: 240,
            height: 10
        }
    );
    let scroll = paint.clamp_scroll(Scroll { x: 0, y: 120 });
    let word = paint
        .commands()
        .iter()
        .find(|c| matches!(c.kind,DrawKind::Text{content,..} if paint.text(content)==Some("Open")))
        .unwrap();
    let hit = layout::local_anchor_at(
        &doc,
        &paint,
        scroll,
        word.rect.x + 1,
        word.rect.y - scroll.y as i32 + 1,
    )
    .unwrap();
    assert_eq!(hit.page_id, "approved");
    assert!(paint.commands().iter().all(
        |c| !matches!(c.kind,DrawKind::Text{content,..} if paint.text(content)==Some("Hidden"))
    ));
}

#[test]
fn nested_flex_and_unsupported_auto_size_or_wrap_fallback_preserve_readability() {
    let (d, p) = render(
        "<body style='margin:0'><div style='display:flex;width:180px;gap:10px'><div style='display:flex;flex-direction:column;width:80px;gap:5px'><div id=a style='height:15px;background:red'></div><div id=b style='height:15px;background:green'></div></div><div id=c style='width:60px;height:20px;background:blue'></div></div><div style='display:flex;flex-wrap:wrap-reverse'><div id=x style='height:20px;background:red'></div><div id=y style='height:20px;background:blue'></div></div><div style='display:flex'><div id=z style='background:green'><div>Complex</div></div><div id=w style='height:20px;background:red'></div></div>",
        360,
        640,
    );
    assert_eq!(
        fill(&d, &p, "a", RED),
        Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 15
        }
    );
    assert_eq!(
        fill(&d, &p, "b", GREEN),
        Rect {
            x: 0,
            y: 20,
            width: 80,
            height: 15
        }
    );
    assert_eq!(
        fill(&d, &p, "c", BLUE),
        Rect {
            x: 90,
            y: 0,
            width: 60,
            height: 20
        }
    );
    assert_eq!(
        fill(&d, &p, "x", RED),
        Rect {
            x: 0,
            y: 35,
            width: 360,
            height: 20
        }
    );
    assert_eq!(
        fill(&d, &p, "y", BLUE),
        Rect {
            x: 0,
            y: 55,
            width: 360,
            height: 20
        }
    );
    assert_eq!(fill(&d, &p, "z", GREEN).width, 360);
    assert_eq!(fill(&d, &p, "w", RED).y, 95);
}

#[test]
fn overflow_remains_visible_and_extent_budget_aborts_without_partial_list() {
    let markup = "<body style='margin:0'><div style='display:flex;width:100px;gap:10px'><div id=a style='width:80px;height:20px;background:red'></div><div id=b style='width:80px;height:20px;background:blue'></div></div>";
    let (d, p) = render(markup, 100, 100);
    assert_eq!(fill(&d, &p, "b", BLUE).x, 90);
    assert_eq!(p.page_size().width, 170);
    let styles = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert!(matches!(
        layout::layout(
            &d,
            &styles,
            Viewport {
                width: 100,
                height: 100
            },
            layout::Limits {
                max_extent: 150,
                ..Default::default()
            }
        ),
        Err(layout::Error::Limit(_))
    ));
    assert!(matches!(
        layout::layout(
            &d,
            &styles,
            Viewport {
                width: 100,
                height: 100
            },
            layout::Limits {
                max_draw_items: 1,
                ..Default::default()
            }
        ),
        Err(layout::Error::Limit(_))
    ));
}

#[test]
fn bounded_flex_plan_and_unsupported_anonymous_runs_fall_back_without_partial_paint() {
    let markup = format!(
        "<body style='margin:0'><div style='display:flex'><div id=a style='height:10px;background:red'></div><div id=b style='height:10px;background:blue'></div>{}</div>",
        "<span hidden></span>".repeat(1024)
    );
    let (d, p) = render(&markup, 360, 640);
    assert_eq!(
        fill(&d, &p, "a", RED),
        Rect {
            x: 0,
            y: 0,
            width: 360,
            height: 10
        }
    );
    assert_eq!(
        fill(&d, &p, "b", BLUE),
        Rect {
            x: 0,
            y: 10,
            width: 360,
            height: 10
        }
    );
    let (d, p) = render(
        "<body style='margin:0'><div style='display:flex'>One<!--separator-->Two<div id=x style='height:10px;background:green'></div></div>",
        360,
        640,
    );
    assert_eq!(
        fill(&d, &p, "x", GREEN),
        Rect {
            x: 0,
            y: 20,
            width: 360,
            height: 10
        }
    );
}

#[test]
fn skipped_flex_children_keep_normal_visit_and_depth_budgets() {
    let skipped = "<!--x--><span hidden>unvisited descendant</span> \n ".repeat(16);
    let flex = format!(
        "<body style='margin:0'><div style='display:flex'><div>Visible</div>{skipped}</div>"
    );
    let normal = flex.replace("display:flex", "display:block");
    let render_bounded = |markup: &str, depth: usize| {
        let doc = parse(markup);
        let style = css::compute(&doc, &[], css::Limits::default()).unwrap();
        layout::layout(
            &doc,
            &style,
            Viewport {
                width: 360,
                height: 640,
            },
            layout::Limits {
                max_nodes: doc.nodes().len(),
                max_depth: depth,
                ..Default::default()
            },
        )
    };
    let a = render_bounded(&flex, 32).unwrap();
    let b = render_bounded(&normal, 32).unwrap();
    assert_eq!(a.stats().visited_nodes, b.stats().visited_nodes);
    // A flex containing only ignored children must reject exactly as a block
    // when visiting their depth is out of budget.
    for display in ["flex", "block"] {
        let markup = format!(
            "<body><div style='display:{display}'><!--ignored--><span hidden>hidden</span> </div>"
        );
        assert!(
            matches!(
                render_bounded(&markup, 3),
                Err(layout::Error::Limit("layout depth"))
            ),
            "{display}"
        );
    }
    // A successful plan counts direct children before descending into an
    // intrinsic text item, and fallbacks still count through ordinary flow.
    assert!(matches!(
        render_bounded(&flex, 4),
        Err(layout::Error::Limit("layout depth"))
    ));
    let fallback = flex.replace("display:flex", "display:flex;flex-wrap:wrap");
    let fallback_paint = render_bounded(&fallback, 32).unwrap();
    assert_eq!(
        fallback_paint.stats().visited_nodes,
        b.stats().visited_nodes
    );
}

#[test]
fn wrapped_rows_use_independent_gaps_natural_height_and_per_line_justify() {
    let (d, p) = render(
        "<body style='margin:0'><div style='display:flex;flex-wrap:wrap;width:130px;gap:8px 18px;justify-content:space-between;align-items:center'><div id=a style='width:50px;height:20px;background:red'></div><div id=b style='width:50px;height:30px;background:blue'></div><div id=c style='width:100px;height:12px;background:green'></div><div id=e style='width:150px;height:15px;background:red'></div></div><div id=tail style='height:5px;background:blue'></div>",
        411,
        587,
    );
    assert_eq!(
        fill(&d, &p, "a", RED),
        Rect {
            x: 0,
            y: 5,
            width: 50,
            height: 20
        }
    );
    assert_eq!(
        fill(&d, &p, "b", BLUE),
        Rect {
            x: 80,
            y: 0,
            width: 50,
            height: 30
        }
    );
    assert_eq!(
        fill(&d, &p, "c", GREEN),
        Rect {
            x: 0,
            y: 38,
            width: 100,
            height: 12
        }
    );
    assert_eq!(
        fill(&d, &p, "e", RED),
        Rect {
            x: 0,
            y: 58,
            width: 150,
            height: 15
        }
    );
    assert_eq!(fill(&d, &p, "tail", BLUE).y, 73);
}

#[test]
fn mobile_chip_and_card_links_wrap_with_real_hit_geometry() {
    let markup = "<style>body{margin:0}nav{display:flex;flex-wrap:wrap;width:125px;gap:8px 18px}a{padding:4px;background:red}</style><nav><a href='local:one' id=a>Browser</a><a href='local:two' id=b>Runner</a><a href='local:three' id=c>Tools</a></nav>";
    let doc = parse(markup);
    let styles = css::compute(&doc, &[], css::Limits::default()).unwrap();
    let paint = layout::layout_with_measurer(
        &doc,
        &styles,
        Viewport {
            width: 411,
            height: 587,
        },
        layout::Limits::default(),
        &MobileMeasure,
    )
    .unwrap();
    assert_eq!(
        fill(&doc, &paint, "a", RED),
        Rect {
            x: 0,
            y: 0,
            width: 64,
            height: 28
        }
    );
    assert_eq!(
        fill(&doc, &paint, "b", RED),
        Rect {
            x: 0,
            y: 36,
            width: 56,
            height: 28
        }
    );
    assert_eq!(
        fill(&doc, &paint, "c", RED),
        Rect {
            x: 74,
            y: 36,
            width: 48,
            height: 28
        }
    );
    let word = paint
        .commands()
        .iter()
        .find(
            |c| matches!(c.kind,DrawKind::Text{content,..} if paint.text(content)==Some("Runner")),
        )
        .unwrap();
    assert_eq!(
        layout::local_anchor_at(
            &doc,
            &paint,
            Scroll { x: 0, y: 0 },
            word.rect.x + 1,
            word.rect.y + 1
        )
        .unwrap()
        .page_id,
        "two"
    );
}

#[test]
fn gap_two_values_column_and_invalid_three_value_cascade() {
    let (d, p) = render(
        "<body style='margin:0'><div style='display:flex;flex-direction:column;gap:8px 18px;gap:1px 2px 3px'><div id=a style='height:10px;background:red'></div><div id=b style='height:10px;background:blue'></div></div>",
        411,
        587,
    );
    assert_eq!(fill(&d, &p, "b", BLUE).y - fill(&d, &p, "a", RED).y, 18);
}

#[test]
fn wrapped_item_translation_preserves_gradient_and_image_clip_geometry() {
    let (d, p) = render(
        "<body style='margin:0'><div style='display:flex;flex-wrap:wrap;width:100px;gap:8px 18px'><div style='width:90px;height:20px'></div><div style='width:80px;overflow:hidden'><a href='local:guide'><span style='background:linear-gradient(90deg,#123456 0%,#abcdef 100%);background-clip:text;color:transparent'>Guide</span></a><img width='40' height='30' src='inert.png'></div></div>",
        411,
        587,
    );
    let word = p
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::GradientText { .. }))
        .unwrap();
    assert_eq!(word.rect.y, 28);
    let owner = match word.kind {
        DrawKind::GradientText { owner, .. } => owner,
        _ => unreachable!(),
    };
    assert!(p.gradient(owner).is_some());
    assert_eq!(
        layout::local_anchor_at(&d, &p, Scroll::default(), word.rect.x + 1, word.rect.y + 1)
            .unwrap()
            .page_id,
        "guide"
    );
    let image = p
        .commands()
        .iter()
        .find(|c| {
            matches!(
                c.kind,
                DrawKind::ImagePlaceholder {
                    clip_proven: true,
                    ..
                }
            )
        })
        .unwrap();
    assert!(image.rect.y >= 28);
    assert_eq!(image.rect.width, 40);
}

#[test]
fn rounded_metadata_uses_final_shifted_flex_and_stretched_grid_boxes() {
    use space_browser::rounded_geometry::Radii;
    let (doc, paint) = render(
        "<body style='margin:0'><div style='display:flex;width:120px;height:60px;gap:10px'><div id=a style='width:30px;background:red;border:2px solid blue'>A</div><div id=b style='width:30px;height:30px;background:green'>B</div></div><div style='display:flex;width:120px;height:70px;gap:10px;align-items:center'><div id=c style='width:30px;height:20px;background:red;border-radius:50%'></div><div id=e style='width:30px;height:40px;background:blue;border-radius:50%'></div></div>",
        360,
        640,
    );
    for (name, color, expected) in [
        (
            "c",
            RED,
            Rect {
                x: 0,
                y: 85,
                width: 30,
                height: 20,
            },
        ),
        (
            "e",
            BLUE,
            Rect {
                x: 40,
                y: 75,
                width: 30,
                height: 40,
            },
        ),
    ] {
        let command = paint
            .commands()
            .iter()
            .find(|cmd| cmd.node == id(&doc, name) && cmd.kind == DrawKind::Fill(color))
            .unwrap();
        assert_eq!(command.rect, expected);
        let rounded = paint.rounded_background(command).unwrap();
        assert_eq!(rounded.rect, expected);
        assert_eq!(
            rounded.shape,
            Radii::parse("50%")
                .unwrap()
                .resolve(expected.width, expected.height)
                .unwrap()
        );
    }

    // Existing grid geometry fixture: auto-height cells are stretched to
    // the final natural row height and later cells moved across both axes.
    let (doc, paint) = render(
        "<style>body{margin:0}#g{display:grid;width:300px;grid-template-columns:60px 25% 1fr;gap:10px}#g>div{background:#abc;border-radius:50%}#b{height:40px}#c{height:30px}#e{height:25px}#after{height:20px;background:#123}</style><div id=g><div id=a>A</div><div id=b>B</div><div id=c>C</div><div id=d>D</div><div id=e>E</div></div><div id=after>After</div>",
        360,
        640,
    );
    for (name, expected) in [
        (
            "a",
            Rect {
                x: 0,
                y: 0,
                width: 60,
                height: 40,
            },
        ),
        (
            "d",
            Rect {
                x: 0,
                y: 50,
                width: 60,
                height: 25,
            },
        ),
        (
            "e",
            Rect {
                x: 70,
                y: 50,
                width: 75,
                height: 25,
            },
        ),
    ] {
        let command = paint
            .commands()
            .iter()
            .find(|cmd| {
                cmd.node == id(&doc, name)
                    && cmd.kind == DrawKind::Fill(Color(170, 187, 204, 255))
            })
            .unwrap();
        assert_eq!(command.rect, expected);
        let rounded = paint.rounded_background(command).unwrap();
        assert_eq!(rounded.rect, expected);
        assert_eq!(
            rounded.shape,
            Radii::parse("50%")
                .unwrap()
                .resolve(expected.width, expected.height)
                .unwrap()
        );
    }
}
