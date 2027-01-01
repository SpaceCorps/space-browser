use super::{
    Budget, Error,
    syntax::{Kind, Token, ident, space, trim},
};
use crate::html::{Attribute, Document, NodeId, NodeKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Specificity(pub u32, pub u32, pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Combinator {
    Descendant,
    Child,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttrOp {
    Exists,
    Equal,
    Includes,
    Dash,
    Prefix,
    Suffix,
    Contains,
}
#[derive(Clone, Debug)]
enum Simple {
    Root,
    Id(String),
    Class(String),
    Attribute {
        name: String,
        op: AttrOp,
        value: String,
        insensitive: bool,
    },
}
#[derive(Clone, Debug, Default)]
struct Compound {
    tag: Option<String>,
    simples: Vec<Simple>,
}
#[derive(Clone, Debug)]
pub(crate) struct Selector {
    parts: Vec<Compound>,
    combinators: Vec<Combinator>,
    pub specificity: Specificity,
}
impl Selector {
    /// Dynamic selector buffers retained by the parsed-author cache. Header
    /// storage is counted by the containing Indexed vector.
    pub(crate) fn retained_dynamic_bytes(&self) -> usize {
        let mut bytes = self
            .parts
            .capacity()
            .saturating_mul(std::mem::size_of::<Compound>())
            .saturating_add(
                self.combinators
                    .capacity()
                    .saturating_mul(std::mem::size_of::<Combinator>()),
            );
        for part in &self.parts {
            bytes = bytes
                .saturating_add(part.tag.as_ref().map_or(0, String::capacity))
                .saturating_add(
                    part.simples
                        .capacity()
                        .saturating_mul(std::mem::size_of::<Simple>()),
                );
            for simple in &part.simples {
                bytes = bytes.saturating_add(match simple {
                    Simple::Root => 0,
                    Simple::Id(s) | Simple::Class(s) => s.capacity(),
                    Simple::Attribute { name, value, .. } => {
                        name.capacity().saturating_add(value.capacity())
                    }
                });
            }
        }
        bytes
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Universal,
    Tag(String),
    Id(String),
    Class(String),
}

struct Cursor<'a> {
    t: &'a [Token],
    i: usize,
}
impl<'a> Cursor<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Option<&'a Token> {
        let t = self.peek()?;
        self.i += 1;
        Some(t)
    }
    fn ws(&mut self) -> bool {
        let before = self.i;
        while self.peek().is_some_and(space) {
            self.i += 1;
        }
        before != self.i
    }
    fn delim(&mut self, c: char) -> bool {
        if matches!(self.peek().map(|t|&t.kind),Some(Kind::Delim(x)) if *x==c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn kind(&mut self, k: &Kind) -> bool {
        if self.peek().is_some_and(|t| &t.kind == k) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn ident(&mut self) -> Option<String> {
        let s = ident(self.peek()?)?.to_owned();
        self.i += 1;
        Some(s)
    }
    fn attribute(&mut self) -> Option<Simple> {
        self.ws();
        let name = self.ident()?.to_ascii_lowercase();
        self.ws();
        if self.kind(&Kind::Rbracket) {
            return Some(Simple::Attribute {
                name,
                op: AttrOp::Exists,
                value: String::new(),
                insensitive: false,
            });
        }
        let op = if self.delim('=') {
            AttrOp::Equal
        } else {
            let op = match self.next()?.kind {
                Kind::Delim('~') => AttrOp::Includes,
                Kind::Delim('|') => AttrOp::Dash,
                Kind::Delim('^') => AttrOp::Prefix,
                Kind::Delim('$') => AttrOp::Suffix,
                Kind::Delim('*') => AttrOp::Contains,
                _ => return None,
            };
            if !self.delim('=') {
                return None;
            }
            op
        };
        self.ws();
        let value = match &self.next()?.kind {
            Kind::Ident(s) | Kind::String(s) => s.clone(),
            _ => return None,
        };
        self.ws();
        let mut insensitive = false;
        if let Some(t) = self.peek()
            && let Some(flag) = ident(t)
        {
            if flag.eq_ignore_ascii_case("i") {
                insensitive = true;
            } else if !flag.eq_ignore_ascii_case("s") {
                return None;
            }
            self.next();
            self.ws();
        }
        self.kind(&Kind::Rbracket).then_some(Simple::Attribute {
            name,
            op,
            value,
            insensitive,
        })
    }
}
fn one(t: &[Token], b: &Budget) -> Result<Option<Selector>, Error> {
    let mut c = Cursor { t: trim(t), i: 0 };
    let mut parts = Vec::new();
    let mut combinators = Vec::new();
    let mut specificity = Specificity::default();
    let mut simple_count = 0usize;
    loop {
        let mut compound = Compound::default();
        let mut valid = false;
        if let Some(tag) = c.ident() {
            compound.tag = Some(tag.to_ascii_lowercase());
            specificity.2 = specificity.2.saturating_add(1);
            valid = true;
        } else if c.delim('*') {
            valid = true;
        }
        loop {
            let simple = match c.peek().map(|t| &t.kind) {
                Some(Kind::Hash(s, true)) => {
                    let s = s.clone();
                    c.next();
                    specificity.0 = specificity.0.saturating_add(1);
                    Simple::Id(s)
                }
                Some(Kind::Delim('.')) => {
                    c.next();
                    let Some(name) = c.ident() else {
                        return Ok(None);
                    };
                    specificity.1 = specificity.1.saturating_add(1);
                    Simple::Class(name)
                }
                Some(Kind::Colon) => {
                    c.next();
                    if !c.ident().is_some_and(|v| v.eq_ignore_ascii_case("root")) {
                        return Ok(None);
                    }
                    specificity.1 = specificity.1.saturating_add(1);
                    Simple::Root
                }
                Some(Kind::Lbracket) => {
                    c.next();
                    let Some(a) = c.attribute() else {
                        return Ok(None);
                    };
                    specificity.1 = specificity.1.saturating_add(1);
                    a
                }
                _ => break,
            };
            valid = true;
            compound.simples.push(simple);
            simple_count += 1;
            if simple_count > b.limits.max_simple_selectors {
                return Err(Error::Limit("simple selectors"));
            }
        }
        if !valid {
            return Ok(None);
        }
        parts.push(compound);
        if parts.len() > b.limits.max_selector_parts {
            return Err(Error::Limit("selector parts"));
        }
        let had_space = c.ws();
        if c.peek().is_none() {
            break;
        }
        if c.delim('>') {
            c.ws();
            combinators.push(Combinator::Child);
        } else if had_space {
            combinators.push(Combinator::Descendant);
        } else {
            return Ok(None);
        }
        if c.peek().is_none() {
            return Ok(None);
        }
    }
    Ok(Some(Selector {
        parts,
        combinators,
        specificity,
    }))
}
pub(crate) fn parse_list(t: &[Token], b: &mut Budget) -> Result<Option<Vec<Selector>>, Error> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    for (i, tok) in t.iter().enumerate() {
        match tok.kind {
            Kind::Lbracket => depth += 1,
            Kind::Rbracket => {
                if depth == 0 {
                    return Ok(None);
                }
                depth -= 1;
            }
            Kind::Comma if depth == 0 => {
                let Some(s) = one(&t[start..i], b)? else {
                    return Ok(None);
                };
                if result.len() >= b.limits.max_selectors {
                    return Err(Error::Limit("selectors"));
                }
                result.push(s);
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Ok(None);
    }
    let Some(s) = one(&t[start..], b)? else {
        return Ok(None);
    };
    result.push(s);
    b.selector(result.len())?;
    Ok(Some(result))
}
pub(crate) fn html_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t' | '\x0c')
}
pub(crate) fn classes(s: &str) -> impl Iterator<Item = &str> {
    s.split(html_space).filter(|s| !s.is_empty())
}
pub(crate) fn attribute<'a>(
    attrs: &'a [Attribute],
    name: &str,
    b: &mut Budget,
) -> Result<Option<&'a str>, Error> {
    for a in attrs {
        b.work(a.name.len().saturating_add(name.len()).saturating_add(1))?;
        if a.name == name {
            return Ok(Some(&a.value));
        }
    }
    Ok(None)
}
fn eq(a: &[u8], v: &[u8], i: bool) -> bool {
    if i { a.eq_ignore_ascii_case(v) } else { a == v }
}
fn starts(a: &[u8], v: &[u8], i: bool) -> bool {
    a.get(..v.len()).is_some_and(|a| eq(a, v, i))
}
fn ends(a: &[u8], v: &[u8], i: bool) -> bool {
    a.len()
        .checked_sub(v.len())
        .and_then(|n| a.get(n..))
        .is_some_and(|a| eq(a, v, i))
}
fn attr_match(
    actual: &str,
    op: AttrOp,
    value: &str,
    insensitive: bool,
    b: &mut Budget,
) -> Result<bool, Error> {
    let a = actual.as_bytes();
    let v = value.as_bytes();
    if matches!(op, AttrOp::Contains | AttrOp::Includes) {
        b.work(
            a.len()
                .checked_mul(v.len().max(1))
                .ok_or(Error::Limit("selector/cascade work"))?
                .saturating_add(1),
        )?;
    } else {
        b.work(a.len().saturating_add(v.len()).saturating_add(1))?;
    }
    Ok(match op {
        AttrOp::Exists => true,
        AttrOp::Equal => eq(a, v, insensitive),
        AttrOp::Includes => {
            !v.is_empty()
                && !value.chars().any(html_space)
                && classes(actual).any(|s| eq(s.as_bytes(), v, insensitive))
        }
        AttrOp::Dash => {
            eq(a, v, insensitive) || (starts(a, v, insensitive) && a.get(v.len()) == Some(&b'-'))
        }
        AttrOp::Prefix => !v.is_empty() && starts(a, v, insensitive),
        AttrOp::Suffix => !v.is_empty() && ends(a, v, insensitive),
        AttrOp::Contains => !v.is_empty() && a.windows(v.len()).any(|x| eq(x, v, insensitive)),
    })
}
impl Compound {
    fn matches(&self, doc: &Document, id: NodeId, b: &mut Budget) -> Result<bool, Error> {
        b.work(1)?;
        let Some(NodeKind::Element { name, attributes }) = doc.node(id).map(|n| &n.kind) else {
            return Ok(false);
        };
        if let Some(tag) = &self.tag {
            b.work(name.len().saturating_add(tag.len()))?;
            if name != tag {
                return Ok(false);
            }
        }
        for simple in &self.simples {
            b.work(1)?;
            match simple {
                Simple::Id(value) => {
                    let Some(a) = attribute(attributes, "id", b)? else {
                        return Ok(false);
                    };
                    b.work(a.len().saturating_add(value.len()))?;
                    if a != value {
                        return Ok(false);
                    }
                }
                Simple::Root => {
                    if id != doc.html() {
                        return Ok(false);
                    }
                }
                Simple::Class(value) => {
                    let Some(a) = attribute(attributes, "class", b)? else {
                        return Ok(false);
                    };
                    b.work(
                        a.len()
                            .checked_mul(value.len().max(1))
                            .ok_or(Error::Limit("selector/cascade work"))?,
                    )?;
                    if !classes(a).any(|c| c == value) {
                        return Ok(false);
                    }
                }
                Simple::Attribute {
                    name,
                    op,
                    value,
                    insensitive,
                } => {
                    let Some(a) = attribute(attributes, name, b)? else {
                        return Ok(false);
                    };
                    if !attr_match(a, *op, value, *insensitive, b)? {
                        return Ok(false);
                    }
                }
            }
        }
        Ok(true)
    }
}
fn parent(doc: &Document, id: NodeId) -> Option<NodeId> {
    let p = doc.node(id)?.parent?;
    matches!(doc.node(p)?.kind, NodeKind::Element { .. }).then_some(p)
}
impl Selector {
    pub(crate) fn key(&self) -> Key {
        let c = self.parts.last().unwrap();
        if let Some(id) = c.simples.iter().find_map(|s| {
            if let Simple::Id(id) = s {
                Some(id)
            } else {
                None
            }
        }) {
            return Key::Id(id.clone());
        }
        if let Some(class) = c.simples.iter().find_map(|s| {
            if let Simple::Class(class) = s {
                Some(class)
            } else {
                None
            }
        }) {
            return Key::Class(class.clone());
        }
        if let Some(tag) = &c.tag {
            return Key::Tag(tag.clone());
        }
        Key::Universal
    }
    pub(crate) fn matches(
        &self,
        doc: &Document,
        id: NodeId,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        self.at(doc, self.parts.len() - 1, id, b)
    }
    fn at(&self, doc: &Document, index: usize, id: NodeId, b: &mut Budget) -> Result<bool, Error> {
        if !self.parts[index].matches(doc, id, b)? {
            return Ok(false);
        }
        if index == 0 {
            return Ok(true);
        }
        match self.combinators[index - 1] {
            Combinator::Child => {
                if let Some(p) = parent(doc, id) {
                    self.at(doc, index - 1, p, b)
                } else {
                    Ok(false)
                }
            }
            Combinator::Descendant => {
                let mut ancestor = parent(doc, id);
                while let Some(p) = ancestor {
                    b.work(1)?;
                    // Backtrack across matching ancestors: the nearest match may fail a prior child combinator.
                    if self.at(doc, index - 1, p, b)? {
                        return Ok(true);
                    }
                    ancestor = parent(doc, p);
                }
                Ok(false)
            }
        }
    }
}
