use space_browser::{
    css,
    html::{self, ScanMode},
    layout::{self, Color, DrawKind, Rect, Scroll, Viewport},
};
fn render(source: &str, w: u32, h: u32) -> (html::Document, layout::DisplayList, css::StyleTable) {
    let d = html::parse(source.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap();
    let s = css::compute_with_viewport(
        &d,
        &[],
        css::Limits::default(),
        css::MediaViewport {
            width: w,
            height: h,
        },
    )
    .unwrap();
    let list = layout::layout(
        &d,
        &s,
        Viewport {
            width: w,
            height: h,
        },
        layout::Limits::default(),
    )
    .unwrap();
    (d, list, s)
}
fn contains(r: Rect, x: i32, y: i32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.width as i32 && y < r.y + r.height as i32
}
fn composite(bg: Color, fg: Color) -> Color {
    let channel = |a: u8, b: u8| {
        ((u32::from(a) * u32::from(fg.3) + u32::from(b) * (255 - u32::from(fg.3)) + 127) / 255)
            as u8
    };
    Color(
        channel(fg.0, bg.0),
        channel(fg.1, bg.1),
        channel(fg.2, bg.2),
        255,
    )
}
fn background_at(list: &layout::DisplayList, x: i32, y: i32, before: usize) -> Color {
    // Reference pixel composition of the actual native display list's solid fills.
    list.commands()[..before]
        .iter()
        .filter_map(|c| match c.kind {
            DrawKind::Fill(color) if contains(c.rect, x, y) => Some(color),
            _ => None,
        })
        .fold(Color::WHITE, composite)
}
fn luminance(c: Color) -> f64 {
    let x = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * x(c.0) + 0.7152 * x(c.1) + 0.0722 * x(c.2)
}
#[test]
fn actual_painted_mobile_dark_document_remains_readable() {
    // Original analogous fixture, not a copied website. Uses the precise
    // supported shorthand/variables pattern of the observed regression.
    let source = "<style>:root{--paper:#171513;--ink:#f4f2ee;--highlight:#d98663}html{background:var(--paper)}body{margin:0;background:var(--paper);color:var(--ink)}a{color:var(--highlight)}.row{display:flex;gap:12px}.row div{width:120px}@media (max-width:400px){h1{font-size:22px}}</style><h1>Harbor directory</h1><div class=row><div>Fresh notes</div><div><a href='/archive'>Archive</a></div></div><p>Local guide</p>";
    let (doc, list, s) = render(source, 360, 600);
    let bg = Color(23, 21, 19, 255);
    assert_eq!(
        s.get(doc.html(), css::Property::BackgroundColor),
        Some("#171513")
    );
    assert_eq!(
        s.get(doc.body(), css::Property::BackgroundColor),
        Some("#171513")
    );
    assert_eq!(list.commands()[0].kind, DrawKind::Fill(bg));
    assert_eq!(list.commands()[0].node, doc.root());
    assert_eq!(background_at(&list, 359, 599, list.commands().len()), bg);
    for (i, c) in list.commands().iter().enumerate() {
        if let DrawKind::Text { color, .. } = c.kind {
            let under = background_at(&list, c.rect.x, c.rect.y, i);
            let fg = luminance(color);
            let back = luminance(under);
            assert!(
                (fg.max(back) + 0.05) / (fg.min(back) + 0.05) > 4.5,
                "unreadable foreground/background"
            );
        }
    }
    let link = list
        .commands()
        .iter()
        .find(
            |c| matches!(c.kind,DrawKind::Text{content,..} if list.text(content)==Some("Archive")),
        )
        .unwrap();
    let hit = list
        .hit_test(Scroll::default(), link.rect.x + 1, link.rect.y + 1)
        .unwrap();
    assert_eq!(
        doc.node(hit.command.node).unwrap().parent,
        doc.first_element("a")
    );
}
#[test]
fn root_wins_body_propagates_only_if_transparent_and_never_twice() {
    let (d, l, _) = render(
        "<style>html{background:#123456}body{background:#abcdef;margin:20px}</style><p>Text</p>",
        320,
        480,
    );
    assert_eq!(l.commands()[0].node, d.root());
    assert_eq!(l.commands()[0].kind, DrawKind::Fill(Color(18, 52, 86, 255)));
    assert!(
        l.commands()
            .iter()
            .any(|c| c.node == d.body()
                && matches!(c.kind, DrawKind::Fill(Color(171, 205, 239, 255))))
    );
    assert_eq!(
        background_at(&l, 0, 479, l.commands().len()),
        Color(18, 52, 86, 255)
    );

    let (d, l, _) = render(
        "<style>html{background:transparent}body{background:#0008;margin:40px}</style><p>Text</p>",
        320,
        480,
    );
    let bg = Color(0, 0, 0, 136);
    assert_eq!(l.commands()[0].kind, DrawKind::Fill(bg));
    assert!(
        !l.commands()
            .iter()
            .any(|c| c.node == d.body() && matches!(c.kind, DrawKind::Fill(_)))
    );
    assert_eq!(
        background_at(&l, 0, 0, l.commands().len()),
        background_at(&l, 50, 50, l.commands().len())
    );
    assert_eq!(
        background_at(&l, 0, 0, l.commands().len()),
        composite(Color::WHITE, bg)
    );
}
#[test]
fn full_scroll_extent_and_precedence_without_guessing_gradient() {
    let source = "<style>:root{--bg:#234}html{background:var(--bg)}body{margin:0}div{height:900px}p{color:white}</style><div><p>Scroll</p></div>";
    let (_, l, _) = render(source, 320, 480);
    assert!(l.page_size().height >= 900);
    assert_eq!(l.commands()[0].rect.height, l.page_size().height);
    let bottom = l.clamp_scroll(Scroll { x: 0, y: u32::MAX });
    assert_eq!(
        l.visible(bottom).next().unwrap().clip,
        Rect {
            x: 0,
            y: 0,
            width: 320,
            height: 480
        }
    );
    let (_, l, _) = render(
        "<style>:root{--bg:#abc}html{background:var(--bg);background-color:#123; background:linear-gradient(black,var(--bg))}</style><p>Text</p>",
        320,
        480,
    );
    assert_eq!(l.commands()[0].kind, DrawKind::Fill(Color(17, 34, 51, 255)));
    let (_, l, _) = render(
        "<style>html{background-color:#123;background:var(bad)}</style><p>Text</p>",
        320,
        480,
    );
    assert_eq!(l.commands()[0].kind, DrawKind::Fill(Color(17, 34, 51, 255)));
    let (_, l, _) = render(
        "<style>html{background-color:#123;background:var(--missing,#abc)}</style><p>Text</p>",
        320,
        480,
    );
    assert_eq!(
        l.commands()[0].kind,
        DrawKind::Fill(Color(170, 187, 204, 255))
    );
}
#[test]
fn hidden_root_or_body_does_not_create_canvas_fill() {
    for source in [
        "<style>html{display:none;background:red}body{background:blue}</style><p>Text</p>",
        "<style>body{display:none;background:red}</style><p>Text</p>",
    ] {
        let (_, l, _) = render(source, 320, 480);
        assert!(l.commands().is_empty());
    }
}

#[test]
fn position_only_background_shorthand_resets_color_in_real_cascade() {
    // Valid one or two <bg-position> components mean no background color
    // was selected, so the shorthand resets a preceding color to transparent.
    for value in [
        "0 0",
        "center",
        "left top",
        "bottom right",
        "-5px 10%",
        "50% 25%",
        "right 2em",
        "0",
        "center left",
    ] {
        let src =
            format!("<style>#x{{background:red;background:{value}}}</style><p id=x>Position</p>");
        let (doc, _, styles) = render(&src, 360, 600);
        assert_eq!(
            styles.get(
                doc.first_element("p").unwrap(),
                css::Property::BackgroundColor
            ),
            Some("transparent"),
            "{value}"
        );
    }
    for value in [
        "left right",
        "top bottom",
        "top 2px",
        "5px left",
        "0 0 0",
        "0px / 0",
        "1 0",
        "0bad 0",
        "url(x)",
        "linear-gradient(red,blue)",
        "0 0, blue",
    ] {
        let src =
            format!("<style>#x{{background:red;background:{value}}}</style><p id=x>Position</p>");
        let (doc, _, styles) = render(&src, 360, 600);
        assert_eq!(
            styles.get(
                doc.first_element("p").unwrap(),
                css::Property::BackgroundColor
            ),
            Some("red"),
            "{value}"
        );
    }
}

#[test]
fn position_only_reset_preserves_cascade_order_and_button_contrast() {
    let source = "<style>body{margin:0;background:#141312;color:white}.button{display:inline-flex;padding:4px 12px;min-height:44px;background:#00cc92;color:black;align-items:center}.secondary{background:0 0;color:#fafafa;border:1px solid white}.force{background:red!important;background:0 0}.later{background:0 0!important;background:blue}</style><a class=button href='/a'>Primary</a> <a class='button secondary' href='/b'>Secondary</a><p class=force>Important</p><p class=later>Reset important</p>";
    let (doc, list, styles) = render(source, 360, 600);
    let links: Vec<_> = doc
        .nodes()
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            if matches!(&n.kind,html::NodeKind::Element{name,..} if name=="a") {
                html::NodeId::from_index(i as u32)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        styles.get(links[0], css::Property::BackgroundColor),
        Some("#00cc92")
    );
    assert_eq!(
        styles.get(links[1], css::Property::BackgroundColor),
        Some("transparent")
    );
    let paras: Vec<_> = doc
        .nodes()
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            if matches!(&n.kind,html::NodeKind::Element{name,..} if name=="p") {
                html::NodeId::from_index(i as u32)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        styles.get(paras[0], css::Property::BackgroundColor),
        Some("red")
    );
    assert_eq!(
        styles.get(paras[1], css::Property::BackgroundColor),
        Some("transparent")
    );
    for label in ["Primary", "Secondary"] {
        let (i,c)=list.commands().iter().enumerate().find(|(_,c)|matches!(c.kind,DrawKind::Text{content,..} if list.text(content)==Some(label))).unwrap();
        let DrawKind::Text { color, .. } = c.kind else {
            unreachable!()
        };
        let under = background_at(&list, c.rect.x, c.rect.y, i);
        assert_eq!(
            under,
            if label == "Primary" {
                Color(0, 204, 146, 255)
            } else {
                Color(20, 19, 18, 255)
            }
        );
        let a = luminance(color);
        let b = luminance(under);
        assert!(
            (a.max(b) + 0.05) / (a.min(b) + 0.05) > 4.5,
            "actual button text contrast {label}"
        );
    }
}
