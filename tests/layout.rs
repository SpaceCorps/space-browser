use space_browser::{
    html::{self, Document, NodeId, ScanMode},
    layout::{self, Color, DrawKind, Error, Limits, Rect, Scroll, StyleSource, Unstyled, Viewport},
};
use std::collections::BTreeMap;

fn parse(input: &str) -> Document {
    html::parse(input.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap()
}
fn vp(width: u32, height: u32) -> Viewport {
    Viewport { width, height }
}
#[derive(Default)]
struct Styles(BTreeMap<(NodeId, &'static str), String>);
impl StyleSource for Styles {
    fn value(&self, node: NodeId, property: &'static str) -> Option<&str> {
        self.0.get(&(node, property)).map(String::as_str)
    }
}
impl Styles {
    fn set(&mut self, doc: &Document, name: &str, values: &[(&'static str, &str)]) {
        let id = doc.first_element(name).unwrap();
        for (p, v) in values {
            self.0.insert((id, *p), (*v).into());
        }
    }
    fn no_body_margin(&mut self, doc: &Document) {
        self.set(
            doc,
            "body",
            &[
                ("margin-top", "0"),
                ("margin-right", "0"),
                ("margin-bottom", "0"),
                ("margin-left", "0"),
            ],
        );
    }
}
fn text_runs(out: &layout::DisplayList) -> Vec<(&str, Rect)> {
    out.commands()
        .iter()
        .filter_map(|c| match c.kind {
            DrawKind::Text { content, .. } => Some((out.text(content).unwrap(), c.rect)),
            _ => None,
        })
        .collect()
}

#[test]
fn wraps_words_and_reports_page_geometry_with_scrolling() {
    let doc = parse("<p>ab cd ef</p>");
    let out = layout::layout(&doc, &Unstyled, vp(66, 25), Limits::default()).unwrap();
    let runs = text_runs(&out);
    assert_eq!(
        runs,
        vec![
            (
                "ab cd",
                Rect {
                    x: 8,
                    y: 8,
                    width: 50,
                    height: 20
                }
            ),
            (
                "ef",
                Rect {
                    x: 8,
                    y: 28,
                    width: 20,
                    height: 20
                }
            )
        ]
    );
    assert_eq!(out.page_size(), vp(66, 56));
    assert_eq!(
        out.clamp_scroll(Scroll {
            x: u32::MAX,
            y: u32::MAX
        }),
        Scroll { x: 0, y: 31 }
    );
    let visible: Vec<_> = out.visible(Scroll { x: 0, y: 31 }).collect();
    assert_eq!(visible.len(), 1);
    assert_eq!(
        visible[0].viewport_rect,
        Rect {
            x: 8,
            y: -3,
            width: 20,
            height: 20
        }
    );
    assert_eq!(
        visible[0].clip,
        Rect {
            x: 8,
            y: 0,
            width: 20,
            height: 17
        }
    );
}
#[test]
fn block_margins_padding_border_and_background_geometry() {
    let doc = parse("<div>x</div>");
    let mut styles = Styles::default();
    styles.no_body_margin(&doc);
    styles.set(
        &doc,
        "div",
        &[
            ("width", "40px"),
            ("padding-left", "3px"),
            ("padding-right", "2px"),
            ("padding-top", "4px"),
            ("padding-bottom", "5px"),
            ("margin-left", "7px"),
            ("margin-top", "6px"),
            ("margin-bottom", "8px"),
            ("background-color", "#abc"),
            ("border-top-style", "solid"),
            ("border-top-width", "2px"),
            ("border-top-color", "red"),
        ],
    );
    let out = layout::layout(&doc, &styles, vp(100, 20), Limits::default()).unwrap();
    assert_eq!(out.page_size(), vp(100, 45));
    assert_eq!(
        out.commands()[0].kind,
        DrawKind::Fill(Color(170, 187, 204, 255))
    );
    assert_eq!(
        out.commands()[0].rect,
        Rect {
            x: 7,
            y: 6,
            width: 45,
            height: 31
        }
    );
    assert_eq!(
        out.commands()[1].kind,
        DrawKind::Fill(Color(255, 0, 0, 255))
    );
    assert_eq!(
        out.commands()[1].rect,
        Rect {
            x: 7,
            y: 6,
            width: 45,
            height: 2
        }
    );
    assert_eq!(
        text_runs(&out),
        vec![(
            "x",
            Rect {
                x: 10,
                y: 12,
                width: 10,
                height: 20
            }
        )]
    );
}
#[test]
fn border_box_auto_margins_center_and_inline_style() {
    let doc = parse("<div><span>ab</span> cd</div>");
    let mut styles = Styles::default();
    styles.no_body_margin(&doc);
    styles.set(
        &doc,
        "div",
        &[
            ("width", "50px"),
            ("box-sizing", "border-box"),
            ("padding-left", "5px"),
            ("padding-right", "5px"),
            ("margin-left", "auto"),
            ("margin-right", "auto"),
            ("background-color", "white"),
            ("text-align", "center"),
        ],
    );
    styles.set(
        &doc,
        "span",
        &[
            ("color", "#123456"),
            ("font-size", "10px"),
            ("line-height", "12px"),
        ],
    );
    let out = layout::layout(&doc, &styles, vp(100, 100), Limits::default()).unwrap();
    assert_eq!(
        out.commands()[0].rect,
        Rect {
            x: 25,
            y: 0,
            width: 50,
            height: 40
        }
    );
    let runs = text_runs(&out);
    assert_eq!(
        runs[0],
        (
            "ab",
            Rect {
                x: 44,
                y: 0,
                width: 12,
                height: 12
            }
        )
    );
    assert_eq!(
        runs[1],
        (
            "cd",
            Rect {
                x: 40,
                y: 20,
                width: 20,
                height: 20
            }
        )
    );
    let DrawKind::Text { color, .. } = out.commands()[1].kind else {
        panic!("expected text")
    };
    assert_eq!(color, Color(18, 52, 86, 255));
}
#[test]
fn hidden_elements_and_non_rendered_script_do_not_paint() {
    let doc = parse(
        "<head><style>body{}</style><title>ignore</title></head><div>hidden</div><p>visible<span hidden>no</span></p><script>bad</script><img src='http://invalid.example/a' alt='local'>",
    );
    let mut styles = Styles::default();
    styles.set(&doc, "div", &[("display", "none")]);
    let out = layout::layout(&doc, &styles, vp(200, 100), Limits::default()).unwrap();
    assert_eq!(
        text_runs(&out).iter().map(|(t, _)| *t).collect::<Vec<_>>(),
        vec!["visible"]
    );
    let image = out
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::ImagePlaceholder { .. }))
        .unwrap();
    let DrawKind::ImagePlaceholder { alt, .. } = image.kind else {
        unreachable!()
    };
    assert_eq!(out.text(alt), Some("local"));
}
#[test]
fn raster_mapping_metadata_follows_cascade_without_changing_layout() {
    use space_browser::image_fit::{Fit, Position};
    let markup = concat!(
        "<style>body{object-fit:contain;object-position:top left}",
        "img.cover{object-fit:cover;object-position:30% 45%}",
        "img.cover{object-fit:unknown;object-position:1px 2px}",
        "img.inherit{object-fit:inherit;object-position:inherit}",
        "img.var{--fit:cover;object-fit:var(--fit);object-position:var(--missing,center 25%)}",
        "img.invalid{object-fit:cover;object-fit:var(--missing);object-position:var(--missing)}",
        "img.hidden{display:none}</style>",
        "<img width=40 height=25 alt='default'>",
        "<img class=cover width=40 height=25 alt='cover'>",
        "<img class=inherit width=40 height=25 alt='inherit'>",
        "<img class=var width=40 height=25 alt='var'>",
        "<img class=invalid width=40 height=25 alt='invalid'>",
        "<img class=hidden width=40 height=25 alt='hidden'>",
    );
    let doc = parse(markup);
    let styles =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout(&doc, &styles, vp(220, 100), Limits::default()).unwrap();
    let found = out
        .commands()
        .iter()
        .filter_map(|command| {
            if let DrawKind::ImagePlaceholder {
                alt,
                fit,
                position,
                clip_proven,
            } = command.kind
            {
                Some((
                    out.text(alt).unwrap(),
                    fit,
                    position,
                    command.rect,
                    clip_proven,
                ))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(found.len(), 5);
    for ((name, fit, position, rect, clip_proven), (expected_name, expected_fit, expected_position)) in
        found.iter().zip([
            ("default", Fit::Fill, "50% 50%"),
            ("cover", Fit::Cover, "30% 45%"),
            ("inherit", Fit::Contain, "top left"),
            ("var", Fit::Cover, "center 25%"),
            ("invalid", Fit::Fill, "50% 50%"),
        ])
    {
        assert_eq!(
            (*name, *fit, *position),
            (expected_name, expected_fit, Position::parse(expected_position).unwrap())
        );
        assert_eq!((rect.width, rect.height, *clip_proven), (40, 25, true));
    }
    // Same geometry as the same authored dimensions and visibility without
    // object mapping declarations. Neither mapping grants a real resource.
    let control = parse(concat!(
        "<style>img.hidden{display:none}</style>",
        "<img width=40 height=25 alt='default'>",
        "<img class=cover width=40 height=25 alt='cover'>",
        "<img class=inherit width=40 height=25 alt='inherit'>",
        "<img class=var width=40 height=25 alt='var'>",
        "<img class=invalid width=40 height=25 alt='invalid'>",
        "<img class=hidden width=40 height=25 alt='hidden'>",
    ));
    let control_styles =
        space_browser::css::compute(&control, &[], space_browser::css::Limits::default()).unwrap();
    let control_out =
        layout::layout(&control, &control_styles, vp(220, 100), Limits::default()).unwrap();
    let control_boxes = control_out
        .commands()
        .iter()
        .filter_map(|command| {
            if let DrawKind::ImagePlaceholder { clip_proven, .. } = command.kind {
                Some((command.rect, clip_proven))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        found
            .iter()
            .map(|(_, _, _, rect, clip)| (*rect, *clip))
            .collect::<Vec<_>>(),
        control_boxes
    );

    // Each box center must still hit the same actual placeholder in both
    // display lists, independent of the mapping metadata.
    for (name, _, _, rect, _) in &found {
        let x = rect.x + rect.width as i32 / 2;
        let y = rect.y + rect.height as i32 / 2;
        for page in [&out, &control_out] {
            let hit = page.hit_test(Scroll::default(), x, y).unwrap();
            let DrawKind::ImagePlaceholder { alt, .. } = hit.command.kind else {
                panic!("image center did not hit an image placeholder");
            };
            assert_eq!(hit.command.rect, *rect);
            assert_eq!(page.text(alt), Some(*name));
        }
    }
}

#[test]
fn rounded_solid_metadata_is_final_bounded_and_leaves_existing_paint_unchanged() {
    use space_browser::rounded_geometry::Radii;
    // Captured homepage selector/deferred-value pattern; the variable's px
    // value below is an authored fixture, not an asserted live-site value.
    let base = concat!(
        "html{background:#ffffff}body{margin:0}",
        "code{display:inline-block;background:#112233;padding:4px}",
        ".card,.bordered,.clip,.positioned,.gradient,.unsupported,.bad,.missing{display:block;width:100px;height:20px}",
        ".card{height:40px;background:#224466}",
        ".bordered{background:#334455;border:1px solid red}",
        ".clip{background:#445566;overflow:hidden}",
        ".positioned{background:#556677;position:relative}",
        ".gradient{background-color:#667788;background-image:linear-gradient(90deg,#ff0000 0%,#0000ff 100%)}",
        ".unsupported{background:#778899}",
        ".bad{background:#8899aa}",
        ".missing{background:#99aabb}",
        ".hidden{display:none;background:#aabbcc}",
    );
    let radius = concat!(
        ":root{--radius-selectors:8px;border-radius:20px}",
        ":not(pre)>code{border-radius:var(--radius-selectors)}",
        ".card{border-radius:80px}",
        ".bordered,.clip,.positioned,.gradient,.hidden{border-radius:5px}",
        ".unsupported{border-radius:1rem}",
        ".bad{border-radius:10px;border-radius:calc(2px)}",
        ".missing{border-radius:10px;border-radius:var(--missing)}",
    );
    let body = concat!(
        "<div><code>chip</code></div><pre><code>excluded</code></pre>",
        "<div class=card>card</div><div class=bordered>border</div>",
        "<div class=clip>clip</div><div class=positioned>positioned</div>",
        "<div class=gradient>gradient</div><div class=unsupported>rem</div>",
        "<div class=bad>earlier valid</div><div class=missing>reset</div>",
        "<div class=hidden>hidden</div>",
    );
    let doc = parse(&format!("<style>{base}{radius}</style>{body}"));
    let control = parse(&format!("<style>{base}</style>{body}"));
    let styles =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let control_styles =
        space_browser::css::compute(&control, &[], space_browser::css::Limits::default()).unwrap();
    let viewport = vp(411, 587);
    let out = layout::layout(&doc, &styles, viewport, Limits::default()).unwrap();
    let plain = layout::layout(&control, &control_styles, viewport, Limits::default()).unwrap();
    assert_eq!(out.commands(), plain.commands());
    assert_eq!(out.page_size(), plain.page_size());
    let found = out
        .commands()
        .iter()
        .filter_map(|command| out.rounded_background(command))
        .collect::<Vec<_>>();
    assert_eq!(found.len(), 3);
    for (item, (color, radius)) in found.iter().zip([
        (Color(17, 34, 51, 255), "8px"),
        (Color(34, 68, 102, 255), "80px"),
        (Color(136, 153, 170, 255), "10px"),
    ]) {
        assert_eq!(item.color, color);
        assert_eq!(
            item.shape,
            Radii::parse(radius)
                .unwrap()
                .resolve(item.rect.width, item.rect.height)
                .unwrap()
        );
        let actual = DrawKind::Fill(item.color);
        let mut wrong = layout::DrawCommand {
            node: item.owner,
            rect: item.rect,
            kind: actual,
        };
        assert_eq!(out.rounded_background(&wrong), Some(*item));
        wrong.rect.x += 1;
        assert!(out.rounded_background(&wrong).is_none());
        for (x, y) in [
            (item.rect.x, item.rect.y),
            (
                item.rect.x + item.rect.width as i32 / 2,
                item.rect.y + item.rect.height as i32 / 2,
            ),
        ] {
            assert_eq!(
                out.hit_test(Scroll::default(), x, y).map(|v| *v.command),
                plain.hit_test(Scroll::default(), x, y).map(|v| *v.command)
            );
        }
    }
    assert!(out.stats().retained_bytes > plain.stats().retained_bytes);

    // Optional metadata cannot consume the existing baseline output budget.
    let limits = Limits {
        max_retained_bytes: plain.stats().retained_bytes,
        ..Limits::default()
    };
    let bounded = layout::layout(&doc, &styles, viewport, limits).unwrap();
    assert_eq!(bounded.commands(), plain.commands());
    assert!(
        bounded
            .commands()
            .iter()
            .all(|command| bounded.rounded_background(command).is_none())
    );
}

#[test]
fn rounded_background_metadata_has_a_hard_candidate_cap() {
    let html = format!(
        "<style>div{{background:#123456;border-radius:1px;width:4px;height:4px}}</style>{}",
        "<div></div>".repeat(270)
    );
    let doc = parse(&html);
    let styles =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout(&doc, &styles, vp(411, 587), Limits::default()).unwrap();
    assert_eq!(
        out.commands()
            .iter()
            .filter(|command| matches!(command.kind, DrawKind::Fill(Color(18, 52, 86, 255))))
            .count(),
        270
    );
    assert_eq!(
        out.commands()
            .iter()
            .filter(|command| out.rounded_background(command).is_some())
            .count(),
        256
    );
}

#[test]
fn inline_spaces_collapse_across_distinct_text_nodes() {
    let doc = parse("<p>a   <span> b </span> c</p>");
    let out = layout::layout(&doc, &Unstyled, vp(200, 100), Limits::default()).unwrap();
    let runs = text_runs(&out);
    assert_eq!(runs.iter().map(|(t, _)| *t).collect::<String>(), "a b c");
    let width: u32 = runs.iter().map(|(_, r)| r.width).sum();
    assert_eq!(width, 50);
}
#[test]
fn preformatted_newlines_tabs_and_unicode_word_chunks() {
    let doc = parse("<pre>a\tb\nc</pre><p>å漢🙂</p>");
    let mut styles = Styles::default();
    styles.no_body_margin(&doc);
    styles.set(&doc, "p", &[("width", "25px")]);
    let out = layout::layout(&doc, &styles, vp(80, 100), Limits::default()).unwrap();
    let runs = text_runs(&out);
    assert_eq!(runs[0].0, "a   b");
    assert_eq!(runs[1].0, "c");
    assert_eq!(runs[2].0, "å漢");
    assert_eq!(runs[3].0, "🙂");
    assert_eq!(runs[3].1.y, runs[2].1.y + 20);
}
#[test]
fn image_dimensions_and_svg_escaping_without_urls() {
    let doc = parse(
        "<p>&lt;script&gt;&amp;</p><img width='40' height='25' alt='&lt;label&gt;' src='https://invalid.example/image.png'>",
    );
    let out = layout::layout(&doc, &Unstyled, vp(220, 100), Limits::default()).unwrap();
    let image = out
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::ImagePlaceholder { .. }))
        .unwrap();
    assert_eq!((image.rect.width, image.rect.height), (40, 25));
    let mut svg = Vec::new();
    out.write_svg(&mut svg, Scroll::default()).unwrap();
    let svg = String::from_utf8(svg).unwrap();
    assert!(svg.contains("&lt;script&gt;&amp;"));
    assert!(svg.contains("&lt;label&gt;"));
    assert!(!svg.contains("invalid.example"));
    assert!(!svg.contains("<script>"));
}
#[test]
fn bounded_geometry_and_output_memory_fail_closed() {
    let doc = parse("<p>abcde</p><p>abcde</p><p>abcde</p>");
    let limits = Limits {
        max_text_bytes: 4,
        ..Limits::default()
    };
    assert!(matches!(
        layout::layout(&doc, &Unstyled, vp(100, 100), limits),
        Err(Error::Limit("text bytes"))
    ));
    let limits = Limits {
        max_draw_items: 1,
        ..Limits::default()
    };
    assert!(matches!(
        layout::layout(&doc, &Unstyled, vp(100, 100), limits),
        Err(Error::Limit("draw items"))
    ));
    let limits = Limits {
        max_retained_bytes: std::mem::size_of::<layout::DrawCommand>(),
        ..Limits::default()
    };
    assert!(matches!(
        layout::layout(&doc, &Unstyled, vp(100, 100), limits),
        Err(Error::Limit("retained bytes"))
    ));
    let limits = Limits {
        max_extent: 32,
        ..Limits::default()
    };
    assert!(matches!(
        layout::layout(&doc, &Unstyled, vp(20, 20), limits),
        Err(Error::Limit("page extent"))
    ));
    let limits = Limits {
        max_nodes: 2,
        ..Limits::default()
    };
    assert!(matches!(
        layout::layout(&doc, &Unstyled, vp(100, 100), limits),
        Err(Error::Limit("DOM nodes"))
    ));
    assert!(matches!(
        layout::layout(&doc, &Unstyled, vp(0, 100), Limits::default()),
        Err(Error::InvalidViewport)
    ));
}
#[test]
fn malformed_markup_and_deep_tree_are_bounded() {
    let doc = parse("<div><p><span>hello</div><bogus title='unfinished'><img><p>tail");
    assert!(doc.validate_links());
    let out = layout::layout(&doc, &Unstyled, vp(160, 60), Limits::default()).unwrap();
    assert!(out.stats().draw_items > 0);
    let doc = parse(&format!("{}x{}", "<div>".repeat(60), "</div>".repeat(60)));
    let limits = Limits {
        max_depth: 32,
        ..Limits::default()
    };
    assert!(matches!(
        layout::layout(&doc, &Unstyled, vp(100, 100), limits),
        Err(Error::Limit("layout depth"))
    ));
}
#[test]
fn deterministic_retained_memory_and_compact_text_runs() {
    let input = format!(
        "<section>{}</section>",
        "<p>One two three four five.</p>".repeat(100)
    );
    let doc = parse(&input);
    let a = layout::layout(&doc, &Unstyled, vp(320, 200), Limits::default()).unwrap();
    let b = layout::layout(&doc, &Unstyled, vp(320, 200), Limits::default()).unwrap();
    assert_eq!(a.page_size(), b.page_size());
    assert_eq!(a.commands(), b.commands());
    assert_eq!(a.stats(), b.stats());
    assert_eq!(a.stats().draw_items, 100);
    assert!(a.stats().retained_bytes < 32 * 1024);
    assert_eq!(a.stats().text_bytes, "One two three four five.".len() * 100);
}

#[test]
fn horizontal_overflow_scrolls_and_clips_without_geometry_rebuild() {
    let doc = parse("<div>x</div>");
    let mut styles = Styles::default();
    styles.no_body_margin(&doc);
    styles.set(
        &doc,
        "div",
        &[("width", "150px"), ("background-color", "#abc")],
    );
    let out = layout::layout(&doc, &styles, vp(80, 30), Limits::default()).unwrap();
    assert_eq!(out.page_size(), vp(150, 30));
    let visible: Vec<_> = out.visible(Scroll { x: u32::MAX, y: 0 }).collect();
    assert_eq!(visible.len(), 1);
    assert_eq!(
        visible[0].viewport_rect,
        Rect {
            x: -70,
            y: 0,
            width: 150,
            height: 20
        }
    );
    assert_eq!(
        visible[0].clip,
        Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 20
        }
    );
}
#[test]
fn visibility_hidden_keeps_flow_and_zero_font_does_not_draw() {
    let doc = parse("<div>hidden</div><p>visible</p><span>zero</span>");
    let mut styles = Styles::default();
    styles.no_body_margin(&doc);
    styles.set(&doc, "div", &[("visibility", "hidden")]);
    styles.set(&doc, "span", &[("font-size", "0px")]);
    let out = layout::layout(&doc, &styles, vp(180, 100), Limits::default()).unwrap();
    assert_eq!(
        text_runs(&out),
        vec![(
            "visible",
            Rect {
                x: 0,
                y: 20,
                width: 70,
                height: 20
            }
        )]
    );
}
#[test]
fn short_malformed_byte_fixtures_are_deterministic_or_refused() {
    let mut random = 1234567u32;
    for _ in 0..96 {
        let mut bytes = Vec::new();
        for _ in 0..128 {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            bytes.push((random >> 24) as u8);
        }
        if let Ok(doc) = html::parse(&bytes, html::Limits::default(), ScanMode::Scalar) {
            let limits = Limits {
                max_extent: 3000,
                max_draw_items: 512,
                max_text_bytes: 2048,
                ..Limits::default()
            };
            let a = layout::layout(&doc, &Unstyled, vp(100, 50), limits);
            let b = layout::layout(&doc, &Unstyled, vp(100, 50), limits);
            match (a, b) {
                (Ok(a), Ok(b)) => {
                    assert_eq!(a.commands(), b.commands());
                    assert_eq!(a.page_size(), b.page_size());
                    assert_eq!(a.stats(), b.stats());
                }
                (Err(a), Err(b)) => assert_eq!(a, b),
                _ => panic!("non-deterministic result"),
            }
        }
    }
}

#[test]
fn actual_author_css_cascade_drives_layout_color_box_and_hidden_content() {
    let doc = parse(
        "<style>body{margin:0}.box{margin:5px;padding:4px;width:40px;border:2px solid #123;background:#abc}span{color:red;font-size:10px}.hide{display:none}</style><div class='box'><span>ab</span><p class='hide'>never</p></div>",
    );
    let styles =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout(&doc, &styles, vp(100, 20), Limits::default()).unwrap();
    assert_eq!(out.page_size(), vp(100, 42));
    assert_eq!(
        out.commands()[0].kind,
        DrawKind::Fill(Color(170, 187, 204, 255))
    );
    assert_eq!(
        out.commands()[0].rect,
        Rect {
            x: 5,
            y: 5,
            width: 52,
            height: 32
        }
    );
    assert_eq!(
        out.commands()[1].kind,
        DrawKind::Fill(Color(17, 34, 51, 255))
    );
    assert_eq!(
        out.commands()[1].rect,
        Rect {
            x: 5,
            y: 5,
            width: 52,
            height: 2
        }
    );
    let runs = text_runs(&out);
    assert_eq!(
        runs,
        vec![(
            "ab",
            Rect {
                x: 11,
                y: 11,
                width: 12,
                height: 13
            }
        )]
    );
    let text = out
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::Text { .. }))
        .unwrap();
    let DrawKind::Text { color, font_px, .. } = text.kind else {
        unreachable!()
    };
    assert_eq!((color, font_px), (Color(255, 0, 0, 255), 10));
}

#[test]
fn paint_hit_test_respects_topmost_commands_and_scroll_clip() {
    let doc = parse("<p>ab cd ef</p>");
    let out = layout::layout(&doc, &Unstyled, vp(66, 25), Limits::default()).unwrap();
    let top = out.hit_test(Scroll::default(), 9, 9).unwrap();
    let DrawKind::Text { content, .. } = top.command.kind else {
        unreachable!()
    };
    assert_eq!(out.text(content), Some("ab cd"));
    let bottom = out.hit_test(Scroll { x: 0, y: 31 }, 9, 2).unwrap();
    let DrawKind::Text { content, .. } = bottom.command.kind else {
        unreachable!()
    };
    assert_eq!(out.text(content), Some("ef"));
    assert!(out.hit_test(Scroll::default(), -1, 0).is_none());
    assert!(out.hit_test(Scroll::default(), 0, 25).is_none());
    assert!(out.hit_test(Scroll::default(), 0, 0).is_none());
}

#[test]
fn closed_details_only_paints_first_direct_summary_and_no_hidden_links() {
    let doc = parse(
        "<details><div><summary>Nested forbidden</summary><a href='/private'>Hidden nested link</a></div><summary>First summary</summary><summary>Second forbidden</summary><p>Hidden body</p><a href='/private'>Hidden route</a></details><p>After</p>",
    );
    let styles =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    for source in [&Unstyled as &dyn StyleSource, &styles as &dyn StyleSource] {
        let out = layout::layout(&doc, source, vp(411, 587), Limits::default()).unwrap();
        let text = text_runs(&out)
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.contains("First summary") && text.contains("After"));
        for hidden in [
            "Nested forbidden",
            "Hidden nested link",
            "Second forbidden",
            "Hidden body",
            "Hidden route",
        ] {
            assert!(!text.contains(hidden), "{hidden}: {text}");
        }
        assert!(out.stats().visited_nodes >= 5); // scan before the first direct summary is charged
    }
}

#[test]
fn details_open_presence_and_missing_summary_have_visible_static_behavior() {
    for open in ["open", "open='false'", "open=''"] {
        let d = parse(&format!(
            "<details {open}><summary>Label</summary><p>Visible body</p></details>"
        ));
        let s =
            space_browser::css::compute(&d, &[], space_browser::css::Limits::default()).unwrap();
        let out = layout::layout(&d, &s, vp(411, 587), Limits::default()).unwrap();
        let text = text_runs(&out)
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            text.contains("Label") && text.contains("Visible body"),
            "{open}"
        );
    }
    for display in ["block", "flex", "grid", "contents"] {
        let d = parse(&format!(
            "<details style='display:{display};grid-template-columns:1fr 1fr'><div><summary>Nested summary</summary></div><p>Hidden content</p></details><p>After</p>"
        ));
        let s =
            space_browser::css::compute(&d, &[], space_browser::css::Limits::default()).unwrap();
        let out = layout::layout(&d, &s, vp(411, 587), Limits::default()).unwrap();
        let text = text_runs(&out)
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            text.contains("Details") && text.contains("After"),
            "{display}: {text}"
        );
        assert!(
            !text.contains("Hidden content") && !text.contains("Nested summary"),
            "{display}"
        );
    }
    let d = parse(
        "<details><summary style='display:none'>Hidden first</summary><summary>Second forbidden</summary><p>Hidden body</p></details><p>After</p>",
    );
    let s = space_browser::css::compute(&d, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout(&d, &s, vp(411, 587), Limits::default()).unwrap();
    assert_eq!(
        text_runs(&out)
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join(" "),
        "After"
    );
}

fn styled_layout(input: &str) -> (Document, layout::DisplayList) {
    let doc = parse(input);
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout(&doc, &style, vp(411, 587), Limits::default()).unwrap();
    (doc, out)
}

#[test]
fn absolute_padding_box_stretch_and_normal_height() {
    let (_, out) = styled_layout(
        "<body style='margin:0'><div style='position:relative;width:100px;padding:10px;border:2px solid black;background:#fff;isolation:isolate'><canvas style='position:absolute;inset:0;z-index:-1;background:red'></canvas><div style='height:20px;background:green'></div><div style='position:absolute;right:5px;bottom:6px;width:10px;height:7px;background:blue'></div></div><div style='height:10px;background:yellow'></div>",
    );
    let fill = |color| {
        out.commands()
            .iter()
            .find(|c| matches!(c.kind,DrawKind::Fill(v) if v==color))
            .unwrap()
            .rect
    };
    assert_eq!(
        fill(Color(255, 0, 0, 255)),
        Rect {
            x: 2,
            y: 2,
            width: 120,
            height: 40
        }
    );
    assert_eq!(
        fill(Color(0, 128, 0, 255)),
        Rect {
            x: 12,
            y: 12,
            width: 100,
            height: 20
        }
    );
    assert_eq!(
        fill(Color(0, 0, 255, 255)),
        Rect {
            x: 107,
            y: 29,
            width: 10,
            height: 7
        }
    );
    assert_eq!(fill(Color(255, 255, 0, 255)).y, 44);
    assert_eq!(out.stats().positioned_boxes, 2);
    assert_eq!(out.stats().unsupported_positioning, 0);
}

#[test]
fn absolute_stacking_keeps_negative_behind_and_topmost_link_order() {
    let (doc, out) = styled_layout(
        "<body style='margin:0'><div style='position:relative;isolation:isolate;width:100px;background:white'><a href='local:back' style='position:absolute;inset:0;z-index:-1;background:red'>Back</a><a href='local:flow' style='display:block;height:30px;background:green'>Flow</a><a href='local:first' style='position:absolute;left:0;top:0;width:50px;height:25px;z-index:2;background:blue'>First</a><a href='local:last' style='position:absolute;left:0;top:0;width:50px;height:25px;z-index:2;background:yellow'>Last</a></div>",
    );
    let hit = out.hit_test(Scroll::default(), 5, 5).unwrap().command.node;
    let route = |mut node| loop {
        let n = doc.node(node).unwrap();
        if let html::NodeKind::Element { attributes, .. } = &n.kind
            && let Some(a) = attributes.iter().find(|a| a.name == "href")
        {
            break a.value.as_str();
        }
        node = n.parent.unwrap();
    };
    assert_eq!(route(hit), "local:last");
    assert_eq!(
        route(
            out.hit_test(Scroll::default(), 80, 20)
                .unwrap()
                .command
                .node
        ),
        "local:flow"
    );
    let fs: Vec<_> = out
        .commands()
        .iter()
        .filter_map(|c| {
            if let DrawKind::Fill(v) = c.kind {
                Some(v)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        fs,
        vec![
            Color::WHITE,
            Color(255, 0, 0, 255),
            Color(0, 128, 0, 255),
            Color(0, 0, 255, 255),
            Color(255, 255, 0, 255)
        ]
    );
}

#[test]
fn absolute_unsupported_marks_partial_and_clipping_fails_closed() {
    let (_, out) = styled_layout(
        "<body><div style='position:relative'><span style='position:fixed;left:0;top:0'>Fixed</span><div><span style='position:absolute;left:0;top:0;width:20px;height:20px'>Nested</span></div><div style='position:absolute;left:0;top:0;width:20px;height:20px;margin:10%'>Margin</div></div>",
    );
    assert_eq!(out.stats().positioned_boxes, 0);
    assert_eq!(out.stats().unsupported_positioning, 3);
    let doc = parse(
        "<div style='position:relative;overflow-x:hidden;width:40px;height:40px'><div style='position:absolute;left:35px;top:0;width:20px;height:20px;background:red'></div></div>",
    );
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    assert!(matches!(
        layout::layout(&doc, &style, vp(411, 587), Limits::default()),
        Err(Error::Limit("absolute clipping unsupported"))
    ));
}

#[test]
fn absolute_positioned_count_is_bounded_even_without_draws() {
    let mut html = "<div style='position:relative'>".to_string();
    for _ in 0..129 {
        html.push_str("<div style='position:absolute;inset:0'></div>");
    }
    html.push_str("</div>");
    let doc = parse(&html);
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    assert!(matches!(
        layout::layout(&doc, &style, vp(411, 587), Limits::default()),
        Err(Error::Limit("positioned boxes"))
    ));
}

#[test]
fn absolute_own_overflow_clip_does_not_claim_unclipped_content() {
    let doc = parse(
        "<div style='position:relative;height:100px'><div style='position:absolute;left:0;top:0;width:10px;height:10px;overflow-x:hidden;background:blue'><div style='width:30px;height:4px;background:red'></div></div></div>",
    );
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    assert!(matches!(
        layout::layout(&doc, &style, vp(411, 587), Limits::default()),
        Err(Error::Limit("absolute clipping unsupported"))
    ));
}

#[test]
fn absolute_nested_direct_layers_and_relative_sticky_receipt() {
    let (_, out) = styled_layout(
        "<body style='margin:0'><div style='position:relative;width:100px;height:100px'><div style='position:absolute;left:10px;top:20px;width:50px;height:40px;padding:2px;background:red'><div style='position:absolute;right:3px;bottom:4px;width:5px;height:6px;background:blue'></div></div></div><div style='position:sticky;top:0'>Sticky</div><span style='position:relative;left:10px'>Shift</span>",
    );
    let blue = out
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::Fill(Color(0, 0, 255, 255))))
        .unwrap();
    assert_eq!(
        blue.rect,
        Rect {
            x: 56,
            y: 54,
            width: 5,
            height: 6
        }
    );
    assert_eq!(out.stats().positioned_boxes, 2);
    assert_eq!(out.stats().unsupported_positioning, 2);
}

#[test]
fn inline_block_actual_padding_background_and_link_hit() {
    let (doc, out) = styled_layout(
        "<body style='margin:0'>A <a href='local:guide' style='display:inline-block;margin:2px;padding:4px 6px;border:2px solid blue;background:yellow'>Go</a> B</body>",
    );
    let fill = out
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::Fill(Color(255, 255, 0, 255))))
        .unwrap();
    assert_eq!(
        fill.rect,
        Rect {
            x: 22,
            y: 2,
            width: 36,
            height: 32
        }
    );
    let go = text_runs(&out)
        .into_iter()
        .find(|(t, _)| *t == "Go")
        .unwrap()
        .1;
    assert_eq!(
        go,
        Rect {
            x: 30,
            y: 8,
            width: 20,
            height: 20
        }
    );
    let hit = out.hit_test(Scroll::default(), 25, 5).unwrap();
    assert_eq!(hit.command.node, fill.node);
    assert!(
        matches!(&doc.node(fill.node).unwrap().kind,html::NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="href"&&a.value=="local:guide"))
    );
    assert_eq!(out.stats().inline_boxes, 1);
    assert_eq!(out.stats().unsupported_inline_boxes, 0);
}

#[test]
fn inline_flex_actual_text_center_and_inert_svg_blank_geometry() {
    let (_, out) = styled_layout(
        "<body style='margin:0'><a href='local:guide' style='display:inline-flex;box-sizing:border-box;min-width:80px;min-height:40px;padding:4px;gap:8px;align-items:center;justify-content:center;background:green;color:white'>Go <svg aria-hidden='true' width='16' height='16'><path d='M1 1L4 4'/></svg></a></body>",
    );
    let green = out
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::Fill(Color(0, 128, 0, 255))))
        .unwrap();
    assert_eq!(
        green.rect,
        Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 40
        }
    );
    let go = text_runs(&out)
        .into_iter()
        .find(|(t, _)| *t == "Go")
        .unwrap()
        .1;
    assert_eq!(
        go,
        Rect {
            x: 18,
            y: 10,
            width: 20,
            height: 20
        }
    );
    assert_eq!(
        out.commands().len(),
        2,
        "only real solid paint and actual text; no fake SVG"
    );
    assert_eq!(out.stats().inline_boxes, 1);
    assert_eq!(out.stats().unsupported_inline_boxes, 1);
}

#[test]
fn inline_atomic_boxes_wrap_or_preserve_nowrap_and_complex_fallback() {
    for (white_space, expected_y) in [("normal", 20), ("nowrap", 0)] {
        let doc = parse(&format!(
            "<body style='margin:0;white-space:{white_space}'><span style='display:inline-block;width:40px;background:red'>One</span><span style='display:inline-block;width:40px;background:blue'>Two</span></body>"
        ));
        let style =
            space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
        let out = layout::layout(&doc, &style, vp(70, 50), Limits::default()).unwrap();
        let blue = out
            .commands()
            .iter()
            .find(|c| matches!(c.kind, DrawKind::Fill(Color(0, 0, 255, 255))))
            .unwrap();
        assert_eq!(blue.rect.y, expected_y);
    }
    let (_, out) = styled_layout(
        "<span style='display:inline-flex;background:red'>One<b>Two</b></span><span style='display:inline-flex;background:red'>Text<svg aria-hidden='true' width='16' height='16'><text>Actual</text></svg></span>",
    );
    assert_eq!(out.stats().inline_boxes, 0);
    assert_eq!(out.stats().unsupported_inline_boxes, 2);
    assert!(
        !out.commands()
            .iter()
            .any(|c| matches!(c.kind, DrawKind::Fill(Color(255, 0, 0, 255))))
    );
    assert!(
        text_runs(&out).iter().any(|(t, _)| t.contains("Actual")),
        "unsupported complex child remains actual normal-flow fallback"
    );
}

#[test]
fn inline_atomic_count_and_preflight_are_bounded() {
    struct Many<'a>(&'a Document);
    impl StyleSource for Many<'_> {
        fn value(&self, node: NodeId, property: &'static str) -> Option<&str> {
            (property=="display"&&matches!(&self.0.node(node)?.kind,html::NodeKind::Element{name,..} if name=="span")).then_some("inline-block")
        }
    }
    let html = "<span>x</span>".repeat(4097);
    let doc = parse(&html);
    assert!(matches!(
        layout::layout(&doc, &Many(&doc), vp(411, 587), Limits::default()),
        Err(Error::Limit("inline boxes"))
    ));
    // A wide, nonpainting SVG child list cannot consume unbounded speculative work.
    let doc = parse(&format!(
        "<a style='display:inline-flex'>Text<svg aria-hidden='true' width='16' height='16'>{}</svg></a>",
        "<path/>".repeat(30)
    ));
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout(&doc, &style, vp(411, 587), Limits::default()).unwrap();
    assert_eq!(out.stats().inline_boxes, 0);
    assert_eq!(out.stats().unsupported_inline_boxes, 1);
}

#[test]
fn authored_image_width_constraint_preserves_real_ratio() {
    let (_, out) = styled_layout(
        "<body style='margin:0'><img width='1180' height='760' style='display:block;width:100%;max-width:320px;height:auto' src='/same-origin.webp' alt='Original ratio'><p style='margin:0'>After</p>",
    );
    let image = out
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::ImagePlaceholder { .. }))
        .unwrap();
    assert_eq!(
        image.rect,
        Rect {
            x: 0,
            y: 0,
            width: 320,
            height: 206
        }
    );
    assert_eq!(
        text_runs(&out)
            .into_iter()
            .find(|(t, _)| *t == "After")
            .unwrap()
            .1
            .y,
        206
    );
}

#[test]
fn explicit_image_aspect_ratio_padding_free_subset_and_fixed_dimensions() {
    let (_, out) = styled_layout(
        "<body style='margin:0'><img style='display:block;width:100%;max-width:320px;height:auto;aspect-ratio:16/10;aspect-ratio:0/5' width='1180' height='760' alt='Preferred'><img style='display:block;width:100px;height:60px;aspect-ratio:2/1' width='1180' height='760' alt='Explicit'><img style='display:block;height:50px;width:auto;aspect-ratio:2/1' alt='Width'><img style='display:block;max-width:100px' width='300' height='150' alt='Clamped'></body>",
    );
    let rects: Vec<_> = out
        .commands()
        .iter()
        .filter_map(|c| {
            if let DrawKind::ImagePlaceholder { .. } = c.kind {
                Some(c.rect)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        rects
            .iter()
            .map(|r| (r.width, r.height))
            .collect::<Vec<_>>(),
        vec![(320, 200), (100, 60), (100, 50), (100, 50)]
    );
}

#[test]
fn image_aspect_derived_extent_is_bounded_and_no_hidden_placeholder() {
    let doc = parse("<img style='width:100%;aspect-ratio:1/1000' alt='Extreme'>");
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    assert!(matches!(
        layout::layout(
            &doc,
            &style,
            vp(411, 587),
            Limits {
                max_extent: 32000,
                ..Limits::default()
            }
        ),
        Err(Error::Limit("image aspect extent"))
    ));
    let (_, out) = styled_layout(
        "<div hidden><img width='1180' height='760' style='width:100%;height:auto'></div><img style='display:none;width:100%' width='1180' height='760'><img width='100' height='50' style='width:0;height:auto'>",
    );
    assert!(
        !out.commands()
            .iter()
            .any(|c| matches!(c.kind, DrawKind::ImagePlaceholder { .. }))
    );
}


#[test]
fn ascii_text_transform_inherits_preserves_dom_and_protected_text() {
    let source = "<style>.eyebrow{text-transform:UPPERCASE}.lower{text-transform:var(--case,lowercase)}</style><body style='margin:0'><p class=eyebrow>SpaceCorps Technology AB · Sweden <span style='text-transform:none'>MiX</span> éå</p><p class=lower>ABC <span>DEF</span></p><p style='text-transform:uppercase;text-transform:capitalize'>Prior</p><div contenteditable style='text-transform:uppercase'>Keep <span style='text-transform:uppercase'>MiX</span></div><textarea style='text-transform:uppercase'>TyPe</textarea><a href='/MiXeD?x=ABC' style='text-transform:uppercase'>next</a></body>";
    let doc = parse(source);
    let original = doc.clone();
    let styles =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout(&doc, &styles, vp(411, 587), Limits::default()).unwrap();
    let painted = text_runs(&out)
        .iter()
        .map(|(text, _)| *text)
        .collect::<String>();
    assert!(painted.contains("SPACECORPS TECHNOLOGY AB · SWEDEN MiX éå"));
    assert!(painted.contains("abc def"));
    assert!(painted.contains("PRIOR"));
    assert!(painted.contains("Keep MiX"));
    assert!(painted.contains("TyPe"));
    assert!(painted.contains("NEXT"));
    assert_eq!(doc, original);
    let anchor = doc.first_element("a").unwrap();
    assert!(matches!(
        &doc.node(anchor).unwrap().kind,
        html::NodeKind::Element { attributes, .. }
            if attributes.iter().any(|a| a.name == "href" && a.value == "/MiXeD?x=ABC")
    ));
    let next = out
        .commands()
        .iter()
        .find(|cmd| matches!(cmd.kind, DrawKind::Text {content,..} if out.text(content)==Some("NEXT")))
        .unwrap();
    assert_eq!(doc.node(next.node).unwrap().parent, Some(anchor));
    assert_eq!(
        out.hit_test(Scroll::default(), next.rect.x, next.rect.y)
            .unwrap()
            .command
            .node,
        next.node
    );
}

#[test]
fn case_projection_measures_actual_text_in_inline_flex_and_gradient_flow() {
    struct CaseWidth;
    impl layout::TextMeasure for CaseWidth {
        fn width(&self, text: &str, _: u32) -> Result<u32, Error> {
            Ok(text
                .chars()
                .map(|c| if c.is_ascii_uppercase() { 12 } else { 4 })
                .sum())
        }
    }
    let doc = parse(
        "<body style='margin:0'><a href='/next' style='display:inline-flex;text-transform:uppercase;padding:2px;background:red'>ab</a><div style='display:flex'><span style='text-transform:uppercase;background:blue'>cd</span><span style='background:green'>ef</span></div><p style='white-space:pre-line;text-transform:uppercase'>one  two\nthree</p><p><span style='text-transform:uppercase;background:linear-gradient(100deg,#123456 0%,#57d6a0 100%);background-clip:text;color:transparent'>glow</span></p></body>",
    );
    let styles =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    let out = layout::layout_with_measurer(
        &doc,
        &styles,
        vp(411, 587),
        Limits::default(),
        &CaseWidth,
    )
    .unwrap();
    let runs = text_runs(&out);
    for (text, width) in [("AB", 24), ("CD", 24), ("ef", 8)] {
        let run = runs.iter().find(|(t, _)| *t == text).unwrap();
        assert_eq!(run.1.width, width);
    }
    for (color, width) in [
        (Color(255, 0, 0, 255), 28),
        (Color(0, 0, 255, 255), 24),
    ] {
        let fill = out
            .commands()
            .iter()
            .find(|c| c.kind == DrawKind::Fill(color))
            .unwrap();
        assert_eq!(fill.rect.width, width);
    }
    let one = runs.iter().find(|(t, _)| *t == "ONE TWO").unwrap();
    let three = runs.iter().find(|(t, _)| *t == "THREE").unwrap();
    assert!(three.1.y > one.1.y);
    assert_eq!(one.1.width, 76);
    let glow = out
        .commands()
        .iter()
        .find(|cmd| matches!(cmd.kind, DrawKind::GradientText {content,..} if out.text(content)==Some("GLOW")))
        .unwrap();
    assert_eq!(glow.rect.width, 48);
}


#[test]
fn actual_list_style_none_suppresses_directory_and_footer_grid_markers() {
    struct Width;
    impl layout::TextMeasure for Width {
        fn width(&self, text: &str, _: u32) -> Result<u32, Error> {
            Ok(text.chars().count() as u32 * 7)
        }
    }
    let source = "<style>.dir{list-style:none;margin:0;padding:0;display:grid;grid-template-columns:repeat(2,1fr)}@media(max-width:620px){.dir{grid-template-columns:1fr}}.foot ul{list-style:none;margin:0;padding:0;display:grid;gap:9px}h3{margin:0}li{margin:0}</style><body style='margin:0'><ul class=dir><li style='background:red'><h3>Tool</h3></li><li style='background:blue'><h3>Other</h3></li></ul><div class=foot><ul><li><a href='/guide'>Guide</a></li></ul></div></body>";
    // Existing markerless block-item behavior is the geometry oracle.
    let control = source
        .replace("list-style:none", "list-style:disc")
        .replace("li{margin:0}", "li{margin:0;display:block}");
    let doc = parse(source);
    let control_doc = parse(&control);
    for width in [411, 800] {
        let viewport = vp(width, 587);
        let style = |doc: &Document| {
            space_browser::css::compute_linked_with_viewport(
                doc,
                &[],
                space_browser::css::Limits::default(),
                space_browser::css::MediaViewport { width, height: 587 },
            )
            .unwrap()
        };
        let styles = style(&doc);
        let control_styles = style(&control_doc);
        for measured in [false, true] {
            let paint = |doc: &Document, style: &space_browser::css::StyleTable| {
                if measured {
                    layout::layout_with_measurer(doc, style, viewport, Limits::default(), &Width)
                } else {
                    layout::layout(doc, style, viewport, Limits::default())
                }
                .unwrap()
            };
            let out = paint(&doc, &styles);
            let expected = paint(&control_doc, &control_styles);
            assert_eq!(out.commands(), expected.commands());
            assert_eq!(out.page_size(), expected.page_size());
            assert_eq!(text_runs(&out), text_runs(&expected));
            let runs = text_runs(&out);
            let painted = runs.iter().map(|(text, _)| *text).collect::<String>();
            assert_eq!(painted, "ToolOtherGuide");
            let fill = |color| {
                out.commands()
                    .iter()
                    .find(|c| c.kind == DrawKind::Fill(color))
                    .unwrap()
                    .rect
            };
            let red = fill(Color(255, 0, 0, 255));
            let blue = fill(Color(0, 0, 255, 255));
            assert_eq!(runs.iter().find(|(t, _)| *t == "Tool").unwrap().1.y, red.y);
            if width <= 620 {
                assert_eq!(blue.x, red.x);
                assert!(blue.y > red.y);
            } else {
                assert!(blue.x > red.x);
                assert_eq!(blue.y, red.y);
            }
            let guide = runs.iter().find(|(t, _)| *t == "Guide").unwrap().1;
            let hit = out.hit_test(Scroll::default(), guide.x, guide.y).unwrap();
            assert_eq!(
                doc.node(hit.command.node).unwrap().parent,
                doc.first_element("a")
            );
        }
    }
}

#[test]
fn suppressed_list_markers_keep_ordinals_and_nested_author_overrides() {
    let source = "<body style='margin:0'><ol><li>First</li><li style='list-style:none'>Muted<ul><li>Nested default</li></ul></li><li>Third</li></ol><ul style='list-style:none;list-style:square inside'><li>Suppressed</li><li style='list-style-type:decimal'>Second</li><li style='list-style-type:disc!important;list-style:none'>Explicit</li><li style='--marker:decimal;list-style-type:var(--marker)'>Fourth</li></ul><ol style='list-style:none'><li style='list-style-type:initial'>Initial</li></ol><ul><li>Default</li></ul></body>";
    let (doc, out) = styled_layout(source);
    // Markers are real paint commands owned by the li element, unlike the
    // authored child text. A suppressed marker must not advance geometry.
    let markers = out
        .commands()
        .iter()
        .filter_map(|command| {
            if !matches!(&doc.node(command.node)?.kind,
                html::NodeKind::Element { name, .. } if name == "li")
            {
                return None;
            }
            match command.kind {
                DrawKind::Text { content, .. } => out.text(content),
                _ => None,
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(markers, ["1.", "•", "3.", "2.", "•", "4.", "•", "•"]);
    let doc = parse("<ol><li>One</li><li>Two</li></ol>");
    let out = layout::layout(&doc, &Unstyled, vp(411, 587), Limits::default()).unwrap();
    let joined = text_runs(&out).iter().map(|(text, _)| *text).collect::<String>();
    assert!(joined.contains("1. One") && joined.contains("2. Two"));
}

#[test]
fn direct_card_aspect_ratio_geometry_drives_existing_cover_mapping() {
    use space_browser::image_fit::{self, Fit};
    struct Measure;
    impl layout::TextMeasure for Measure {
        fn width(&self, text: &str, _: u32) -> Result<u32, Error> {
            Ok(text.chars().count() as u32 * 7)
        }
    }
    for (width, ratio, expected_height) in [
        (320, "16/9", 180),
        (320, "16/7", 140),
        (411, "16/9", 231),
        (411, "16/7", 180),
    ] {
        let source = format!(
            "<style>body{{margin:0}}.shot{{width:100%;aspect-ratio:{ratio};background:#abc;overflow:hidden;position:relative}}.shot img{{display:block;width:100%;max-width:100%;height:100%;object-fit:cover}}</style><div class=shot><img width=1600 height=900 alt=Card></div><a style='display:block' href='/next'>After</a>"
        );
        let doc = parse(&source);
        let style =
            space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
        let fallback = layout::layout(&doc, &style, vp(width, 587), Limits::default()).unwrap();
        let measured = layout::layout_with_measurer(&doc, &style, vp(width, 587), Limits::default(), &Measure).unwrap();
        for out in [&fallback, &measured] {
            let expected = Rect {
                x: 0,
                y: 0,
                width,
                height: expected_height,
            };
            let wrapper = doc.first_element("div").unwrap();
            assert!(out.commands().iter().any(|c| {
                c.node == wrapper && c.rect == expected && matches!(c.kind, DrawKind::Fill(_))
            }));
            let command = out
                .commands()
                .iter()
                .find(|c| matches!(c.kind, DrawKind::ImagePlaceholder { .. }))
                .unwrap();
            assert_eq!(command.rect, expected);
            let DrawKind::ImagePlaceholder {
                fit,
                position,
                clip_proven,
                ..
            } = command.kind else {
                unreachable!()
            };
            assert_eq!(fit, Fit::Cover);
            // The new geometry does not itself authorize a remote image fetch.
            assert!(!clip_proven);
            let map = image_fit::map(1600, 900, expected, expected, fit, position)
                .unwrap()
                .unwrap();
            assert!((map.destination.width() - f64::from(width)).abs() < 0.001);
            assert!((map.destination.height() - f64::from(expected_height)).abs() < 0.001);
            if ratio == "16/7" {
                // Independent centered cover oracle for a 1600×900 source:
                // destination width fixes the uniform scale in this wider box.
                let expected_top = (900.0 - 1600.0 * f64::from(expected_height) / f64::from(width)) / 2.0;
                assert!(map.source.left.abs() < 0.001);
                assert!((map.source.right - 1600.0).abs() < 0.001);
                assert!((map.source.top - expected_top).abs() < 0.001);
                assert!((map.source.bottom - (900.0 - expected_top)).abs() < 0.001);
            }
            let after = out
                .commands()
                .iter()
                .find(|c| matches!(c.kind, DrawKind::Text {content, ..} if out.text(content) == Some("After")))
                .unwrap();
            assert_eq!(after.rect.y, expected_height as i32);
            let hit = out.hit_test(Scroll::default(), after.rect.x + 1, after.rect.y + 1).unwrap();
            assert_eq!(hit.command.node, after.node);
        }
    }
}

#[test]
fn card_aspect_explicit_height_and_indefinite_or_unsupported_fallback() {
    for (parent, extra, expected, proven) in [
        ("width:320px;aspect-ratio:16/9;height:120px", "", 120, false),
        ("width:320px", "", 320, true),
        ("width:320px;aspect-ratio:16/9;height:50%", "", 320, true),
        ("width:320px;aspect-ratio:16/9", "<p>Other content</p>", 320, true),
    ] {
        let source = format!(
            "<body style='margin:0'><div style='{parent}'><img style='display:block;width:100%;height:100%;object-fit:cover' width=1600 height=900 alt=Card>{extra}</div></body>"
        );
        let (_, out) = styled_layout(&source);
        let cmd = out.commands().iter().find(|c| matches!(c.kind, DrawKind::ImagePlaceholder { .. })).unwrap();
        assert_eq!((cmd.rect.width, cmd.rect.height), (320, expected), "{parent}");
        assert!(matches!(cmd.kind, DrawKind::ImagePlaceholder { clip_proven, .. } if clip_proven == proven));
    }
}

#[test]
fn direct_card_aspect_refuses_derived_extent_over_cap() {
    let doc = parse(
        "<body style='margin:0'><div style='width:320px;aspect-ratio:1/1000'><img style='display:block;width:100%;height:100%'></div></body>",
    );
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    assert!(matches!(
        layout::layout(
            &doc,
            &style,
            vp(411, 587),
            Limits {
                max_extent: 100_000,
                ..Limits::default()
            }
        ),
        Err(Error::Limit("block aspect extent"))
    ));
}
