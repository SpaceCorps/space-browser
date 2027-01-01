use space_browser::{
    css,
    html::{self, ScanMode},
    layout::{self, Color, DrawKind, Scroll, Viewport},
};
fn render(source: &str, width: u32) -> (html::Document, css::StyleTable, layout::DisplayList) {
    let doc = html::parse(source.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap();
    let style = css::compute_with_viewport(
        &doc,
        &[],
        css::Limits::default(),
        css::MediaViewport { width, height: 400 },
    )
    .unwrap();
    let paint = layout::layout(
        &doc,
        &style,
        Viewport { width, height: 400 },
        layout::Limits::default(),
    )
    .unwrap();
    (doc, style, paint)
}
#[test]
fn actual_one_line_gradient_group_keeps_glyph_text_and_author_geometry() {
    let source = "<style>body{margin:0}span{background:linear-gradient(100deg,#123456 0%,#57d6a0 45%,#daeeff 100%);color:transparent;-webkit-background-clip:text;background-clip:text}</style><p>Normal <span>bright words</span> end.</p>";
    let (doc, style, paint) = render(source, 500);
    let owner = doc.first_element("span").unwrap();
    assert_eq!(
        style.get(owner, css::Property::BackgroundClip),
        Some("text")
    );
    assert!(
        style
            .get(owner, css::Property::BackgroundImage)
            .unwrap()
            .starts_with("linear-gradient(")
    );
    let runs = paint
        .commands()
        .iter()
        .filter_map(|c| {
            if let DrawKind::GradientText {
                content,
                owner: actual,
                ..
            } = c.kind
            {
                assert_eq!(actual, owner);
                Some((paint.text(content).unwrap(), c.rect))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        runs.iter().map(|(s, _)| *s).collect::<String>(),
        "bright words"
    );
    let g = paint.gradient(owner).unwrap();
    assert_eq!(g.ramp.angle_mdeg(), 100000);
    assert_eq!(g.ramp.stops()[1].rgba, [0x57, 0xd6, 0xa0, 255]);
    assert_eq!(g.ramp.stops()[1].offset, 45000);
    let min_y = runs[0].1.y;
    assert!(runs.iter().all(|(_, r)| r.y == min_y));
    assert!(paint.commands().iter().any(|c|matches!(c.kind,DrawKind::Text{color:Color(0,0,0,255),content,..} if paint.text(content).is_some_and(|s|s.contains("Normal")))));
    assert_eq!(paint.stats().gradient_text_groups, 1);
    assert_eq!(paint.stats().unsupported_gradient_text, 0);
    let mut svg = Vec::new();
    paint.write_svg(&mut svg, Scroll::default()).unwrap();
    let svg = String::from_utf8(svg).unwrap();
    assert!(
        svg.contains("<linearGradient")
            && svg.contains("offset=\"0.45\"")
            && svg.contains("fill=\"url(#gradient-")
    );
    // Both endpoints are derived from the entire text-group rectangle.
    let x = runs.first().unwrap().1.x as f64;
    let last = runs.last().unwrap().1;
    let right = (last.x + last.width as i32) as f64;
    assert!(
        g.line.fraction(x + 1.0, min_y as f64 + 5.0).unwrap()
            < g.line.fraction(right - 1.0, min_y as f64 + 5.0).unwrap()
    );
}
#[test]
fn gradient_shorthand_resets_and_malformed_declarations_preserve_previous() {
    let src = "<style>span{background:linear-gradient(90deg,#000 0%,#fff 100%);background-clip:text;color:transparent}#solid{background:#123456}#bad{background:linear-gradient(90deg,#000 90%,#fff 10%)}#alias{-webkit-background-clip:border-box;background-clip:text!important;-webkit-background-clip:border-box}</style><span id=solid>Not painted</span><span id=bad>Kept</span><span id=alias>Also kept</span>";
    let (doc, style, paint) = render(src, 600);
    let solid=doc.nodes().iter().enumerate().find_map(|(i,n)|if matches!(&n.kind,html::NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id"&&a.value=="solid")){html::NodeId::from_index(i as u32)}else{None}).unwrap();
    assert_eq!(
        style.get(solid, css::Property::BackgroundImage),
        Some("none")
    );
    assert_eq!(
        style.get(solid, css::Property::BackgroundClip),
        Some("border-box")
    );
    let text = paint
        .commands()
        .iter()
        .filter_map(|c| {
            if let DrawKind::GradientText { content, .. } = c.kind {
                paint.text(content)
            } else {
                None
            }
        })
        .collect::<String>();
    assert_eq!(text, "KeptAlso kept");
    assert_eq!(paint.stats().gradient_text_groups, 2);
}
#[test]
fn multiline_nested_or_alpha_stop_groups_explicitly_fallback_without_solid_recolor() {
    for source in [
        "<p><span style='background:linear-gradient(90deg,#000 0%,#fff 100%);background-clip:text;color:transparent'>very long words across several lines</span></p>",
        "<span style='background:linear-gradient(90deg,#000 0%,#fff 100%);background-clip:text;color:transparent'>nested <b>text</b></span>",
        "<span style='background:linear-gradient(90deg,#0000 0%,#fff 100%);background-clip:text;color:transparent'>alpha</span>",
    ] {
        let (_, _, paint) = render(source, 90);
        assert!(paint.stats().unsupported_gradient_text > 0);
        assert!(!paint.commands().iter().any(|c| matches!(
            c.kind,
            DrawKind::GradientText { .. } | DrawKind::Text { .. }
        )));
    }
}

#[test]
fn actual_gradient_link_hit_and_bounded_group_fallback() {
    let source = "<style>span{color:transparent;background:linear-gradient(90deg,#123456 0%,#abcdef 100%);background-clip:text}</style><a href='local:guide'><span>Open guide</span></a>";
    let (doc, _, paint) = render(source, 500);
    let command = paint
        .commands()
        .iter()
        .find(|c| matches!(c.kind, DrawKind::GradientText { .. }))
        .unwrap();
    assert_eq!(
        layout::local_anchor_at(
            &doc,
            &paint,
            Scroll::default(),
            command.rect.x + 1,
            command.rect.y + 1
        )
        .unwrap()
        .page_id,
        "guide"
    );
    let mut many = String::from(
        "<style>span{color:transparent;background:linear-gradient(90deg,#123456 0%,#abcdef 100%);background-clip:text}</style><p>visible baseline</p>",
    );
    for _ in 0..layout::MAX_GRADIENT_COMMANDS + 1 {
        many.push_str("<div><span>X</span></div>");
    }
    let (_, _, paint) = render(&many, 500);
    assert!(paint.stats().unsupported_gradient_text > layout::MAX_GRADIENT_COMMANDS);
    assert_eq!(paint.stats().gradient_text_groups, 0);
    assert!(
        paint
            .commands()
            .iter()
            .any(|c| matches!(c.kind, DrawKind::Text { .. }))
    );
}

#[test]
fn blockified_flex_and_grid_items_do_not_use_inline_glyph_gradient_box() {
    for container in ["display:flex", "display:grid;grid-template-columns:220px"] {
        let source = format!(
            "<style>.gradient{{color:transparent;background:linear-gradient(90deg,#123456 0%,#abcdef 100%);background-clip:text}}</style><div style='{container}'><span class=gradient style='width:200px'>X</span></div><div style='{container}'><div style='width:200px'><span class=gradient>Nested</span></div></div>"
        );
        let (_, _, paint) = render(&source, 500);
        let text = paint
            .commands()
            .iter()
            .filter_map(|c| {
                if let DrawKind::GradientText { content, .. } = c.kind {
                    paint.text(content)
                } else {
                    None
                }
            })
            .collect::<String>();
        assert_eq!(
            text, "Nested",
            "direct blockified item cannot use glyph union: {container}"
        );
        assert!(paint.stats().unsupported_gradient_text > 0);
        assert_eq!(paint.stats().gradient_text_groups, 1);
    }
}
