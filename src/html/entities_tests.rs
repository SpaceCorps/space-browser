use super::*;
use crate::html::{Limits, ScanMode, Token, Tokenizer};

#[test]
fn all_official_names_roundtrip_through_streaming_tokenizer() {
    assert_eq!(NAMED.len(), 2231);
    let mut input = String::new();
    let mut expected = String::new();
    for &(name, value) in NAMED {
        assert_eq!(longest(name), Some((name.len(), value)));
        input.push('&');
        input.push_str(name);
        input.push('|');
        expected.push_str(value);
        expected.push('|');
    }
    let mut t = Tokenizer::new(Limits::default(), ScanMode::Auto).unwrap();
    let mut actual = String::new();
    let mut sink = |t| {
        if let Token::Text(text) = t {
            actual.push_str(&text);
        } else {
            panic!("unexpected markup token");
        }
        Ok(())
    };
    for byte in input.as_bytes().chunks(1) {
        t.push(byte, &mut sink).unwrap();
    }
    t.finish(&mut sink).unwrap();
    assert_eq!(actual, expected);
}
