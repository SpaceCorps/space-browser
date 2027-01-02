use space_browser::{
    css::{self, Property},
    html::{self, Document, NodeId, NodeKind, ScanMode},
};
fn doc(s: &str) -> Document {
    html::parse(s.as_bytes(), html::Limits::default(), ScanMode::Auto).unwrap()
}
fn by_id(doc: &Document, id: &str) -> NodeId {
    let i=doc.nodes().iter().position(|node|matches!(&node.kind,NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id"&&a.value==id))).expect(id);
    NodeId::from_index(i as u32).unwrap()
}
fn value<'a>(style: &'a css::StyleTable, doc: &Document, id: &str, p: Property) -> &'a str {
    style.get(by_id(doc, id), p).unwrap()
}
#[test]
fn specificity_source_order_inline_and_important_are_authoritative() {
    let d = doc(r#"<style>
    * {color: black}
    p {color:red; font-size:12px}
    .card {color:blue; font-size:14px}
    p.card {font-size:15px}
    p.card {font-size:16px}
    #one {color:green !important}
    #two {color:green!important}
    #three {color:purple}
    .card {font-size: 19px ! IMPORTANT;}
    </style>
    <p id=one class=card style="color:orange; font-size:20px">one</p>
    <p id=two class=card style="color:orange !important; font-size:21px!important">two</p>
    <p id=three class=card>three</p>
    <div id=four class=card style="color:red; color:blue">four</div>"#);
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "one", Property::Color), "green");
    assert_eq!(value(&s, &d, "one", Property::FontSize), "19px");
    assert_eq!(value(&s, &d, "two", Property::Color), "orange");
    assert_eq!(value(&s, &d, "two", Property::FontSize), "21px");
    assert_eq!(value(&s, &d, "three", Property::Color), "purple");
    assert_eq!(value(&s, &d, "four", Property::Color), "blue");
    let s = css::compute(
        &d,
        &["p.card {color:black!important;}"],
        css::Limits::default(),
    )
    .unwrap();
    assert_eq!(
        value(&s, &d, "one", Property::Color),
        "green",
        "id important beats later less specific"
    );
    assert_eq!(value(&s, &d, "three", Property::Color), "black");
}
#[test]
fn selector_backtracking_child_and_descendant_attributes_classes_and_escaping() {
    let d = doc(
        r#"<div class=outer><section class=match><div><section class=match>
      <span id="123" class="card Wide" DATA-X="ALPHA beta" lang="en-US" data-pref="abMIDyz" flag></span>
    </section></div></section></div><span id=outside class=card></span>"#,
    );
    let css = r#"
       .outer > section.match span.card { color: red; }
       .outer > section.match > span.card { color: blue; }
       #\31 23 {font-size:18px}
       .\63 ard[data-x~="alpha" i] {font-weight:bold}
       [DATA-X="ALPHA beta"][lang|=en] {font-style:italic}
       [data-pref^=ab][data-pref$=yz][data-pref*=MID][flag] {margin-left:7px}
       [data-pref*=mid s] {margin-left:100px}
       [data-pref*=mid i] {padding-left:9px}
       .Wide {text-align:center}
       .wide {text-align:right}
    "#;
    let s = css::compute(&d, &[css], css::Limits::default()).unwrap();
    assert_eq!(
        value(&s, &d, "123", Property::Color),
        "red",
        "must backtrack to farther section with correct parent"
    );
    assert_eq!(value(&s, &d, "outside", Property::Color), "black");
    assert_eq!(value(&s, &d, "123", Property::FontSize), "18px");
    assert_eq!(value(&s, &d, "123", Property::FontWeight), "bold");
    assert_eq!(value(&s, &d, "123", Property::FontStyle), "italic");
    assert_eq!(value(&s, &d, "123", Property::MarginLeft), "7px");
    assert_eq!(value(&s, &d, "123", Property::PaddingLeft), "9px");
    assert_eq!(value(&s, &d, "123", Property::TextAlign), "center");
}
#[test]
fn inheritance_defaulting_currentcolor_and_shorthand_expand_atomically() {
    let d = doc(
        r#"<body id=parent><div id=child><span id=grand></span></div><div id=initial></div><div id=hidden hidden></div></body>"#,
    );
    let css = r#"
      body {color:#123456;font-family:"Space Sans", serif;font-size:18px;width:50px}
      #child {color:unset;width:inherit;background-color:currentColor;padding:1px 2px 3px 4px;margin:6px 7px!important;margin-left:100px}
      #grand {font-size:inherit;color:currentColor;padding:4px -2px;display:unset}
      #initial {color:initial;font-size:initial;display:initial}
      #hidden {visibility:hidden}
    "#;
    let s = css::compute(&d, &[css], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "child", Property::Color), "#123456");
    assert_eq!(value(&s, &d, "child", Property::BackgroundColor), "#123456");
    assert_eq!(value(&s, &d, "child", Property::Width), "50px");
    assert_eq!(value(&s, &d, "child", Property::PaddingTop), "1px");
    assert_eq!(value(&s, &d, "child", Property::PaddingRight), "2px");
    assert_eq!(value(&s, &d, "child", Property::PaddingBottom), "3px");
    assert_eq!(value(&s, &d, "child", Property::PaddingLeft), "4px");
    assert_eq!(value(&s, &d, "child", Property::MarginLeft), "7px");
    assert_eq!(
        value(&s, &d, "grand", Property::FontFamily),
        "\"Space Sans\", serif"
    );
    assert_eq!(value(&s, &d, "grand", Property::Color), "#123456");
    assert_eq!(value(&s, &d, "grand", Property::BorderTopColor), "#123456");
    assert_eq!(value(&s, &d, "grand", Property::PaddingTop), "0px");
    assert_eq!(value(&s, &d, "grand", Property::Display), "inline");
    assert_eq!(value(&s, &d, "initial", Property::Color), "black");
    assert_eq!(value(&s, &d, "initial", Property::FontSize), "medium");
    assert_eq!(value(&s, &d, "initial", Property::Display), "inline");
    assert_eq!(value(&s, &d, "hidden", Property::Display), "none");
    assert_eq!(value(&s, &d, "hidden", Property::Visibility), "hidden");
}
#[test]
fn malformed_rules_at_rules_and_unsupported_values_never_partially_apply() {
    let d = doc("<p id=x>one</p><p id=y>two</p><div id=z>three</div>");
    let css = r#"
      @import url("https://invalid.example/path");
      @media all { #x {color:orange!important} @supports (display:grid) {#y{color:orange}} }
      #x, p:hover {color:blue!important}
      p {color:red;color:banana;width:5px;width:-1px;opacity:2;opacity:.5}
      p/**/.n {color:green}
      p/**/div {color:yellow}
      #z { background-color:rgb(10,20,30); color:unknown; }
      #y { color:blue; width:calc(
    "#;
    let s = css::compute(&d, &[css], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "x", Property::Color), "red");
    assert_eq!(value(&s, &d, "x", Property::Width), "5px");
    assert_eq!(value(&s, &d, "x", Property::Opacity), ".5");
    assert_eq!(value(&s, &d, "y", Property::Color), "blue");
    assert_eq!(
        value(&s, &d, "z", Property::BackgroundColor),
        "rgb(10,20,30)"
    );
    assert!(
        s.stats().skipped_at_rules >= 2
            && s.stats().ignored_rules >= 2
            && s.stats().ignored_declarations >= 3
    );
}
#[test]
fn stable_computation_over_html_chunking_and_stylesheet_order() {
    let bytes=b"<style>.a{color:blue} .a{font-size:12px}</style><main><p id=x class=a><b>hello</b></p></main>";
    let a = html::parse(bytes, html::Limits::default(), ScanMode::Scalar).unwrap();
    let mut p = html::Parser::new(html::Limits::default(), ScanMode::Auto).unwrap();
    for x in bytes.chunks(1) {
        p.push(x).unwrap();
    }
    let d = p.finish().unwrap();
    let extra = [".a{color:red}", "p{font-size:15px}"];
    let left = css::compute(&a, &extra, css::Limits::default()).unwrap();
    let right = css::compute(&d, &extra, css::Limits::default()).unwrap();
    assert_eq!(left, right);
    assert_eq!(value(&right, &d, "x", Property::Color), "red");
    assert_eq!(value(&right, &d, "x", Property::FontSize), "12px");
}
#[test]
fn repeated_records_share_style_and_unused_values_are_not_retained() {
    let mut source =
        String::from("<style>.card {color:blue;color:red}.unused {color:orange}</style>");
    for i in 0..500 {
        source.push_str(&format!("<article class=card id=x{i}>text</article>"));
    }
    let d = doc(&source);
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(s.style_id(by_id(&d, "x0")), s.style_id(by_id(&d, "x499")));
    assert!(s.stats().styled_elements > 500 && s.stats().unique_styles < 10);
    assert!(s.style_record_bytes() < 2000);
    assert_eq!(s.node_style_index_bytes(), d.nodes().len() * 4);
}
#[test]
fn limits_abort_without_partial_style_results() {
    let d = doc("<p id=x style='color:red'>x</p>");
    assert_eq!(
        css::compute(
            &d,
            &["p {color:blue}"],
            css::Limits {
                max_source_bytes: 12,
                ..Default::default()
            }
        ),
        Err(css::Error::Limit("source bytes"))
    );
    assert_eq!(
        css::compute(
            &d,
            &["p {color:blue}"],
            css::Limits {
                max_tokens: 4,
                ..Default::default()
            }
        ),
        Err(css::Error::Limit("tokens"))
    );
    assert_eq!(
        css::compute(
            &d,
            &["a b c {color:red}"],
            css::Limits {
                max_selector_parts: 2,
                ..Default::default()
            }
        ),
        Err(css::Error::Limit("selector parts"))
    );
    assert_eq!(
        css::compute(
            &d,
            &[],
            css::Limits {
                max_match_work: 20,
                ..Default::default()
            }
        ),
        Err(css::Error::Limit("selector/cascade work"))
    );
    assert_eq!(
        css::compute(
            &d,
            &[],
            css::Limits {
                max_styles: 1,
                ..Default::default()
            }
        ),
        Err(css::Error::Limit("unique styles"))
    );
}
#[test]
fn deterministic_malformed_css_fuzz_recovers_or_returns_bounded_error() {
    let d = doc("<main class=outer><p id=x class='card x'>a</p><p>z</p></main>");
    let alphabet = b"<>/&;=!#x012abcXYZ\r\n\x00\t'\" -{}[]():,.\\@%*^~|";
    let mut seed = 0x9e3779b97f4a7c15u64;
    let limits = css::Limits {
        max_source_bytes: 4096,
        max_tokens: 4096,
        max_token_bytes: 1024,
        max_match_work: 100_000,
        ..Default::default()
    };
    for n in 0..128usize {
        let mut data = String::new();
        for _ in 0..(n * 13 % 257) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            data.push(alphabet[(seed as usize) % alphabet.len()] as char);
        }
        let a = css::compute(&d, &[&data], limits);
        let b = css::compute(&d, &[&data], limits);
        assert_eq!(a, b, "case {n}");
    }
}

#[test]
fn rightmost_index_skips_irrelevant_rules_instead_of_all_pairs() {
    let mut source = String::new();
    for _ in 0..200 {
        source.push_str("<p class=hit>content</p>");
    }
    let d = doc(&source);
    let mut sheet = String::from(".hit { color: red }");
    for i in 0..1000 {
        sheet.push_str(&format!(".unmatched-{i} {{ color: blue }}"));
    }
    let s = css::compute(&d, &[&sheet], css::Limits::default()).unwrap();
    let stats = s.stats();
    assert_eq!(stats.indexed_selectors, 1001);
    assert_eq!(stats.candidate_checks, 200);
    assert_eq!(stats.matched_selectors, 200);
    assert!(stats.candidate_checks * 100 < stats.styled_elements * stats.indexed_selectors);
}

#[test]
fn simple_background_and_border_shorthands_feed_paint_longhands() {
    let d = doc("<article id=x>paint</article><article id=y>reset</article>");
    let css = "#x,#y {color:#333; background:#fff; border:1px solid rgb(10, 20, 30);} #x{border:3px nonsense;background:url(not-fetched)} #y{border-left:none;background:none}";
    let s = css::compute(&d, &[css], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "x", Property::BackgroundColor), "#fff");
    assert_eq!(value(&s, &d, "x", Property::BorderTopWidth), "1px");
    assert_eq!(value(&s, &d, "x", Property::BorderRightStyle), "solid");
    assert_eq!(
        value(&s, &d, "x", Property::BorderBottomColor),
        "rgb(10, 20, 30)"
    );
    assert_eq!(value(&s, &d, "y", Property::BorderLeftWidth), "medium");
    assert_eq!(value(&s, &d, "y", Property::BorderLeftStyle), "none");
    assert_eq!(value(&s, &d, "y", Property::BorderLeftColor), "#333");
    assert_eq!(value(&s, &d, "y", Property::BackgroundColor), "transparent");
}

#[test]
fn unsupported_media_non_css_and_disabled_embedded_sheets_are_not_applied() {
    let d = doc(
        r#"<style media="screen">p {color:red}</style><style media="print">p{color:blue!important}</style><style media="screen and (min-width:1px)">p{color:green!important}</style><style type="text/plain">p{color:orange!important}</style><style disabled>p{color:purple!important}</style><p id=x>screen</p>"#,
    );
    let s = css::compute(&d, &[], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "x", Property::Color), "red");
    assert_eq!(s.stats().skipped_style_elements, 4);
}
#[test]
fn long_exact_class_tokens_use_linear_budget_and_still_fail_closed() {
    let target = "a".repeat(128);
    let unmatched = "b".repeat(128);
    let classes = format!("{}\n{}\t{}", unmatched, "other ".repeat(90), target);
    let rule = format!(
        ".{target}{{color:red}} .{unmatched}.{target}{{padding:7px}} .{target}x{{color:blue}}"
    );
    let d = doc(&format!("<p id=x class='{classes}'>Text</p>"));
    let limits = css::Limits {
        max_match_work: 20_000,
        ..Default::default()
    };
    let s = css::compute(&d, &[&rule], limits).unwrap();
    assert_eq!(value(&s, &d, "x", Property::Color), "red");
    assert_eq!(value(&s, &d, "x", Property::PaddingTop), "7px");
    assert!(s.stats().match_work < 20_000);
    let too_many = doc(&format!("<p class='{classes}'>Text</p>").repeat(50));
    assert_eq!(
        css::compute(&too_many, &[&rule], limits).unwrap_err(),
        css::Error::Limit("selector/cascade work")
    );
}

#[test]
fn class_attribute_index_preserves_exact_compounds_ancestry_and_duplicates() {
    let d = doc(
        "<section class=ancestor><div id=a data-foo=one data-bar=two class='target needed target'>A<p id=child class=target>Child</p></div><p id=b class=target>B</p><p id=c class=other>C</p></section><p id=outside class='target needed'>Outside</p><p id=prefix class=targetish>Prefix</p>",
    );
    let sheet = ".target{color:blue}.target.needed{color:red}.target.target{padding:7px}.ancestor .target{margin-left:9px}.target .target{background:green}.target + .target{font-size:21px}.missing .target{color:orange}.target.required{color:purple}";
    let s = css::compute(&d, &[sheet], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "a", Property::Color), "red");
    assert_eq!(value(&s, &d, "child", Property::Color), "blue");
    assert_eq!(value(&s, &d, "b", Property::Color), "blue");
    assert_eq!(value(&s, &d, "outside", Property::Color), "red");
    assert_eq!(value(&s, &d, "prefix", Property::Color), "black");
    assert_eq!(value(&s, &d, "a", Property::PaddingTop), "7px");
    assert_eq!(value(&s, &d, "a", Property::MarginLeft), "9px");
    assert_eq!(value(&s, &d, "outside", Property::MarginLeft), "0px");
    assert_eq!(value(&s, &d, "child", Property::BackgroundColor), "green");
    assert_eq!(value(&s, &d, "a", Property::BackgroundColor), "transparent");
    assert_eq!(value(&s, &d, "b", Property::FontSize), "21px");
    assert_ne!(value(&s, &d, "outside", Property::FontSize), "21px");
    let queried = css::query_basic(&d, ".target", 32).unwrap().unwrap();
    assert_eq!(queried.len(), 4);
    assert!(!queried.contains(&by_id(&d, "prefix")));
}

#[test]
fn flat_negation_restores_real_static_selector_patterns() {
    let d = doc(
        "<body><div class=help><details open><summary id=summary>Summary</summary><p id=answer>Answer</p></details></div><div class=pilot-dialog><label id=visible>Visible</label><label id=hidden hidden>Hidden</label></div><div id=pilot><button id=first>First</button><button id=second>Second</button></div><div id=panel><input id=text type=text><input id=check type=checkbox><textarea id=area>Text</textarea><select id=select><option>One</option></select></div></body>",
    );
    // These are small original declarations exercising selector shapes observed
    // in the actual captured SpaceCorps Mods stylesheets.
    let sheet = ".help details > :not(summary){margin-left:42px;color:navy}.pilot-dialog label:not([hidden]){display:block;margin-top:12px}body:not(.workshop) #pilot{min-width:54px}body:not(.workshop) #pilot button+button{display:none}#panel input:not([type=checkbox]),#panel textarea,#panel select{width:100%;display:block}";
    let s = css::compute(&d, &[sheet], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "answer", Property::MarginLeft), "42px");
    assert_ne!(value(&s, &d, "summary", Property::MarginLeft), "42px");
    assert_eq!(value(&s, &d, "answer", Property::Color), "navy");
    assert_eq!(value(&s, &d, "visible", Property::MarginTop), "12px");
    assert_eq!(value(&s, &d, "hidden", Property::Display), "none");
    assert_eq!(value(&s, &d, "pilot", Property::MinWidth), "54px");
    assert_ne!(value(&s, &d, "first", Property::Display), "none");
    assert_eq!(value(&s, &d, "second", Property::Display), "none");
    for id in ["text", "area", "select"] {
        assert_eq!(value(&s, &d, id, Property::Width), "100%");
    }
    assert_ne!(value(&s, &d, "check", Property::Width), "100%");
    let out = space_browser::layout::layout(
        &d,
        &s,
        space_browser::layout::Viewport {
            width: 411,
            height: 587,
        },
        Default::default(),
    )
    .unwrap();
    let text: Vec<_> = out
        .commands()
        .iter()
        .filter_map(|c| match c.kind {
            space_browser::layout::DrawKind::Text { content, .. } => out.text(content),
            _ => None,
        })
        .collect();
    assert!(text.contains(&"Answer"));
    assert!(text.contains(&"First"));
    assert!(!text.contains(&"Second"));
}

#[test]
fn negation_compound_specificity_and_sibling_context() {
    let d = doc(
        "<section><p id=first class='x y skip' data-state=ON>First</p><!--gap--><p id=second class='x y skip' data-state=off>Second</p><p id=third class='x y'>Third</p></section><div id=other class='x y'>Other</div>",
    );
    let sheet = "p:not(.skip[data-state=on i]){padding-left:12px}p:not(:first-child){margin-left:9px}.x:not(#missing){color:red}.x.y{color:blue}.x:not(p){font-size:21px}.x.y{font-size:18px}:not(*){width:99px}";
    let s = css::compute(&d, &[sheet], css::Limits::default()).unwrap();
    assert_ne!(value(&s, &d, "first", Property::PaddingLeft), "12px");
    assert_eq!(value(&s, &d, "second", Property::PaddingLeft), "12px");
    assert_eq!(value(&s, &d, "third", Property::PaddingLeft), "12px");
    assert_ne!(value(&s, &d, "first", Property::MarginLeft), "9px");
    assert_eq!(value(&s, &d, "second", Property::MarginLeft), "9px");
    assert_eq!(value(&s, &d, "other", Property::Color), "red");
    assert_eq!(value(&s, &d, "other", Property::FontSize), "18px");
    assert_ne!(value(&s, &d, "other", Property::Width), "99px");
    assert_eq!(css::query_basic(&d, "p:not(.skip)", 32).unwrap(), None);
}

#[test]
fn unsupported_negation_invalidates_entire_list_and_bounds_inner_work() {
    let d = doc("<p id=x class=a>Text</p>");
    for invalid in [
        "p:not()",
        "p:not(.a,.b)",
        "p:not(.a .b)",
        "p:not(.a>.b)",
        "p:not(:not(.a))",
        "p:not(:hover)",
        "p:not (.a)",
        "p:not/**/(.a)",
        "p:not([class])junk",
        "p:not(::before)",
    ] {
        let sheet = format!("p{{color:green}} #x,{invalid}{{color:red!important}}");
        let s = css::compute(&d, &[&sheet], css::Limits::default()).unwrap();
        assert_eq!(value(&s, &d, "x", Property::Color), "green", "{invalid}");
    }
    assert_eq!(
        css::compute(
            &d,
            &[".a:not(.b.c){color:red}"],
            css::Limits {
                max_simple_selectors: 3,
                ..Default::default()
            }
        )
        .unwrap_err(),
        css::Error::Limit("simple selectors")
    );
    let sheet = "p:not([class*=unmatched]){color:red}";
    let baseline = css::compute(&d, &[sheet], css::Limits::default()).unwrap();
    assert_eq!(
        css::compute(
            &d,
            &[sheet],
            css::Limits {
                max_match_work: baseline.stats().match_work - 1,
                ..Default::default()
            }
        )
        .unwrap_err(),
        css::Error::Limit("selector/cascade work")
    );
}

#[test]
fn actual_duplicate_id_style_and_class_key_keep_winners_and_negation_backtracking() {
    let d = doc(
        "<main class=root><section class='parent skip'><section class=parent><p ID=first id=second STYLE='color:green' style='color:red' class='hit other hit'>First</p><p id=b class='hit other skip'>B</p><p id=c class='HIT other'>C</p></section></section></main>",
    );
    let sheet = "#first{padding:7px}#second{padding:99px}.root .parent:not(.skip) .hit.other:not(.skip){background:blue}.hit.hit{margin-left:9px}.hit:not(.other){font-size:99px}.hit:not(.skip) + .hit{font-size:21px}";
    let s = css::compute(&d, &[sheet], css::Limits::default()).unwrap();
    assert_eq!(value(&s, &d, "first", Property::Color), "green");
    assert_eq!(value(&s, &d, "first", Property::PaddingTop), "7px");
    assert_eq!(value(&s, &d, "first", Property::BackgroundColor), "blue");
    assert_eq!(value(&s, &d, "first", Property::MarginLeft), "9px");
    assert_ne!(value(&s, &d, "first", Property::FontSize), "99px");
    assert_eq!(value(&s, &d, "b", Property::FontSize), "21px");
    assert_eq!(value(&s, &d, "b", Property::BackgroundColor), "transparent");
    assert_eq!(value(&s, &d, "c", Property::BackgroundColor), "transparent");
}
