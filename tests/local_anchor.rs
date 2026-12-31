use space_browser::{
    css,
    html::{self, ScanMode},
    layout::{self, DisplayList, DrawKind, Scroll, Viewport},
};
fn point(paint: &DisplayList, word: &str) -> (i32, i32) {
    let c = paint
        .commands()
        .iter()
        .find(|c| match c.kind {
            DrawKind::Text { content, .. } => paint.text(content) == Some(word),
            _ => false,
        })
        .expect(word);
    (
        c.rect.x + c.rect.width as i32 / 2,
        c.rect.y + c.rect.height as i32 / 2,
    )
}
#[test]
fn actual_painted_local_anchor_rejects_unsafe_targets_and_handlers() {
    let source=br#"<!doctype html><html><head><style>body{margin:12px;font-size:16px;}p{margin-bottom:10px;}a{color:#006699;}.hide{display:none;}</style></head><body>
 <p><a href='local:approved'><span>safe</span></a></p>
 <p><a href='https://example.invalid/'>remote</a></p>
 <p><a href='local:../guide'>path</a></p>
 <p><a href='local:guide?x'>query</a></p>
 <p><a href='local:guide' target='_blank'>target</a></p>
 <p><a href='local:guide' download>download</a></p>
 <p><a href='local:guide' onclick='void 0'>handler</a></p>
 <p><a href='local:guide'><span onclick='void 0'>nestedhandler</span></a></p>
 <p onclick='void 0'><a href='local:guide'>ancestorhandler</a></p>
 <p><a href='local:guide' class='hide'>hidden</a></p>
 <p>ordinary</p>
 </body></html>"#;
    let d = html::parse(source, html::Limits::default(), ScanMode::Auto).unwrap();
    let style = css::compute(&d, &[], css::Limits::default()).unwrap();
    let p = layout::layout(
        &d,
        &style,
        Viewport {
            width: 700,
            height: 900,
        },
        layout::Limits::default(),
    )
    .unwrap();
    let (x, y) = point(&p, "safe");
    let a = layout::local_anchor_at(&d, &p, Scroll::default(), x, y).unwrap();
    assert_eq!(a.page_id, "approved");
    for word in [
        "remote",
        "path",
        "query",
        "target",
        "download",
        "handler",
        "nestedhandler",
        "ancestorhandler",
        "ordinary",
    ] {
        let (x, y) = point(&p, word);
        assert!(
            layout::local_anchor_at(&d, &p, Scroll::default(), x, y).is_none(),
            "{word}"
        );
    }
    assert!(p.commands().iter().all(|c| match c.kind {
        DrawKind::Text { content, .. } => p.text(content) != Some("hidden"),
        _ => true,
    }));
    assert!(layout::local_anchor_at(&d, &p, Scroll::default(), -1, 0).is_none());
}
