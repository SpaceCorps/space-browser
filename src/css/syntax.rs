use super::{Budget, Error};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Space,
    Ident(String),
    Hash(String, bool),
    String(String),
    BadString,
    Number,
    Dimension,
    Percentage,
    Colon,
    Semi,
    Comma,
    Lbrace,
    Rbrace,
    Lbracket,
    Rbracket,
    Lparen,
    Rparen,
    Delim(char),
}
#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}
pub(crate) fn space(t: &Token) -> bool {
    matches!(t.kind, Kind::Space)
}
pub(crate) fn trim(mut t: &[Token]) -> &[Token] {
    while t.first().is_some_and(space) {
        t = &t[1..];
    }
    while t.last().is_some_and(space) {
        t = &t[..t.len() - 1];
    }
    t
}
fn ws(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t' | '\x0c')
}
fn newline(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\x0c')
}
fn name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '\0' || !c.is_ascii()
}
fn name_char(c: char) -> bool {
    name_start(c) || c.is_ascii_digit() || c == '-'
}
struct Lexer<'a> {
    s: &'a str,
    i: usize,
    max: usize,
}
impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }
    fn after(&self) -> Option<char> {
        let mut c = self.s[self.i..].chars();
        c.next()?;
        c.next()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        Some(c)
    }
    fn starts(&self, s: &str) -> bool {
        self.s[self.i..].starts_with(s)
    }
    fn valid_escape(&self) -> bool {
        self.peek() == Some('\\') && self.after().is_none_or(|c| !newline(c))
    }
    fn starts_ident(&self) -> bool {
        match self.peek() {
            Some('-') => {
                self.after().is_some_and(|c| name_start(c) || c == '-')
                    || self.s[self.i + 1..].starts_with('\\')
                        && self.s[self.i + 2..]
                            .chars()
                            .next()
                            .is_none_or(|c| !newline(c))
            }
            Some('\\') => self.valid_escape(),
            Some(c) => name_start(c),
            None => false,
        }
    }
    fn starts_number(&self) -> bool {
        let bytes = &self.s.as_bytes()[self.i..];
        let digit = |i| bytes.get(i).is_some_and(u8::is_ascii_digit);
        match bytes.first() {
            Some(b'+' | b'-') => digit(1) || (bytes.get(1) == Some(&b'.') && digit(2)),
            Some(b'.') => digit(1),
            Some(b) => b.is_ascii_digit(),
            None => false,
        }
    }
    fn number(&mut self) -> Result<Kind, Error> {
        let start = self.i;
        let bytes = self.s.as_bytes();
        if matches!(bytes.get(self.i), Some(b'+' | b'-')) {
            self.i += 1;
        }
        while bytes.get(self.i).is_some_and(u8::is_ascii_digit) {
            self.i += 1;
        }
        if bytes.get(self.i) == Some(&b'.') && bytes.get(self.i + 1).is_some_and(u8::is_ascii_digit)
        {
            self.i += 1;
            while bytes.get(self.i).is_some_and(u8::is_ascii_digit) {
                self.i += 1;
            }
        }
        if matches!(bytes.get(self.i), Some(b'e' | b'E')) {
            let mut j = self.i + 1;
            if matches!(bytes.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            if bytes.get(j).is_some_and(u8::is_ascii_digit) {
                self.i = j;
                while bytes.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
        }
        let kind = if self.starts_ident() {
            let _ = self.name()?;
            Kind::Dimension
        } else if self.peek() == Some('%') {
            self.next();
            Kind::Percentage
        } else {
            Kind::Number
        };
        self.check(start, 0)?;
        Ok(kind)
    }
    fn check(&self, start: usize, text_len: usize) -> Result<(), Error> {
        if self.i - start > self.max || text_len > self.max {
            Err(Error::Limit("token bytes"))
        } else {
            Ok(())
        }
    }
    fn escaped(&mut self) -> char {
        debug_assert_eq!(self.peek(), Some('\\'));
        self.next();
        let Some(c) = self.peek() else {
            return '\u{fffd}';
        };
        if c.is_ascii_hexdigit() {
            let mut n = 0u32;
            for _ in 0..6 {
                if let Some(d) = self.peek().and_then(|c| c.to_digit(16)) {
                    self.next();
                    n = n * 16 + d;
                } else {
                    break;
                }
            }
            if self.peek().is_some_and(ws) {
                let c = self.next();
                if c == Some('\r') && self.peek() == Some('\n') {
                    self.next();
                }
            }
            char::from_u32(n)
                .filter(|&c| c != '\0')
                .unwrap_or('\u{fffd}')
        } else {
            self.next();
            if c == '\0' { '\u{fffd}' } else { c }
        }
    }
    fn name(&mut self) -> Result<String, Error> {
        let start = self.i;
        let mut result = String::new();
        loop {
            if self.peek().is_some_and(name_char) {
                let c = self.next().unwrap();
                result.push(if c == '\0' { '\u{fffd}' } else { c });
            } else if self.valid_escape() {
                result.push(self.escaped());
            } else {
                break;
            }
            self.check(start, result.len())?;
        }
        Ok(result)
    }
    fn string(&mut self, b: &mut Budget) -> Result<Kind, Error> {
        let start = self.i;
        let quote = self.next().unwrap();
        let mut result = String::new();
        while let Some(c) = self.peek() {
            if c == quote {
                self.next();
                return Ok(Kind::String(result));
            }
            if newline(c) {
                b.stats.syntax_recoveries += 1;
                return Ok(Kind::BadString);
            }
            if c == '\\' {
                if self.after().is_some_and(newline) {
                    self.next();
                    let n = self.next();
                    if n == Some('\r') && self.peek() == Some('\n') {
                        self.next();
                    }
                } else {
                    result.push(self.escaped());
                }
            } else {
                self.next();
                result.push(if c == '\0' { '\u{fffd}' } else { c });
            }
            self.check(start, result.len())?;
        }
        b.stats.syntax_recoveries += 1;
        Ok(Kind::BadString)
    }
}
pub(crate) fn lex(s: &str, b: &mut Budget) -> Result<Vec<Token>, Error> {
    b.source(s.len())?;
    let mut l = Lexer {
        s,
        i: if s.starts_with('\u{feff}') { 3 } else { 0 },
        max: b.limits.max_token_bytes,
    };
    let mut out = Vec::new();
    while let Some(c) = l.peek() {
        b.check_cancel()?;
        let start = l.i;
        if l.starts("/*") {
            l.i += 2;
            if let Some(end) = l.s[l.i..].find("*/") {
                l.i += end + 2;
            } else {
                l.i = l.s.len();
                b.stats.syntax_recoveries += 1;
            }
            continue;
        }
        let kind = if ws(c) {
            while l.peek().is_some_and(ws) {
                l.next();
            }
            Kind::Space
        } else if c == '"' || c == '\'' {
            l.string(b)?
        } else if c == '#' {
            l.next();
            if l.peek().is_some_and(name_char) || l.valid_escape() {
                let id = l.starts_ident();
                Kind::Hash(l.name()?, id)
            } else {
                Kind::Delim('#')
            }
        } else if l.starts_number() {
            l.number()?
        } else if l.starts_ident() {
            Kind::Ident(l.name()?)
        } else {
            l.next();
            match c {
                ':' => Kind::Colon,
                ';' => Kind::Semi,
                ',' => Kind::Comma,
                '{' => Kind::Lbrace,
                '}' => Kind::Rbrace,
                '[' => Kind::Lbracket,
                ']' => Kind::Rbracket,
                '(' => Kind::Lparen,
                ')' => Kind::Rparen,
                _ => Kind::Delim(c),
            }
        };
        // Whitespace and comments can be arbitrarily long within the source cap without allocation.
        if !matches!(kind, Kind::Space) {
            l.check(start, 0)?;
        }
        b.token()?;
        out.push(Token {
            kind,
            start,
            end: l.i,
        });
    }
    Ok(out)
}
pub(crate) fn ident(t: &Token) -> Option<&str> {
    if let Kind::Ident(s) = &t.kind {
        Some(s)
    } else {
        None
    }
}
pub(crate) fn render_value(s: &str, t: &[Token]) -> String {
    let mut result = String::new();
    let mut previous_end = None;
    for token in trim(t) {
        if space(token) {
            if !result.ends_with(' ') {
                result.push(' ');
            }
            previous_end = Some(token.end);
            continue;
        }
        if previous_end.is_some_and(|end| end < token.start) && !result.ends_with(' ') {
            result.push(' ');
        }
        result.push_str(&s[token.start..token.end]);
        previous_end = Some(token.end);
    }
    result.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::Limits;
    #[test]
    fn lexical_numbers_escapes_comments_and_bad_strings() {
        let mut budget = Budget::new(Limits::default()).unwrap();
        let input = "\u{feff}/*gone*/.\\63 ard #\\31 23 #123 -1.5e2px .5 20% \"a\\62 c\" \"bad\n";
        let tokens = lex(input, &mut budget)
            .unwrap()
            .into_iter()
            .filter(|t| !space(t))
            .map(|t| t.kind)
            .collect::<Vec<_>>();
        assert_eq!(
            tokens,
            vec![
                Kind::Delim('.'),
                Kind::Ident("card".into()),
                Kind::Hash("123".into(), true),
                Kind::Hash("123".into(), false),
                Kind::Dimension,
                Kind::Number,
                Kind::Percentage,
                Kind::String("abc".into()),
                Kind::BadString
            ]
        );
        assert!(budget.stats.syntax_recoveries > 0);
    }
}
