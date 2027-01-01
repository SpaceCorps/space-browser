use space_browser::{
    css,
    html::{self, ScanMode},
};
fn doc(s: &str) -> html::Document {
    html::parse(s.as_bytes(), html::Limits::default(), ScanMode::Scalar).unwrap()
}
fn color(d: &html::Document, w: u32, h: u32) -> String {
    let t = css::compute_with_viewport(
        d,
        &[],
        css::Limits::default(),
        css::MediaViewport {
            width: w,
            height: h,
        },
    )
    .unwrap();
    t.get(d.first_element("p").unwrap(), css::Property::Color)
        .unwrap()
        .to_owned()
}
#[test]
fn screen_conditions_match_actual_viewport_and_cascade_order() {
    let d = doc(
        "<style>p{color:black}@media screen and (min-width:300px) and (max-width:500px){p{color:green}@media (orientation:portrait){p{color:blue}}}@media (min-width:600px){p{color:red}}</style><p>Text</p>",
    );
    assert_eq!(color(&d, 280, 640), "black");
    assert_eq!(color(&d, 360, 640), "blue");
    assert_eq!(color(&d, 500, 300), "green");
    assert_eq!(color(&d, 600, 300), "red");
    let t = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(
        t.get(d.first_element("p").unwrap(), css::Property::Color),
        Some("black")
    );
}
#[test]
fn unsupported_malformed_and_nested_media_never_activate() {
    let d = doc(
        "<style>p{color:blue}@media print{p{color:red}}@ media screen{p{color:red}}@media (unknown:3px){p{color:red}}@media (min-width:300px) and{p{color:red}}@supports(display:grid){@media screen{p{color:red}}}@media (min-width:1px, max-width:900px){p{color:red}}</style><p>Text</p>",
    );
    // A dangling 'and' must not open the block.
    assert_eq!(color(&d, 360, 640), "blue");
    let deep = "<style>p{color:blue}".to_owned()
        + &"@media screen{".repeat(12)
        + "p{color:red}"
        + &"}".repeat(12)
        + "</style><p>Text</p>";
    assert_eq!(color(&doc(&deep), 360, 640), "blue");
    assert!(
        css::compute_with_viewport(
            &d,
            &[],
            css::Limits::default(),
            css::MediaViewport {
                width: 0,
                height: 640
            }
        )
        .is_err()
    );
}
#[test]
fn linked_stylesheet_preserves_document_order_and_width() {
    let d = doc(
        "<style>p{color:black}</style><link rel=stylesheet href='/style.css'><style>@media (max-width:400px){p{color:blue}}</style><p>Text</p>",
    );
    let links = [css::LinkedStylesheet {
        node: d.first_element("link").unwrap(),
        text: "@media (min-width:300px){p{color:green}}",
    }];
    for (width, expected) in [(360, "blue"), (500, "green"), (280, "blue")] {
        let t = css::compute_linked_with_viewport(
            &d,
            &links,
            css::Limits::default(),
            css::MediaViewport { width, height: 640 },
        )
        .unwrap();
        assert_eq!(
            t.get(d.first_element("p").unwrap(), css::Property::Color),
            Some(expected)
        );
    }
}

#[test]
fn modern_mobile_ranges_match_inclusive_boundaries_and_desktop_band() {
    let d = doc(
        "<style>p{color:black}@media (width<=900px){p{color:green}}@media (width<=620px){p{color:blue}}@media (width>=981px) and (width<=1180px){p{color:red}}</style><p>Text</p>",
    );
    for (width, expected) in [
        (411, "blue"),
        (620, "blue"),
        (621, "green"),
        (900, "green"),
        (901, "black"),
        (980, "black"),
        (981, "red"),
        (1180, "red"),
        (1181, "black"),
        (1363, "black"),
    ] {
        assert_eq!(color(&d, width, 587), expected);
    }
    let t = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(
        t.get(d.first_element("p").unwrap(), css::Property::Color),
        Some("black")
    );
}

#[test]
fn strict_and_reverse_comparisons_are_not_inclusive_by_accident() {
    let d = doc(
        "<style>p{color:black}@media screen and (0 < width) and (900px > width){p{color:green}}@media (WIDTH = 900PX) and (height<600px){p{color:blue}}@media (900px <= width) and (height>=600px){p{color:red}}@media (height > 700px){p{color:purple}}</style><p>Text</p>",
    );
    assert_eq!(color(&d, 899, 599), "green");
    assert_eq!(color(&d, 900, 599), "blue");
    assert_eq!(color(&d, 901, 599), "black");
    assert_eq!(color(&d, 900, 600), "red");
    assert_eq!(color(&d, 900, 700), "red");
    assert_eq!(color(&d, 900, 701), "purple");
    let fractional = doc(
        "<style>p{color:black}@media (width<900.5px){p{color:green}}@media (height=600px){p{color:red}}</style><p>Text</p>",
    );
    assert_eq!(color(&fractional, 900, 599), "green");
    assert_eq!(color(&fractional, 901, 599), "black");
}

#[test]
fn malformed_or_unsupported_range_never_activates() {
    for query in [
        "(width < = 900px)",
        "(width </**/=900px)",
        "(width==900px)",
        "(width<=900)",
        "(width<=900em)",
        "(width<=90%)",
        "(width>-1px)",
        "(width<16000001px)",
        "(width<1e999px)",
        "(width<NaNpx)",
        "(width<=calc(900px))",
        "(width<=900px extra)",
        "(orientation>1px)",
        "(min-width<=900px)",
        "(400px < width <= 900px)",
        "(width<=900px) or (height>1px)",
        "(width<=900px), (height>1px)",
        "(width<=900px) and",
        "(width<=900px) and (unknown>1px)",
    ] {
        let d = doc(&format!(
            "<style>p{{color:blue}}@media {query}{{p{{color:red}}}}</style><p>Text</p>"
        ));
        assert_eq!(color(&d, 411, 587), "blue", "{query}");
    }
    let too_many = format!(
        "<style>p{{color:blue}}@media {}{{p{{color:red}}}}</style><p>Text</p>",
        ["(width<=900px)"; 9].join(" and ")
    );
    assert_eq!(color(&doc(&too_many), 411, 587), "blue");
}
