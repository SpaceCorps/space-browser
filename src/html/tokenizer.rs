use super::{Error, Limits, entities};
use std::mem;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScanMode {
    #[default]
    Auto,
    Scalar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doctype {
    pub name: String,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
    pub force_quirks: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Text(String),
    StartTag {
        name: String,
        attributes: Vec<Attribute>,
        self_closing: bool,
    },
    EndTag {
        name: String,
    },
    Comment(String),
    Doctype(Doctype),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub input_bytes: usize,
    pub tokens: u64,
    pub recoveries: u64,
    pub invalid_utf8: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Data,
    TagOpen,
    EndTagOpen,
    TagName,
    BeforeAttr,
    AttrName,
    AfterAttr,
    BeforeValue,
    Value(Quote),
    AfterValue,
    Slash,
    Markup,
    Comment,
    Bogus,
    Doctype,
    Raw,
    RawLt,
    RawEndOpen,
    RawEndName,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quote {
    Single,
    Double,
    None,
}
#[derive(Default)]
struct Tag {
    name: String,
    attrs: Vec<Attribute>,
    attr_name: String,
    attr_value: String,
    occurrences: usize,
    bytes: usize,
    end: bool,
    self_closing: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawKind {
    Raw,
    Rcdata,
    Plain,
}
#[derive(Clone, Copy)]
struct Raw {
    name: &'static str,
    kind: RawKind,
}
#[derive(Clone, Copy)]
enum RefTarget {
    Text,
    Attr,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum RefMode {
    Start,
    Named,
    NumericPrefix,
    HexPrefix,
    Digits,
}
struct Reference {
    target: RefTarget,
    mode: RefMode,
    body: String,
    value: u32,
    radix: u32,
}
type Sink<'a> = dyn FnMut(Token) -> Result<(), Error> + 'a;

/// Incremental UTF-8 input; only unfinished markup, bounded text and at most three UTF-8 carry bytes
/// are retained. The sink owns emitted tokens; no token vector is accumulated here.
pub struct Tokenizer {
    limits: Limits,
    scanner: crate::Scanner,
    state: State,
    tag: Option<Tag>,
    text: String,
    aux: String,
    raw: Option<Raw>,
    raw_candidate: String,
    reference: Option<Reference>,
    doctype_quote: Option<char>,
    utf8_tail: Vec<u8>,
    skip_lf: bool,
    at_start: bool,
    finished: bool,
    poisoned: bool,
    stats: Stats,
}
impl Tokenizer {
    pub fn new(limits: Limits, scan: ScanMode) -> Result<Self, Error> {
        Ok(Self {
            limits: limits.validate()?,
            scanner: crate::Scanner::new(scan == ScanMode::Auto),
            state: State::Data,
            tag: None,
            text: String::new(),
            aux: String::new(),
            raw: None,
            raw_candidate: String::new(),
            reference: None,
            doctype_quote: None,
            utf8_tail: Vec::with_capacity(3),
            skip_lf: false,
            at_start: true,
            finished: false,
            poisoned: false,
            stats: Stats::default(),
        })
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    fn error(&mut self) {
        self.stats.recoveries = self.stats.recoveries.saturating_add(1);
    }
    fn ensure_open(&self) -> Result<(), Error> {
        if self.poisoned {
            Err(Error::Poisoned)
        } else if self.finished {
            Err(Error::Finished)
        } else {
            Ok(())
        }
    }
    pub fn push(&mut self, bytes: &[u8], sink: &mut Sink<'_>) -> Result<(), Error> {
        self.ensure_open()?;
        let result = (|| {
            self.stats.input_bytes = self
                .stats
                .input_bytes
                .checked_add(bytes.len())
                .filter(|&n| n <= self.limits.max_input_bytes)
                .ok_or(Error::Limit("input bytes"))?;
            // Direct valid input in the common case; only a bounded 4-byte prefix is copied when
            // a previously incomplete UTF-8 scalar crosses a network chunk boundary.
            let mut input = bytes;
            while !self.utf8_tail.is_empty() && !input.is_empty() {
                let mut prefix = mem::take(&mut self.utf8_tail);
                let n = (4 - prefix.len()).min(input.len());
                prefix.extend_from_slice(&input[..n]);
                input = &input[n..];
                self.feed_utf8(&prefix, sink)?;
            }
            if self.utf8_tail.is_empty() {
                self.feed_utf8(input, sink)?;
            }
            Ok(())
        })();
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    fn feed_utf8(&mut self, mut bytes: &[u8], sink: &mut Sink<'_>) -> Result<(), Error> {
        while !bytes.is_empty() {
            match std::str::from_utf8(bytes) {
                Ok(s) => {
                    self.feed_normalized(s, sink)?;
                    return Ok(());
                }
                Err(e) => {
                    let good = e.valid_up_to();
                    if good > 0 {
                        self.feed_normalized(
                            std::str::from_utf8(&bytes[..good]).expect("validated UTF-8 prefix"),
                            sink,
                        )?;
                    }
                    bytes = &bytes[good..];
                    match e.error_len() {
                        None => {
                            debug_assert!(bytes.len() <= 3);
                            self.utf8_tail.extend_from_slice(bytes);
                            return Ok(());
                        }
                        Some(n) => {
                            self.stats.invalid_utf8 += 1;
                            self.error();
                            self.feed_normalized("\u{fffd}", sink)?;
                            bytes = &bytes[n..];
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn feed_normalized(&mut self, mut s: &str, sink: &mut Sink<'_>) -> Result<(), Error> {
        if self.at_start && !s.is_empty() {
            self.at_start = false;
            if let Some(after) = s.strip_prefix('\u{feff}') {
                s = after;
            }
        }
        if self.skip_lf && !s.is_empty() {
            self.skip_lf = false;
            if s.starts_with('\n') {
                s = &s[1..];
            }
        }
        while let Some(i) = self.scanner.scan(s.as_bytes(), b'\r', 0) {
            self.feed_valid(&s[..i], sink)?;
            let nul = s.as_bytes()[i] == 0;
            s = &s[i + 1..];
            if nul {
                self.error();
                self.feed_valid("\u{fffd}", sink)?;
            } else {
                self.feed_valid("\n", sink)?;
                if s.is_empty() {
                    self.skip_lf = true;
                    break;
                }
                if s.starts_with('\n') {
                    s = &s[1..];
                }
            }
        }
        self.feed_valid(s, sink)
    }
    fn scan(&self, bytes: &[u8]) -> Option<usize> {
        self.scanner.scan(bytes, b'<', b'&')
    }
    fn feed_valid(&mut self, mut s: &str, sink: &mut Sink<'_>) -> Result<(), Error> {
        while !s.is_empty() {
            if self.reference.is_none() && matches!(self.state, State::Data | State::Raw) {
                if self.raw.is_some_and(|r| r.kind == RawKind::Plain) {
                    return self.append_text(s, sink);
                }
                let n = self.scan(s.as_bytes()).unwrap_or(s.len());
                if n > 0 {
                    self.append_text(&s[..n], sink)?;
                    s = &s[n..];
                    if s.is_empty() {
                        break;
                    }
                }
            }
            let c = s.chars().next().unwrap();
            s = &s[c.len_utf8()..];
            self.step(c, sink)?;
        }
        Ok(())
    }
    fn emit(&mut self, t: Token, sink: &mut Sink<'_>) -> Result<(), Error> {
        self.stats.tokens = self.stats.tokens.saturating_add(1);
        sink(t)
    }
    fn flush_text(&mut self, sink: &mut Sink<'_>) -> Result<(), Error> {
        if !self.text.is_empty() {
            let text = mem::take(&mut self.text);
            self.emit(Token::Text(text), sink)?;
        }
        Ok(())
    }
    fn append_text(&mut self, mut s: &str, sink: &mut Sink<'_>) -> Result<(), Error> {
        while !s.is_empty() {
            let room = self.limits.text_chunk_bytes - self.text.len();
            let mut n = room.min(s.len());
            while !s.is_char_boundary(n) {
                n -= 1;
            }
            if n == 0 {
                self.flush_text(sink)?;
                continue;
            }
            self.text.push_str(&s[..n]);
            s = &s[n..];
            if self.text.len() == self.limits.text_chunk_bytes {
                self.flush_text(sink)?;
            }
        }
        Ok(())
    }
    fn text_char(&mut self, c: char, sink: &mut Sink<'_>) -> Result<(), Error> {
        let mut b = [0; 4];
        self.append_text(c.encode_utf8(&mut b), sink)
    }
    fn start_tag(&mut self, end: bool, c: char) -> Result<(), Error> {
        self.tag = Some(Tag {
            end,
            ..Default::default()
        });
        self.tag_name(c)?;
        self.state = State::TagName;
        Ok(())
    }
    fn cap_tag(&mut self, n: usize) -> Result<&mut Tag, Error> {
        let tag = self.tag.as_mut().expect("tag-state invariant");
        tag.bytes = tag
            .bytes
            .checked_add(n)
            .filter(|&n| n <= self.limits.max_token_bytes)
            .ok_or(Error::Limit("tag bytes"))?;
        Ok(tag)
    }
    fn tag_name(&mut self, c: char) -> Result<(), Error> {
        self.cap_tag(c.len_utf8())?
            .name
            .push(c.to_ascii_lowercase());
        Ok(())
    }
    fn attr_name(&mut self, c: char) -> Result<(), Error> {
        self.cap_tag(c.len_utf8())?
            .attr_name
            .push(c.to_ascii_lowercase());
        Ok(())
    }
    fn attr_value(&mut self, s: &str) -> Result<(), Error> {
        self.cap_tag(s.len())?.attr_value.push_str(s);
        Ok(())
    }
    fn attr_char(&mut self, c: char) -> Result<(), Error> {
        let mut b = [0; 4];
        self.attr_value(c.encode_utf8(&mut b))
    }
    fn finish_attr(&mut self) -> Result<(), Error> {
        let tag = self.tag.as_mut().expect("tag-state invariant");
        if tag.attr_name.is_empty() {
            return Ok(());
        }
        tag.occurrences += 1;
        if tag.occurrences > self.limits.max_attributes {
            return Err(Error::Limit("attributes per tag"));
        }
        let name = mem::take(&mut tag.attr_name);
        let value = mem::take(&mut tag.attr_value);
        if tag.attrs.iter().any(|a| a.name == name) {
            self.error();
        } else {
            tag.attrs.push(Attribute { name, value });
        }
        Ok(())
    }
    fn emit_tag(&mut self, sink: &mut Sink<'_>) -> Result<(), Error> {
        self.finish_attr()?;
        let tag = self.tag.take().expect("tag-state invariant");
        self.flush_text(sink)?;
        if tag.end {
            if tag.self_closing || !tag.attrs.is_empty() {
                self.error();
            }
            self.raw = None;
            self.state = State::Data;
            self.emit(Token::EndTag { name: tag.name }, sink)
        } else {
            self.raw = raw_mode(&tag.name);
            self.state = if self.raw.is_some() {
                State::Raw
            } else {
                State::Data
            };
            self.emit(
                Token::StartTag {
                    name: tag.name,
                    attributes: tag.attrs,
                    self_closing: tag.self_closing,
                },
                sink,
            )
        }
    }
    fn aux_push(&mut self, c: char) -> Result<(), Error> {
        if self
            .aux
            .len()
            .checked_add(c.len_utf8())
            .is_none_or(|n| n > self.limits.max_token_bytes)
        {
            return Err(Error::Limit("comment or doctype bytes"));
        }
        self.aux.push(c);
        Ok(())
    }
    fn emit_comment(&mut self, sink: &mut Sink<'_>) -> Result<(), Error> {
        self.flush_text(sink)?;
        let value = mem::take(&mut self.aux);
        self.state = State::Data;
        self.emit(Token::Comment(value), sink)
    }
    fn emit_doctype(&mut self, eof: bool, sink: &mut Sink<'_>) -> Result<(), Error> {
        let d = parse_doctype(&self.aux, eof);
        self.aux.clear();
        self.state = State::Data;
        self.doctype_quote = None;
        if d.force_quirks {
            self.error();
        }
        self.flush_text(sink)?;
        self.emit(Token::Doctype(d), sink)
    }
    fn begin_ref(&mut self, target: RefTarget) {
        self.reference = Some(Reference {
            target,
            mode: RefMode::Start,
            body: String::new(),
            value: 0,
            radix: 10,
        });
    }
    fn ref_output(&mut self, target: RefTarget, s: &str, sink: &mut Sink<'_>) -> Result<(), Error> {
        match target {
            RefTarget::Text => self.append_text(s, sink),
            RefTarget::Attr => self.attr_value(s),
        }
    }
    fn finish_ref(
        &mut self,
        next: Option<char>,
        semicolon: bool,
        sink: &mut Sink<'_>,
    ) -> Result<(), Error> {
        let r = self.reference.take().expect("reference-state invariant");
        if r.mode == RefMode::Digits {
            if !semicolon {
                self.error();
            }
            let (c, bad) = numeric_character(r.value);
            if bad {
                self.error();
            }
            let mut buf = [0; 4];
            return self.ref_output(r.target, c.encode_utf8(&mut buf), sink);
        }
        if r.mode == RefMode::Named {
            if let Some((n, value)) = entities::longest(&r.body) {
                let matched = &r.body[..n];
                let following = r.body[n..].chars().next().or(next);
                let ambiguous = matches!(r.target, RefTarget::Attr)
                    && !matched.ends_with(';')
                    && following.is_some_and(|c| c == '=' || c.is_ascii_alphanumeric());
                if !ambiguous {
                    if !matched.ends_with(';') {
                        self.error();
                    }
                    self.ref_output(r.target, value, sink)?;
                    return self.ref_output(r.target, &r.body[n..], sink);
                }
            }
            if r.body.ends_with(';') {
                self.error();
            }
        } else if matches!(r.mode, RefMode::NumericPrefix | RefMode::HexPrefix) {
            self.error();
        }
        self.ref_output(r.target, "&", sink)?;
        self.ref_output(r.target, &r.body, sink)
    }
    /// True means the input character was consumed by the reference state.
    fn ref_step(&mut self, c: char, sink: &mut Sink<'_>) -> Result<bool, Error> {
        let r = self.reference.as_mut().unwrap();
        match r.mode {
            RefMode::Start => {
                if c == '#' {
                    r.body.push(c);
                    r.mode = RefMode::NumericPrefix;
                    return Ok(true);
                }
                if c.is_ascii_alphanumeric() {
                    r.body.push(c);
                    r.mode = RefMode::Named;
                    return Ok(true);
                }
            }
            RefMode::Named => {
                if (c.is_ascii_alphanumeric() || c == ';') && r.body.len() < entities::MAX_NAME {
                    r.body.push(c);
                    if c == ';' {
                        self.finish_ref(None, true, sink)?;
                    }
                    return Ok(true);
                }
            }
            RefMode::NumericPrefix => {
                if c == 'x' || c == 'X' {
                    r.body.push(c);
                    r.radix = 16;
                    r.mode = RefMode::HexPrefix;
                    return Ok(true);
                }
                if let Some(d) = c.to_digit(10) {
                    r.value = d;
                    r.mode = RefMode::Digits;
                    return Ok(true);
                }
            }
            RefMode::HexPrefix => {
                if let Some(d) = c.to_digit(16) {
                    r.value = d;
                    r.mode = RefMode::Digits;
                    return Ok(true);
                }
            }
            RefMode::Digits => {
                if let Some(d) = c.to_digit(r.radix) {
                    r.value = r.value.saturating_mul(r.radix).saturating_add(d);
                    return Ok(true);
                }
                if c == ';' {
                    self.finish_ref(None, true, sink)?;
                    return Ok(true);
                }
            }
        }
        self.finish_ref(Some(c), false, sink)?;
        Ok(false)
    }
    fn step(&mut self, c: char, sink: &mut Sink<'_>) -> Result<(), Error> {
        if self.reference.is_some() && self.ref_step(c, sink)? {
            return Ok(());
        }
        loop {
            match self.state {
                State::Data => match c {
                    '<' => self.state = State::TagOpen,
                    '&' => self.begin_ref(RefTarget::Text),
                    _ => self.text_char(c, sink)?,
                },
                State::TagOpen => match c {
                    '!' => {
                        self.aux.clear();
                        self.state = State::Markup;
                    }
                    '/' => self.state = State::EndTagOpen,
                    '?' => {
                        self.error();
                        self.aux.clear();
                        self.aux_push(c)?;
                        self.state = State::Bogus;
                    }
                    _ if c.is_ascii_alphabetic() => self.start_tag(false, c)?,
                    _ => {
                        self.error();
                        self.append_text("<", sink)?;
                        self.state = State::Data;
                        continue;
                    }
                },
                State::EndTagOpen => match c {
                    _ if c.is_ascii_alphabetic() => self.start_tag(true, c)?,
                    '>' => {
                        self.error();
                        self.state = State::Data;
                    }
                    _ => {
                        self.error();
                        self.aux.clear();
                        self.aux_push(c)?;
                        self.state = State::Bogus;
                    }
                },
                State::TagName => match c {
                    _ if html_space(c) => self.state = State::BeforeAttr,
                    '/' => self.state = State::Slash,
                    '>' => self.emit_tag(sink)?,
                    _ => self.tag_name(c)?,
                },
                State::BeforeAttr => match c {
                    _ if html_space(c) => {}
                    '/' => {
                        self.finish_attr()?;
                        self.state = State::Slash;
                    }
                    '>' => self.emit_tag(sink)?,
                    _ => {
                        self.finish_attr()?;
                        if c == '=' {
                            self.error();
                        }
                        self.attr_name(c)?;
                        self.state = State::AttrName;
                    }
                },
                State::AttrName => match c {
                    _ if html_space(c) => self.state = State::AfterAttr,
                    '=' => self.state = State::BeforeValue,
                    '/' => {
                        self.finish_attr()?;
                        self.state = State::Slash;
                    }
                    '>' => self.emit_tag(sink)?,
                    _ => {
                        if matches!(c, '"' | '\'' | '<') {
                            self.error();
                        }
                        self.attr_name(c)?;
                    }
                },
                State::AfterAttr => match c {
                    _ if html_space(c) => {}
                    '=' => self.state = State::BeforeValue,
                    '/' => {
                        self.finish_attr()?;
                        self.state = State::Slash;
                    }
                    '>' => self.emit_tag(sink)?,
                    _ => {
                        self.finish_attr()?;
                        self.state = State::BeforeAttr;
                        continue;
                    }
                },
                State::BeforeValue => match c {
                    _ if html_space(c) => {}
                    '"' => self.state = State::Value(Quote::Double),
                    '\'' => self.state = State::Value(Quote::Single),
                    '>' => {
                        self.error();
                        self.emit_tag(sink)?;
                    }
                    _ => {
                        self.state = State::Value(Quote::None);
                        continue;
                    }
                },
                State::Value(q) => {
                    if (q == Quote::Double && c == '"') || (q == Quote::Single && c == '\'') {
                        self.finish_attr()?;
                        self.state = State::AfterValue;
                    } else if q == Quote::None && html_space(c) {
                        self.finish_attr()?;
                        self.state = State::BeforeAttr;
                    } else if q == Quote::None && c == '>' {
                        self.emit_tag(sink)?;
                    } else if c == '&' {
                        self.begin_ref(RefTarget::Attr);
                    } else {
                        if q == Quote::None && matches!(c, '"' | '\'' | '<' | '=' | '`') {
                            self.error();
                        }
                        self.attr_char(c)?;
                    }
                }
                State::AfterValue => match c {
                    _ if html_space(c) => self.state = State::BeforeAttr,
                    '/' => self.state = State::Slash,
                    '>' => self.emit_tag(sink)?,
                    _ => {
                        self.error();
                        self.state = State::BeforeAttr;
                        continue;
                    }
                },
                State::Slash => {
                    if c == '>' {
                        self.tag.as_mut().unwrap().self_closing = true;
                        self.emit_tag(sink)?;
                    } else {
                        self.error();
                        self.state = State::BeforeAttr;
                        continue;
                    }
                }
                State::Markup => {
                    self.aux_push(c)?;
                    if self.aux == "--" {
                        self.aux.clear();
                        self.state = State::Comment;
                    } else if self.aux.eq_ignore_ascii_case("doctype") {
                        self.aux.clear();
                        self.doctype_quote = None;
                        self.state = State::Doctype;
                    } else if !"--".starts_with(&self.aux)
                        && !"doctype".starts_with(&self.aux.to_ascii_lowercase())
                    {
                        self.error();
                        if c == '>' {
                            self.aux.pop();
                            self.emit_comment(sink)?;
                        } else {
                            self.state = State::Bogus;
                        }
                    }
                }
                State::Bogus => {
                    if c == '>' {
                        self.emit_comment(sink)?;
                    } else {
                        self.aux_push(c)?;
                    }
                }
                State::Comment => {
                    self.aux_push(c)?;
                    let end = if self.aux.ends_with("-->") {
                        3
                    } else if self.aux.ends_with("--!>") {
                        self.error();
                        4
                    } else if self.aux == ">" || self.aux == "->" {
                        self.error();
                        self.aux.len()
                    } else {
                        0
                    };
                    if end > 0 {
                        self.aux.truncate(self.aux.len() - end);
                        self.emit_comment(sink)?;
                    }
                }
                State::Doctype => {
                    if let Some(q) = self.doctype_quote {
                        self.aux_push(c)?;
                        if c == q {
                            self.doctype_quote = None;
                        }
                    } else if c == '>' {
                        self.emit_doctype(false, sink)?;
                    } else {
                        if c == '\'' || c == '"' {
                            self.doctype_quote = Some(c);
                        }
                        self.aux_push(c)?;
                    }
                }
                State::Raw => {
                    let raw = self.raw.expect("raw-state invariant");
                    if c == '<' && raw.kind != RawKind::Plain {
                        self.state = State::RawLt;
                    } else if c == '&' && raw.kind == RawKind::Rcdata {
                        self.begin_ref(RefTarget::Text);
                    } else {
                        self.text_char(c, sink)?;
                    }
                }
                State::RawLt => {
                    if c == '/' {
                        self.raw_candidate.clear();
                        self.state = State::RawEndOpen;
                    } else {
                        self.append_text("<", sink)?;
                        self.state = State::Raw;
                        continue;
                    }
                }
                State::RawEndOpen => {
                    if c.is_ascii_alphabetic() {
                        self.raw_candidate.clear();
                        self.state = State::RawEndName;
                        continue;
                    } else {
                        self.append_text("</", sink)?;
                        self.state = State::Raw;
                        continue;
                    }
                }
                State::RawEndName => {
                    let name = self.raw.unwrap().name;
                    if self.raw_candidate.len() == name.len()
                        && self.raw_candidate.eq_ignore_ascii_case(name)
                        && (html_space(c) || c == '/' || c == '>')
                    {
                        self.tag = Some(Tag {
                            name: name.into(),
                            bytes: name.len(),
                            end: true,
                            ..Default::default()
                        });
                        self.raw_candidate.clear();
                        self.state = State::TagName;
                        continue;
                    }
                    if c.is_ascii_alphabetic()
                        && self.raw_candidate.len() < name.len()
                        && name.as_bytes()[self.raw_candidate.len()] == c.to_ascii_lowercase() as u8
                    {
                        self.raw_candidate.push(c);
                    } else {
                        self.append_text("</", sink)?;
                        let candidate = mem::take(&mut self.raw_candidate);
                        self.append_text(&candidate, sink)?;
                        self.state = State::Raw;
                        continue;
                    }
                }
            }
            return Ok(());
        }
    }
    pub fn finish(&mut self, sink: &mut Sink<'_>) -> Result<(), Error> {
        self.ensure_open()?;
        let result = (|| {
            if !self.utf8_tail.is_empty() {
                self.utf8_tail.clear();
                self.stats.invalid_utf8 += 1;
                self.error();
                self.feed_normalized("\u{fffd}", sink)?;
            }
            if self.reference.is_some() {
                self.finish_ref(None, false, sink)?;
            }
            match self.state {
                State::TagOpen => {
                    self.error();
                    self.append_text("<", sink)?;
                }
                State::EndTagOpen => {
                    self.error();
                    self.append_text("</", sink)?;
                }
                State::RawLt => self.append_text("<", sink)?,
                State::RawEndOpen => self.append_text("</", sink)?,
                State::RawEndName => {
                    self.append_text("</", sink)?;
                    let c = mem::take(&mut self.raw_candidate);
                    self.append_text(&c, sink)?;
                }
                State::Comment | State::Bogus | State::Markup => {
                    self.error();
                    self.emit_comment(sink)?;
                }
                State::Doctype => self.emit_doctype(true, sink)?,
                State::Data | State::Raw => {}
                _ => {
                    self.error();
                    self.tag.take();
                } // EOF within an unfinished tag: abandon it.
            }
            self.flush_text(sink)?;
            Ok(())
        })();
        if result.is_ok() {
            self.finished = true;
        } else {
            self.poisoned = true;
        }
        result
    }
}
fn html_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}
fn raw_mode(name: &str) -> Option<Raw> {
    let (name, kind) = match name {
        "script" => ("script", RawKind::Raw),
        "style" => ("style", RawKind::Raw),
        "xmp" => ("xmp", RawKind::Raw),
        "iframe" => ("iframe", RawKind::Raw),
        "noembed" => ("noembed", RawKind::Raw),
        "noframes" => ("noframes", RawKind::Raw),
        "textarea" => ("textarea", RawKind::Rcdata),
        "title" => ("title", RawKind::Rcdata),
        "plaintext" => ("plaintext", RawKind::Plain),
        _ => return None,
    };
    Some(Raw { name, kind })
}
fn numeric_character(n: u32) -> (char, bool) {
    if n == 0 || n > 0x10ffff || (0xd800..=0xdfff).contains(&n) {
        return ('\u{fffd}', true);
    }
    let mapped = match n {
        0x80 => 0x20ac,
        0x82 => 0x201a,
        0x83 => 0x0192,
        0x84 => 0x201e,
        0x85 => 0x2026,
        0x86 => 0x2020,
        0x87 => 0x2021,
        0x88 => 0x02c6,
        0x89 => 0x2030,
        0x8a => 0x0160,
        0x8b => 0x2039,
        0x8c => 0x0152,
        0x8e => 0x017d,
        0x91 => 0x2018,
        0x92 => 0x2019,
        0x93 => 0x201c,
        0x94 => 0x201d,
        0x95 => 0x2022,
        0x96 => 0x2013,
        0x97 => 0x2014,
        0x98 => 0x02dc,
        0x99 => 0x2122,
        0x9a => 0x0161,
        0x9b => 0x203a,
        0x9c => 0x0153,
        0x9e => 0x017e,
        0x9f => 0x0178,
        _ => n,
    };
    let bad = (n < 0x20 && !matches!(n, 9 | 10 | 12 | 13))
        || (0x7f..=0x9f).contains(&n)
        || (0xfdd0..=0xfdef).contains(&n)
        || (n & 0xffff) >= 0xfffe;
    (char::from_u32(mapped).unwrap_or('\u{fffd}'), bad)
}
fn parse_doctype(s: &str, eof: bool) -> Doctype {
    let s = s.trim_start_matches(html_space);
    let name_end = s.find(html_space).unwrap_or(s.len());
    let name = s[..name_end].to_ascii_lowercase();
    let mut tail = s[name_end..].trim_start_matches(html_space);
    let mut out = Doctype {
        name,
        public_id: None,
        system_id: None,
        force_quirks: eof,
    };
    if out.name.is_empty() {
        out.force_quirks = true;
        return out;
    }
    if !tail.is_empty() {
        let public = tail
            .get(..6)
            .is_some_and(|s| s.eq_ignore_ascii_case("public"));
        let system = tail
            .get(..6)
            .is_some_and(|s| s.eq_ignore_ascii_case("system"));
        if public || system {
            tail = tail[6..].trim_start_matches(html_space);
            if let Some((v, next)) = quoted(tail) {
                if public {
                    out.public_id = Some(v);
                    tail = next.trim_start_matches(html_space);
                    if !tail.is_empty() {
                        if let Some((v, next)) = quoted(tail) {
                            out.system_id = Some(v);
                            tail = next;
                        } else {
                            out.force_quirks = true;
                        }
                    }
                } else {
                    out.system_id = Some(v);
                    tail = next;
                }
                if !tail.trim_matches(html_space).is_empty() {
                    out.force_quirks = true;
                }
            } else {
                out.force_quirks = true;
            }
        } else {
            out.force_quirks = true;
        }
    }
    out
}
fn quoted(s: &str) -> Option<(String, &str)> {
    let q = s.chars().next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    let i = s[1..].find(q)? + 1;
    Some((s[1..i].into(), &s[i + 1..]))
}
