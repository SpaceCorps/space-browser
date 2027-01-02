use space_browser::html::{
    self, Attribute, Error, Limits, NodeKind, Parser, ScanMode, Token, Tokenizer,
};

fn token_chunks(
    input: &[u8],
    chunk: usize,
    mode: ScanMode,
    limits: Limits,
) -> Result<(Vec<Token>, html::Stats), Error> {
    let mut t = Tokenizer::new(limits, mode)?;
    let mut tokens = Vec::new();
    let mut sink = |token| {
        tokens.push(token);
        Ok(())
    };
    for bytes in input.chunks(chunk) {
        t.push(bytes, &mut sink)?;
    }
    t.finish(&mut sink)?;
    Ok((tokens, t.stats()))
}
fn dom_chunks(
    input: &[u8],
    chunk: usize,
    mode: ScanMode,
    limits: Limits,
) -> Result<html::Document, Error> {
    let mut p = Parser::new(limits, mode)?;
    for bytes in input.chunks(chunk) {
        p.push(bytes)?;
    }
    p.finish()
}
fn attr(name: &str, value: &str) -> Attribute {
    Attribute {
        name: name.into(),
        value: value.into(),
    }
}
fn text(tokens: &[Token]) -> String {
    tokens
        .iter()
        .filter_map(|t| {
            if let Token::Text(s) = t {
                Some(s.as_str())
            } else {
                None
            }
        })
        .collect()
}
#[test]
fn attributes_quotes_dupes_void_and_incomplete_markup() {
    let src =
        b"<A A=first a=second q='x > y' data-k=bare/><img SRC=x /><B disabled>tail</b><unfinished";
    let (tokens, stats) = token_chunks(src, 1, ScanMode::Auto, Limits::default()).unwrap();
    assert_eq!(
        tokens,
        vec![
            Token::StartTag {
                name: "a".into(),
                attributes: vec![
                    attr("a", "first"),
                    attr("q", "x > y"),
                    attr("data-k", "bare/")
                ],
                self_closing: false
            },
            Token::StartTag {
                name: "img".into(),
                attributes: vec![attr("src", "x")],
                self_closing: true
            },
            Token::StartTag {
                name: "b".into(),
                attributes: vec![attr("disabled", "")],
                self_closing: false
            },
            Token::Text("tail".into()),
            Token::EndTag { name: "b".into() },
        ]
    );
    assert!(stats.recoveries >= 2);
}
#[test]
fn official_named_numeric_and_ambiguous_attribute_references() {
    let src=b"<a href='?x=&notit;&amp;y=&ampz&copy; &#128; &#xD800; &#0;'>&CounterClockwiseContourIntegral; &NotEqualTilde; &notit; &amp &#65; &#x1F680; &#999999999999999999999999; &unknown;</a>";
    let (tokens, _) = token_chunks(src, 2, ScanMode::Scalar, Limits::default()).unwrap();
    assert!(
        matches!(&tokens[0],Token::StartTag{attributes,..} if attributes[0].value=="?x=&notit;&y=&ampz\u{a9} \u{20ac} \u{fffd} \u{fffd}")
    );
    assert_eq!(
        text(&tokens),
        "\u{2233} \u{2242}\u{338} \u{ac}it; & A \u{1f680} \u{fffd} &unknown;"
    );
}
#[test]
fn raw_text_rcdata_comments_doctype_and_plaintext() {
    let src=b"<!DOCTYPE html PUBLIC 'abc' 'def'><!--ok--!><?foo><!bogus><TITLE>a &amp; <b></TITLE><script>if(a<3 && b>2) fake('</scriptX>');</ScRiPt ><style>x&amp;y</style><plaintext><i>&amp;";
    let (tokens, _) = token_chunks(src, 1, ScanMode::Auto, Limits::default()).unwrap();
    assert!(
        matches!(&tokens[0],Token::Doctype(d) if d.name=="html"&&d.public_id.as_deref()==Some("abc")&&d.system_id.as_deref()==Some("def")&&!d.force_quirks)
    );
    assert_eq!(
        &tokens[1..4],
        &[
            Token::Comment("ok".into()),
            Token::Comment("?foo".into()),
            Token::Comment("bogus".into())
        ]
    );
    assert_eq!(
        text(&tokens),
        "a & <b>if(a<3 && b>2) fake('</scriptX>');x&amp;y<i>&amp;"
    );
    assert!(tokens.contains(&Token::EndTag {
        name: "script".into()
    }));
    assert!(
        !tokens
            .iter()
            .any(|t| matches!(t,Token::StartTag{name,..} if name=="b"||name=="i"))
    );
}
#[test]
fn utf8_invalid_crlf_and_every_network_chunk_boundary_are_identical() {
    let mut src = Vec::from(&b"<!doctype html><TITLE>"[..]);
    src.extend_from_slice("🛰️&NotEqualTilde;\r\nПривет".as_bytes());
    src.extend_from_slice(&[0, 0xf0, 0x9f, 0x92, b'x', 0xe0, 0x80, 0x80, 13, 13, 10]);
    src.extend_from_slice(b"</title><p a='x\r\ny &amp;\x00'>ok<!-- hi -->");
    let limits = Limits {
        text_chunk_bytes: 7,
        ..Default::default()
    };
    let baseline = token_chunks(&src, src.len(), ScanMode::Scalar, limits).unwrap();
    let body = dom_chunks(&src, src.len(), ScanMode::Scalar, limits).unwrap();
    assert!(body.validate_links());
    assert!(baseline.1.invalid_utf8 > 0);
    for chunk in 1..=src.len() {
        assert_eq!(
            token_chunks(&src, chunk, ScanMode::Auto, limits).unwrap(),
            baseline,
            "token chunk {chunk}"
        );
        assert_eq!(
            dom_chunks(&src, chunk, ScanMode::Auto, limits).unwrap(),
            body,
            "DOM chunk {chunk}"
        );
    }
}
#[test]
fn arena_tree_has_implied_structure_optional_closures_and_ordered_links() {
    let src=b"  <!doctype html><title>A &amp; B</title><p id=x>Hello<br>World<div>Next</div><ul><li>A<li>B</ul><table><tr><td>A<td>B</table>";
    let doc = html::parse(src, Limits::default(), ScanMode::Auto).unwrap();
    assert!(doc.validate_links());
    assert_eq!(doc.children(doc.root()).count(), 2);
    assert_eq!(doc.text_content(doc.head()).unwrap(), "A & B");
    assert_eq!(doc.text_content(doc.body()).unwrap(), "HelloWorldNextABAB");
    let body_names: Vec<_> = doc
        .children(doc.body())
        .filter_map(|id| match &doc.node(id).unwrap().kind {
            NodeKind::Element { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(body_names, ["p", "div", "ul", "table"]);
    let table = doc.first_element("table").unwrap();
    let tbody = doc.children(table).next().unwrap();
    assert!(matches!(&doc.node(tbody).unwrap().kind,NodeKind::Element{name,..} if name=="tbody"));
    let tr = doc.children(tbody).next().unwrap();
    assert_eq!(doc.children(tr).count(), 2);
    let list = doc.first_element("ul").unwrap();
    assert_eq!(doc.children(list).count(), 2);
}
#[test]
fn implied_whitespace_is_stable_across_text_batch_sizes() {
    let src = b"    hello <p>there";
    let small = html::parse(
        src,
        Limits {
            text_chunk_bytes: 4,
            ..Default::default()
        },
        ScanMode::Scalar,
    )
    .unwrap();
    let large = html::parse(src, Limits::default(), ScanMode::Auto).unwrap();
    assert_eq!(
        small.text_content(small.body()),
        large.text_content(large.body())
    );
    assert_eq!(large.text_content(large.body()).unwrap(), "hello there");
}
#[test]
fn strict_resource_limits_and_poisoning_prevent_partial_document_use() {
    let mut t = Tokenizer::new(
        Limits {
            max_input_bytes: 3,
            ..Default::default()
        },
        ScanMode::Auto,
    )
    .unwrap();
    let mut sink = |_| Ok(());
    t.push(b"abc", &mut sink).unwrap();
    assert_eq!(t.push(b"x", &mut sink), Err(Error::Limit("input bytes")));
    assert_eq!(t.finish(&mut sink), Err(Error::Poisoned));
    assert_eq!(
        html::parse(
            b"<p a=1 a=2>",
            Limits {
                max_attributes: 1,
                ..Default::default()
            },
            ScanMode::Scalar
        ),
        Err(Error::Limit("attributes per tag"))
    );
    assert_eq!(
        html::parse(
            b"<long-tag-name>",
            Limits {
                max_token_bytes: 5,
                ..Default::default()
            },
            ScanMode::Scalar
        ),
        Err(Error::Limit("tag bytes"))
    );
    assert_eq!(
        html::parse(
            b"<p>x",
            Limits {
                max_nodes: 4,
                ..Default::default()
            },
            ScanMode::Auto
        ),
        Err(Error::Limit("DOM nodes"))
    );
    assert_eq!(
        html::parse(
            b"<p><span>",
            Limits {
                max_depth: 3,
                ..Default::default()
            },
            ScanMode::Auto
        ),
        Err(Error::Limit("open element depth"))
    );
    assert_eq!(
        html::parse(
            b"much larger body",
            Limits {
                max_dom_bytes: 15,
                ..Default::default()
            },
            ScanMode::Auto
        ),
        Err(Error::Limit("DOM payload bytes"))
    );
    let mut p = Parser::new(
        Limits {
            max_token_bytes: 12,
            ..Default::default()
        },
        ScanMode::Scalar,
    )
    .unwrap();
    assert_eq!(
        p.push(b"<!--xxxxxxxxxxxxxxxx"),
        Err(Error::Limit("comment or doctype bytes"))
    );
    assert_eq!(p.finish(), Err(Error::Poisoned));
}
#[test]
fn long_numeric_reference_does_not_accumulate_unbounded_digits() {
    let mut src = b"&#".to_vec();
    src.extend(std::iter::repeat_n(b'9', 100_000));
    src.push(b';');
    let (tokens, _) = token_chunks(
        &src,
        17,
        ScanMode::Auto,
        Limits {
            max_token_bytes: 16,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(text(&tokens), "\u{fffd}");
}
#[test]
fn malformed_random_bytes_never_panic_and_scalar_simd_match() {
    let alphabet = b"<>/&;=!#x012abcXYZ\r\n\x00\t\xff\xf0\x80'\" -";
    let mut seed = 0x9e3779b97f4a7c15u64;
    let limits = Limits {
        text_chunk_bytes: 11,
        max_token_bytes: 1024,
        max_depth: 64,
        max_nodes: 4096,
        ..Default::default()
    };
    for n in 0..192usize {
        let mut data = Vec::new();
        for _ in 0..(n * 19 % 513) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            data.push(alphabet[(seed as usize) % alphabet.len()]);
        }
        let a = dom_chunks(&data, data.len().max(1), ScanMode::Scalar, limits);
        let b = dom_chunks(&data, (n % 17) + 1, ScanMode::Auto, limits);
        assert_eq!(a, b, "case {n}");
        if let Ok(doc) = a {
            assert!(doc.validate_links());
        }
        assert_eq!(
            token_chunks(&data, 1, ScanMode::Scalar, limits),
            token_chunks(&data, 31, ScanMode::Auto, limits),
            "token case {n}"
        );
    }
}

#[test]
fn arena_links_use_compact_niche_and_rare_doctype_payload_is_boxed() {
    assert_eq!(std::mem::size_of::<html::NodeId>(), 4);
    assert_eq!(std::mem::size_of::<Option<html::NodeId>>(), 4);
    assert_eq!(html::NodeId::ROOT.index(), 0);
    assert!(html::NodeId::from_index(u32::MAX).is_none());
    #[cfg(target_pointer_width = "64")]
    assert!(std::mem::size_of::<html::Node>() <= 80);
}

#[test]
fn utf8_bom_and_first_preformatted_linefeed_are_stream_stable() {
    let src = "\u{feff}<pre>\r\nHello</pre><textarea>\n&amp; text</textarea><p>\u{feff}retained";
    let expected = html::parse(src.as_bytes(), Limits::default(), ScanMode::Scalar).unwrap();
    let actual = dom_chunks(src.as_bytes(), 1, ScanMode::Auto, Limits::default()).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(
        actual
            .text_content(actual.first_element("pre").unwrap())
            .unwrap(),
        "Hello"
    );
    assert_eq!(
        actual
            .text_content(actual.first_element("textarea").unwrap())
            .unwrap(),
        "& text"
    );
    assert!(
        actual
            .text_content(actual.first_element("p").unwrap())
            .unwrap()
            .starts_with('\u{feff}')
    );
}

fn node_with_id(doc: &html::Document, value: &str) -> html::NodeId {
    let index = doc.nodes().iter().position(|n| matches!(&n.kind, NodeKind::Element { attributes, .. } if attributes.iter().any(|a| a.name == "id" && a.value == value))).unwrap();
    html::NodeId::from_index(index as u32).unwrap()
}
fn element_name(doc: &html::Document, id: html::NodeId) -> &str {
    match &doc.node(id).unwrap().kind {
        NodeKind::Element { name, .. } => name,
        _ => panic!("expected element"),
    }
}

#[test]
fn table_foster_parenting_preserves_dom_order_and_cells_across_chunks() {
    // Whitespace before a non-space character is fostered with the entire run;
    // whitespace alone in a table/row group stays in that structure.
    let src = b"<div id=host>Before<table> \nOutside<p id=foster>Foster<span> child</span><tr> \n<td id=cell>Cell</td></tr>\nAfter</table><p id=end>End</p></div>";
    let doc = dom_chunks(
        src,
        src.len(),
        ScanMode::Scalar,
        Limits {
            text_chunk_bytes: 5,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(doc.validate_links());
    let host = node_with_id(&doc, "host");
    let foster = node_with_id(&doc, "foster");
    let cell = node_with_id(&doc, "cell");
    let table = doc.first_element("table").unwrap();
    assert_eq!(doc.node(foster).unwrap().parent, Some(host));
    assert_eq!(
        element_name(&doc, doc.node(cell).unwrap().parent.unwrap()),
        "tr"
    );
    assert_eq!(doc.text_content(foster).as_deref(), Some("Foster child"));
    let children: Vec<_> = doc.children(host).collect();
    assert_eq!(children.len(), 5);
    assert!(
        matches!(&doc.node(children[0]).unwrap().kind, NodeKind::Text(s) if s == "Before \nOutside")
    );
    assert_eq!(children[1], foster);
    assert!(matches!(&doc.node(children[2]).unwrap().kind, NodeKind::Text(s) if s == "\nAfter"));
    assert_eq!(children[3], table);
    assert_eq!(children[4], node_with_id(&doc, "end"));
    assert!(
        children.windows(2).all(|w| w[0] < w[1]),
        "arena order follows exposed DOM"
    );
    for width in 1..=src.len() {
        let other = dom_chunks(
            src,
            width,
            ScanMode::Auto,
            Limits {
                text_chunk_bytes: 5,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(doc, other, "stream chunk {width}");
    }
    for text_chunk_bytes in [4, 7, 32, 1024] {
        let other = html::parse(
            src,
            Limits {
                text_chunk_bytes,
                ..Default::default()
            },
            ScanMode::Auto,
        )
        .unwrap();
        assert_eq!(doc.nodes(), other.nodes(), "text batch {text_chunk_bytes}");
        assert_eq!(doc.payload_bytes(), other.payload_bytes());
    }
}

#[test]
fn foster_nested_table_and_predecessor_updates_do_not_reorder_normal_cells() {
    let src=b"<div id=outer><table id=outertable><tr><td id=parent><table id=inner>text<p id=innerfoster>Inside</p><tr><td>inner cell</td></tr></table>tail</td></tr><div id=outerfoster>Outside</div></table>after</div>";
    let doc = html::parse(src, Limits::default(), ScanMode::Scalar).unwrap();
    assert!(doc.validate_links());
    assert_eq!(
        doc.node(node_with_id(&doc, "innerfoster")).unwrap().parent,
        Some(node_with_id(&doc, "parent"))
    );
    assert_eq!(
        doc.node(node_with_id(&doc, "outerfoster")).unwrap().parent,
        Some(node_with_id(&doc, "outer"))
    );
    assert_eq!(
        doc.node(node_with_id(&doc, "inner")).unwrap().parent,
        Some(node_with_id(&doc, "parent"))
    );
    assert_eq!(
        doc,
        dom_chunks(src, 1, ScanMode::Auto, Limits::default()).unwrap()
    );
}

#[test]
fn modern_select_specific_scope_rules_preserve_custom_content() {
    let src=b"<select id=s><div id=custom>Custom</div><optgroup id=g><option id=first>One<option id=second>Two<hr id=separator><optgroup id=g2><option>Third</optgroup><input id=field><p id=after>After<select id=s2><option>One<select id=ignored><p id=end>End";
    let doc = html::parse(src, Limits::default(), ScanMode::Scalar).unwrap();
    assert!(doc.validate_links());
    let parent = |id| doc.node(node_with_id(&doc, id)).unwrap().parent;
    assert_eq!(parent("custom"), Some(node_with_id(&doc, "s")));
    assert_eq!(parent("first"), Some(node_with_id(&doc, "g")));
    assert_eq!(parent("second"), Some(node_with_id(&doc, "g")));
    assert_eq!(parent("separator"), Some(node_with_id(&doc, "s")));
    assert_eq!(parent("g2"), Some(node_with_id(&doc, "s")));
    assert_eq!(parent("field"), Some(doc.body()));
    assert_eq!(parent("after"), Some(doc.body()));
    assert!(!doc.nodes().iter().any(|n|matches!(&n.kind,NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id" && a.value=="ignored"))));
    assert_eq!(parent("end"), Some(doc.body()));
    assert_eq!(
        doc,
        dom_chunks(src, 1, ScanMode::Auto, Limits::default()).unwrap()
    );
}

#[test]
fn table_text_and_fostered_nodes_keep_original_dom_budgets() {
    let input = format!("<table>{}</table>", " ".repeat(512));
    let limits = Limits {
        max_dom_bytes: 128,
        text_chunk_bytes: 4,
        ..Default::default()
    };
    assert!(matches!(
        dom_chunks(input.as_bytes(), 1, ScanMode::Auto, limits),
        Err(Error::Limit("DOM payload bytes"))
    ));
    let input = b"<table><p>A</p><p>B</p><p>C</p></table>";
    let limits = Limits {
        max_nodes: 7,
        ..Default::default()
    };
    assert!(matches!(
        html::parse(input, limits, ScanMode::Auto),
        Err(Error::Limit("DOM nodes"))
    ));
    let many = format!(
        "<div>{}<table>{}</table></div>",
        "<i>x</i>".repeat(1000),
        "<p>x</p>".repeat(1000)
    );
    let doc = html::parse(many.as_bytes(), Limits::default(), ScanMode::Auto).unwrap();
    assert!(doc.validate_links());
    let outer = doc.first_element("div").unwrap();
    assert_eq!(doc.children(outer).count(), 2001);
    assert_eq!(doc.children(outer).last(), doc.first_element("table"));
}

#[test]
fn fostered_document_order_drives_actual_style_source_order() {
    // The later source tag is fostered before the table. The cascade must follow
    // exposed document order rather than the temporary allocation order.
    let src = b"<table><tr><td><p id=inside>Cell</p><style>#target{color:red}</style></td></tr><div><p id=outside>Outside</p><style>#target{color:green}</style></div></table><p id=target>Target";
    let doc = html::parse(src, Limits::default(), ScanMode::Scalar).unwrap();
    assert!(doc.validate_links());
    assert_eq!(doc.first_element("p"), Some(node_with_id(&doc, "outside")));
    let style =
        space_browser::css::compute(&doc, &[], space_browser::css::Limits::default()).unwrap();
    assert_eq!(
        style.get(
            node_with_id(&doc, "target"),
            space_browser::css::Property::Color
        ),
        Some("red")
    );
}

#[test]
fn structured_malformed_table_sequence_keeps_links_and_chunk_parity() {
    let parts = [
        "<table>",
        "</table>",
        "<tr>",
        "<td>",
        "</tr>",
        "</td>",
        "<tbody>",
        "</tbody>",
        "<p>",
        "</p>",
        "<div>",
        "</div>",
        "<select>",
        "</select>",
        "<option>",
        "<hr>",
        " text ",
        " \n ",
        "<!--note-->",
        "<style>p{color:red}</style>",
    ];
    let mut random = 7u32;
    let limits = Limits {
        max_depth: 32,
        max_nodes: 512,
        max_dom_bytes: 8192,
        text_chunk_bytes: 7,
        ..Default::default()
    };
    for _ in 0..300 {
        let mut text = String::from("<table>");
        for _ in 0..48 {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            text.push_str(parts[((random >> 16) as usize) % parts.len()]);
        }
        let a = html::parse(text.as_bytes(), limits, ScanMode::Scalar);
        let b = dom_chunks(text.as_bytes(), 3, ScanMode::Auto, limits);
        assert_eq!(a, b, "{text}");
        match a {
            Ok(doc) => assert!(doc.validate_links(), "{text}"),
            Err(Error::Limit(_)) => {}
            Err(e) => panic!("unexpected {e}: {text}"),
        }
    }
}

fn formatting_element_name(doc: &html::Document, node: html::NodeId) -> &str {
    match &doc.node(node).unwrap().kind {
        NodeKind::Element { name, .. } => name,
        _ => panic!("expected element"),
    }
}

#[test]
fn ordinary_formatting_reconstruction_appends_suffix_with_actual_parent_and_attributes() {
    let source = b"<p><b><i class=accent title='note'>One</b><!--not reconstructed--><span id=x>Two</span></i>Three</p>";
    let doc = html::parse(source, Limits::default(), ScanMode::Scalar).unwrap();
    assert!(doc.validate_links());
    let p = doc.first_element("p").unwrap();
    let children: Vec<_> = doc.children(p).collect();
    assert_eq!(children.len(), 4);
    let b = children[0];
    assert_eq!(formatting_element_name(&doc, b), "b");
    let original = doc.children(b).next().unwrap();
    assert_eq!(formatting_element_name(&doc, original), "i");
    assert_eq!(doc.text_content(original).as_deref(), Some("One"));
    assert!(
        matches!(&doc.node(children[1]).unwrap().kind, NodeKind::Comment(s) if s == "not reconstructed")
    );
    let reconstructed = children[2];
    assert_eq!(formatting_element_name(&doc, reconstructed), "i");
    assert_ne!(original, reconstructed);
    let NodeKind::Element {
        attributes: original_attrs,
        ..
    } = &doc.node(original).unwrap().kind
    else {
        panic!("expected original formatting element");
    };
    let NodeKind::Element {
        attributes: reconstructed_attrs,
        ..
    } = &doc.node(reconstructed).unwrap().kind
    else {
        panic!("expected reconstructed formatting element");
    };
    assert_eq!(original_attrs, reconstructed_attrs);
    let x = node_with_id(&doc, "x");
    assert_eq!(doc.node(x).unwrap().parent, Some(reconstructed));
    assert_eq!(doc.text_content(reconstructed).as_deref(), Some("Two"));
    assert!(matches!(&doc.node(children[3]).unwrap().kind, NodeKind::Text(s) if s == "Three"));
    for step in 1..=source.len() {
        assert_eq!(
            doc,
            dom_chunks(source, step, ScanMode::Auto, Limits::default()).unwrap()
        );
    }
    let source = "<p><b><i>Å</b>é🚀</i>尾</p>".as_bytes();
    let scalar = html::parse(source, Limits::default(), ScanMode::Scalar).unwrap();
    assert_eq!(
        scalar,
        dom_chunks(source, 1, ScanMode::Auto, Limits::default()).unwrap()
    );
    let p = scalar.first_element("p").unwrap();
    assert_eq!(scalar.text_content(p).as_deref(), Some("Åé🚀尾"));
}

#[test]
fn formatting_orphan_end_and_noah_equal_attribute_set_keep_only_active_entries() {
    let source = b"<p><b><i>A</p></i><span id=x>B</span></b>C";
    let doc = html::parse(source, Limits::default(), ScanMode::Auto).unwrap();
    let x = node_with_id(&doc, "x");
    let parent = doc.node(x).unwrap().parent.unwrap();
    assert_eq!(formatting_element_name(&doc, parent), "b");
    assert_eq!(doc.node(parent).unwrap().parent, Some(doc.body()));
    assert_eq!(doc.text_content(parent).as_deref(), Some("B"));
    assert_eq!(doc.text_content(doc.body()).as_deref(), Some("ABC"));

    let source = b"<p><b id=a title=x><b title=x id=a><b id=a title=x><b title=x id=a>A</p>B";
    let doc = html::parse(source, Limits::default(), ScanMode::Auto).unwrap();
    assert!(doc.validate_links());
    let p = doc.first_element("p").unwrap();
    let mut current = doc.children(p).next().unwrap();
    for _ in 0..4 {
        assert_eq!(formatting_element_name(&doc, current), "b");
        current = doc.children(current).next().unwrap();
    }
    assert!(matches!(&doc.node(current).unwrap().kind, NodeKind::Text(s) if s == "A"));
    current = doc.children(doc.body()).last().unwrap();
    for _ in 0..3 {
        assert_eq!(formatting_element_name(&doc, current), "b");
        current = doc.children(current).next().unwrap();
    }
    assert!(matches!(&doc.node(current).unwrap().kind, NodeKind::Text(s) if s == "B"));

    let doc = html::parse(
        b"<p><b><i>Valid</i></b>Tail</p>",
        Limits::default(),
        ScanMode::Auto,
    )
    .unwrap();
    assert_eq!(
        doc.nodes()
            .iter()
            .filter(|n| matches!(&n.kind, NodeKind::Element { name, .. } if name == "i"))
            .count(),
        1
    );
    assert_eq!(
        doc.text_content(doc.first_element("p").unwrap()).as_deref(),
        Some("ValidTail")
    );
}

#[test]
fn formatting_protected_incoming_and_open_contexts_do_not_reconstruct_or_clone() {
    // The old unclosed i must never be reconstructed across newly opened
    // anchors, controls, resources, hidden/unknown/foreign contexts or raw text.
    for barrier in [
        "<a href='https://example.test/'>X</a>",
        "<input value='private'>",
        "<img src='https://example.test/a.png'>",
        "<span hidden>Hidden</span>",
        "<span contenteditable>Editable</span>",
        "<span style='display:none'>Hidden</span>",
        "<svg><g>Foreign</g></svg>",
        "<unknown>Unknown</unknown>",
        "<script>const text = '<i>';</script>",
        "<textarea>Literal &amp; text</textarea>",
        "<select><option>Choice</select>",
        "<form><input></form>",
        "<table><tr><td>Cell</td></tr></table>",
        "<body hidden>",
        "<html contenteditable>",
    ] {
        let source = format!("<p><b><i>A</b>{barrier}<span id=x>B</span></i></p>");
        let doc = html::parse(source.as_bytes(), Limits::default(), ScanMode::Scalar).unwrap();
        assert!(doc.validate_links(), "{barrier}");
        let x = node_with_id(&doc, "x");
        assert_ne!(
            formatting_element_name(&doc, doc.node(x).unwrap().parent.unwrap()),
            "i",
            "{barrier}"
        );
        assert_eq!(
            doc.nodes()
                .iter()
                .filter(|n| matches!(&n.kind, NodeKind::Element { name, .. } if name == "i"))
                .count(),
            1,
            "{barrier}"
        );
        assert_eq!(
            doc,
            dom_chunks(source.as_bytes(), 3, ScanMode::Auto, Limits::default()).unwrap(),
            "{barrier}"
        );
    }
    for source in [
        "<html hidden><body><p><b><i>A</b><span id=x>B</span></i></p>",
        "<body contenteditable><p><b><i>A</b><span id=x>B</span></i></p>",
        "<p><b><i hidden>A</b><span id=x>B</span></i></p>",
        "<p><b><i style='display:none'>A</b><span id=x>B</span></i></p>",
        "<p><b><i data-unmodeled='value'>A</b><span id=x>B</span></i></p>",
        "<div hidden><p><b><i>A</b><span id=x>B</span></i></p></div>",
        "<form><p><b><i>A</b><span id=x>B</span></i></p></form>",
    ] {
        let doc = html::parse(source.as_bytes(), Limits::default(), ScanMode::Auto).unwrap();
        let x = node_with_id(&doc, "x");
        assert_ne!(
            formatting_element_name(&doc, doc.node(x).unwrap().parent.unwrap()),
            "i",
            "{source}"
        );
        assert_eq!(
            doc.nodes()
                .iter()
                .filter(|n| matches!(&n.kind, NodeKind::Element { name, .. } if name == "i"))
                .count(),
            1,
            "{source}"
        );
    }

    // Furthest-block handling is deliberately not implemented. Keep the
    // existing tree rather than pretending this is the full adoption agency.
    let doc = html::parse(
        b"<b><p id=x>One</b>Two</p>",
        Limits::default(),
        ScanMode::Auto,
    )
    .unwrap();
    let x = node_with_id(&doc, "x");
    assert_eq!(
        formatting_element_name(&doc, doc.node(x).unwrap().parent.unwrap()),
        "b"
    );
    assert!(doc.validate_links());
}

#[test]
fn formatting_reconstruction_preserves_node_depth_payload_and_work_limits() {
    let source = b"<p><b><i>A</b>B";
    let limits = Limits {
        max_nodes: 8,
        ..Default::default()
    };
    let mut p = Parser::new(limits, ScanMode::Auto).unwrap();
    // The trailing B may be buffered until finish; an explicit end tag forces it out.
    let source = [source.as_slice(), b"</p>"].concat();
    assert_eq!(p.push(&source), Err(Error::Limit("DOM nodes")));
    assert_eq!(p.push(b"ignored"), Err(Error::Poisoned));

    let limits = Limits {
        max_depth: 5,
        ..Default::default()
    };
    assert_eq!(
        html::parse(b"<p><b><i>A</p><div><section>B", limits, ScanMode::Auto),
        Err(Error::Limit("open element depth"))
    );
    let limits = Limits {
        max_dom_bytes: 24,
        ..Default::default()
    };
    assert_eq!(
        html::parse(b"<p><b><i title=abc>A</b>B", limits, ScanMode::Auto),
        Err(Error::Limit("DOM payload bytes"))
    );

    let mut many = String::new();
    for i in 0..129 {
        many.push_str(&format!("<b id=f{i}>"));
    }
    assert_eq!(
        html::parse(many.as_bytes(), Limits::default(), ScanMode::Auto),
        Err(Error::Limit("active formatting entries"))
    );

    let prefix = format!("<div title='{}'>", "x".repeat(1024)).repeat(40);
    let hostile = format!("{prefix}{}", "<i>x</i>".repeat(1000));
    let limits = Limits {
        max_input_bytes: hostile.len(),
        ..Default::default()
    };
    assert_eq!(
        html::parse(hostile.as_bytes(), limits, ScanMode::Scalar),
        Err(Error::Limit("active formatting work"))
    );
    let control = format!("{prefix}{}", "<span>x</span>".repeat(1000));
    let limits = Limits {
        max_input_bytes: control.len(),
        ..Default::default()
    };
    assert!(
        html::parse(control.as_bytes(), limits, ScanMode::Auto)
            .unwrap()
            .validate_links()
    );

    // Distinct active entries with nearly identical long values hit the
    // conservative equality-work precharge; no large string comparison
    // batch may be performed after the formatting budget is exhausted.
    let common = "a".repeat(8192);
    let mut formatted = String::new();
    let mut plain = String::new();
    for i in 0..64 {
        formatted.push_str(&format!("<b title='{common}{i:03}'>"));
        plain.push_str(&format!("<div title='{common}{i:03}'>"));
    }
    let formatted_limits = Limits {
        max_input_bytes: formatted.len(),
        ..Default::default()
    };
    assert_eq!(
        html::parse(formatted.as_bytes(), formatted_limits, ScanMode::Scalar),
        Err(Error::Limit("active formatting work"))
    );
    let plain_limits = Limits {
        max_input_bytes: plain.len(),
        ..Default::default()
    };
    assert!(
        html::parse(plain.as_bytes(), plain_limits, ScanMode::Auto)
            .unwrap()
            .validate_links()
    );
}
