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
