use space_browser::{
    css,
    html::{self, ScanMode},
    layout::{self, Color, DrawKind, Viewport},
};

fn render(markup: &str, width: u32, height: u32) -> (html::Document, layout::DisplayList) {
    let doc = html::parse(markup.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap();
    let style = css::compute(&doc, &[], css::Limits::default()).unwrap();
    let list = layout::layout(
        &doc,
        &style,
        Viewport { width, height },
        layout::Limits::default(),
    )
    .unwrap();
    (doc, list)
}

#[test]
fn mobile_static_document_has_readable_heading_link_and_list() {
    // Original static markup, optional p/li end tags as in real HTML.
    let (doc, list) = render(
        r#"<!doctype html><title>Harbor notes</title>
<style>body{font:16px/1.5 system-ui,sans-serif;max-width:26em;margin:auto;padding:5vh 2em 2em}
h1{font-size:1.5em} a{color:#348} .wide{width:80vw} </style>
<h1>Harbor <span>notes</span></h1>
<p>Read the current observations along the waterfront and surrounding islands.
<p><a href="/archive">Browse archive</a>
<ul><li>North pier<li>South pier</ul>
<ol><li>First visit<li>Second visit</ol>"#,
        360,
        640,
    );
    let commands = list
        .commands()
        .iter()
        .filter_map(|c| match c.kind {
            DrawKind::Text {
                content,
                color,
                font_px,
            } => Some((list.text(content).unwrap(), c.rect, color, font_px)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let heading = commands
        .iter()
        .find(|(t, _, _, _)| t.contains("Harbor"))
        .unwrap();
    let nested = commands
        .iter()
        .find(|(t, _, _, _)| t.contains("notes"))
        .unwrap();
    assert_eq!(heading.3, 24);
    assert_eq!(nested.3, 24, "relative font size is inherited once");
    assert!(
        heading.1.y >= 32,
        "5vh top padding must use viewport height"
    );
    let link = commands
        .iter()
        .find(|(t, _, _, _)| t.contains("Browse archive"))
        .unwrap();
    assert_eq!(link.2, Color(51, 68, 136, 255));
    assert_eq!(link.3, 16);
    assert!(link.1.y > heading.1.y && link.1.x >= 32);
    let target = list
        .hit_test(layout::Scroll::default(), link.1.x + 1, link.1.y + 1)
        .unwrap();
    assert_eq!(
        doc.node(target.command.node).unwrap().parent,
        doc.first_element("a")
    );
    let text = commands
        .iter()
        .map(|(t, _, _, _)| *t)
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(text.matches('\u{2022}').count(), 2);
    assert!(text.contains("1.") && text.contains("2."));
    assert!(list.page_size().width <= 360);
}

#[test]
fn defaults_author_override_and_viewport_units() {
    let (_, list) = render(
        "<h1>Heading</h1><p>Body <a href='/page'>Link</a></p><p style='margin:0;color:red'><a style='color:inherit' href='/x'>Override</a></p><div style='height:20vh;width:50vw;background:#abc'></div>",
        360,
        640,
    );
    let runs = list
        .commands()
        .iter()
        .filter_map(|c| match c.kind {
            DrawKind::Text {
                content,
                color,
                font_px,
            } => Some((list.text(content).unwrap(), c.rect, color, font_px)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        runs.iter()
            .find(|(t, _, _, _)| t.contains("Heading"))
            .unwrap()
            .3,
        32
    );
    assert_eq!(
        runs.iter()
            .find(|(t, _, _, _)| t.contains("Link"))
            .unwrap()
            .2,
        Color(0, 0, 238, 255)
    );
    assert_eq!(
        runs.iter()
            .find(|(t, _, _, _)| t.contains("Override"))
            .unwrap()
            .2,
        Color(255, 0, 0, 255)
    );
    let bg = list
        .commands()
        .iter()
        .find(|c| c.kind == DrawKind::Fill(Color(170, 187, 204, 255)))
        .unwrap();
    assert_eq!((bg.rect.width, bg.rect.height), (180, 128));
}

struct Measure;
impl layout::TextMeasure for Measure {
    fn width(&self, text: &str, font: u32) -> Result<u32, layout::Error> {
        Ok(text.chars().count() as u32 * font / 2)
    }
}

#[test]
fn measured_mobile_flow_wraps_and_scrolls_to_real_link() {
    let source = "<style>body{font:16px/1.6 system-ui,sans-serif;padding:2vh 6vw}h1{font-size:150%}</style><h1>Field report</h1><p>Read the daily report and summary.</p>".to_owned()
        + &"<p>Longer paragraph with normal words wrapping across several lines.</p>".repeat(12)
        + "<a href='../archive'>Open archive</a>";
    let doc = html::parse(source.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap();
    let style = css::compute(&doc, &[], css::Limits::default()).unwrap();
    let list = layout::layout_with_measurer(
        &doc,
        &style,
        Viewport {
            width: 320,
            height: 480,
        },
        layout::Limits::default(),
        &Measure,
    )
    .unwrap();
    assert!(list.page_size().height > 480);
    assert_eq!(list.page_size().width, 320);
    let link=list.commands().iter().find(|c| matches!(c.kind,DrawKind::Text{content,..} if list.text(content)==Some("Open archive"))).unwrap();
    assert!(link.rect.y > 480);
    let scroll = list.clamp_scroll(layout::Scroll {
        x: 0,
        y: link.rect.y as u32,
    });
    let target = list
        .hit_test(scroll, link.rect.x + 1, link.rect.y - scroll.y as i32 + 1)
        .unwrap();
    assert_eq!(
        doc.node(target.command.node).unwrap().parent,
        doc.first_element("a")
    );
}
