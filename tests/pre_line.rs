use space_browser::{
    css,
    html::{self, ScanMode},
    layout::{self, DisplayList, DrawKind, Error, Limits, TextMeasure, Viewport},
};
use std::collections::BTreeMap;

struct Mono;
impl TextMeasure for Mono {
    fn width(&self, text: &str, font: u32) -> Result<u32, Error> {
        Ok(text.chars().count() as u32 * (font * 3).div_ceil(5).max(1))
    }
}
fn render(
    html_text: &str,
    width: u32,
    mode: &str,
    measured: bool,
    limits: Limits,
) -> Result<DisplayList, Error> {
    let d = html::parse(
        html_text.as_bytes(),
        html::Limits::default(),
        ScanMode::Auto,
    )
    .unwrap();
    let sheet = format!(
        "body,p{{margin:0;font-size:10px;line-height:20px}} #panel p.description{{white-space:{mode}}}"
    );
    let styles = css::compute(&d, &[&sheet], css::Limits::default()).unwrap();
    let v = Viewport { width, height: 20 };
    if measured {
        layout::layout_with_measurer(&d, &styles, v, limits, &Mono)
    } else {
        layout::layout(&d, &styles, v, limits)
    }
}
fn lines(list: &DisplayList) -> Vec<(i32, String)> {
    let mut m = BTreeMap::new();
    for c in list.commands() {
        if let DrawKind::Text { content, .. } = c.kind {
            m.entry(c.rect.y)
                .or_insert_with(String::new)
                .push_str(list.text(content).unwrap());
        }
    }
    m.into_iter().collect()
}
#[test]
fn actual_description_preserves_breaks_and_collapses_spaces_across_inline_nodes() {
    let h =
        "<div id=panel><p class=description>  A \t <span> B </span>\r\n  C   D\n\n  E\n</p></div>";
    for measured in [false, true] {
        let d = render(h, 411, "pre-line", measured, Limits::default()).unwrap();
        assert_eq!(
            lines(&d),
            vec![(0, "A B".into()), (20, "C D".into()), (60, "E".into())]
        );
        assert_eq!(d.page_size().height, 80);
        let normal = render(h, 411, "normal", measured, Limits::default()).unwrap();
        assert_eq!(lines(&normal), vec![(0, "A B C D E".into())]);
    }
}
#[test]
fn soft_wrap_and_explicit_breaks_share_actual_cursor_without_extra_trailing_line() {
    for measured in [false, true] {
        let d = render(
            "<div id=panel><p class=description>aa bb cc\n dd\n  </p></div>",
            30,
            "pre-line",
            measured,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(
            lines(&d),
            vec![(0, "aa bb".into()), (20, "cc".into()), (40, "dd".into())]
        );
        assert_eq!(d.page_size().height, 60);
    }
}
#[test]
fn numeric_crlf_single_break_and_empty_breaks_use_existing_extent_budget() {
    for measured in [false, true] {
        let d = render(
            "<div id=panel><p class=description>A&#13;&#10;B</p></div>",
            60,
            "pre-line",
            measured,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(lines(&d), vec![(0, "A".into()), (20, "B".into())]);
        let h = format!(
            "<div id=panel><p class=description>{}</p></div>",
            "\n".repeat(10)
        );
        assert_eq!(
            render(
                &h,
                30,
                "pre-line",
                measured,
                Limits {
                    max_extent: 64,
                    ..Limits::default()
                }
            )
            .unwrap_err(),
            Error::Limit("page extent")
        );
    }
}
#[test]
fn single_line_inline_atom_still_works_and_multiline_falls_back() {
    for measured in [false, true] {
        let h = "<div id=panel><p class=description><a href='local:guide' style='display:inline-block;background:blue;padding:2px'>Link</a><a href='local:guide' style='display:inline-block;background:red'>First\nSecond</a></p></div>";
        let d = render(h, 411, "pre-line", measured, Limits::default()).unwrap();
        assert_eq!(d.stats().inline_boxes, 1);
        let l = lines(&d);
        assert!(l.iter().any(|(_, t)| t.contains("First")));
        assert!(l.iter().any(|(_, t)| t.contains("Second")));
    }
}
