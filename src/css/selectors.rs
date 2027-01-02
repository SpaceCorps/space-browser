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
    Adjacent,
    Subsequent,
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
    FirstChild,
    LastChild,
    OnlyChild,
    Not(Box<Compound>),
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
            bytes = bytes.saturating_add(part.retained_dynamic_bytes());
        }
        bytes
    }
}
impl Compound {
    fn retained_dynamic_bytes(&self) -> usize {
        let mut bytes = self
            .tag
            .as_ref()
            .map_or(0, String::capacity)
            .saturating_add(
                self.simples
                    .capacity()
                    .saturating_mul(std::mem::size_of::<Simple>()),
            );
        for simple in &self.simples {
            bytes = bytes.saturating_add(match simple {
                Simple::Root | Simple::FirstChild | Simple::LastChild | Simple::OnlyChild => 0,
                Simple::Id(s) | Simple::Class(s) => s.capacity(),
                Simple::Attribute { name, value, .. } => {
                    name.capacity().saturating_add(value.capacity())
                }
                Simple::Not(inner) => {
                    std::mem::size_of::<Compound>().saturating_add(inner.retained_dynamic_bytes())
                }
            });
        }
        bytes
    }
    fn needs_class_attributes(&self) -> bool {
        self.simples.iter().any(|simple| match simple {
            Simple::Class(_) => true,
            Simple::Not(inner) => inner.needs_class_attributes(),
            _ => false,
        })
    }
    fn needs_siblings(&self) -> bool {
        self.simples.iter().any(|simple| match simple {
            Simple::FirstChild | Simple::LastChild | Simple::OnlyChild => true,
            Simple::Not(inner) => inner.needs_siblings(),
            _ => false,
        })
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
// Only the outer compound permits :not; recursive parsing is at most one level.
fn compound_selector(
    c: &mut Cursor<'_>,
    b: &Budget,
    specificity: &mut Specificity,
    simple_count: &mut usize,
    allow_not: bool,
) -> Result<Option<Compound>, Error> {
    let mut compound = Compound::default();
    let mut valid = false;
    if let Some(tag) = c.ident() {
        compound.tag = Some(tag.to_ascii_lowercase());
        specificity.2 = specificity.2.saturating_add(1);
        valid = true;
    } else if c.delim('*') {
        valid = true;
    }
    if valid && !allow_not {
        *simple_count += 1;
        if *simple_count > b.limits.max_simple_selectors {
            return Err(Error::Limit("simple selectors"));
        }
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
                let Some(name) = c.ident() else {
                    return Ok(None);
                };
                if name.eq_ignore_ascii_case("not") {
                    // A functional pseudo must have its opening parenthesis immediately
                    // after the name. Restrict its argument to exactly one compound.
                    if !allow_not
                        || c.peek().is_none_or(|t| t.start != c.t[c.i - 1].end)
                        || !c.kind(&Kind::Lparen)
                    {
                        return Ok(None);
                    }
                    c.ws();
                    let Some(inner) = compound_selector(c, b, specificity, simple_count, false)?
                    else {
                        return Ok(None);
                    };
                    c.ws();
                    if !c.kind(&Kind::Rparen) {
                        return Ok(None);
                    }
                    // :not contributes its argument's specificity only.
                    Simple::Not(Box::new(inner))
                } else {
                    specificity.1 = specificity.1.saturating_add(1);
                    match name.to_ascii_lowercase().as_str() {
                        "root" => Simple::Root,
                        "first-child" => Simple::FirstChild,
                        "last-child" => Simple::LastChild,
                        "only-child" => Simple::OnlyChild,
                        _ => return Ok(None),
                    }
                }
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
        *simple_count += 1;
        if *simple_count > b.limits.max_simple_selectors {
            return Err(Error::Limit("simple selectors"));
        }
    }
    if !valid {
        return Ok(None);
    }
    Ok(Some(compound))
}
fn one(t: &[Token], b: &Budget) -> Result<Option<Selector>, Error> {
    let mut c = Cursor { t: trim(t), i: 0 };
    let mut parts = Vec::new();
    let mut combinators = Vec::new();
    let mut specificity = Specificity::default();
    let mut simple_count = 0usize;
    loop {
        let Some(compound) =
            compound_selector(&mut c, b, &mut specificity, &mut simple_count, true)?
        else {
            return Ok(None);
        };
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
        } else if c.delim('+') {
            c.ws();
            combinators.push(Combinator::Adjacent);
        } else if c.delim('~') {
            c.ws();
            combinators.push(Combinator::Subsequent);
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
// Build only when a parsed selector needs sibling relations. Direct sibling
// links come from the actual tree (not arena creation order: HTML recovery can
// reparent nodes). Two compact NodeId-niche arrays, at most 8 MiB decimal.
const MAX_SIBLING_NODES: usize = 1_000_000;
pub(crate) struct SiblingIndex {
    previous: Vec<Option<NodeId>>,
    next: Vec<Option<NodeId>>,
}
impl SiblingIndex {
    pub(crate) fn build(doc: &Document, b: &mut Budget) -> Result<Self, Error> {
        let count = doc.nodes().len();
        if count > MAX_SIBLING_NODES {
            return Err(Error::Limit("sibling index nodes"));
        }
        b.work(count)?;
        let mut previous = Vec::new();
        let mut next = Vec::new();
        previous
            .try_reserve_exact(count)
            .map_err(|_| Error::Limit("sibling index allocation"))?;
        next.try_reserve_exact(count)
            .map_err(|_| Error::Limit("sibling index allocation"))?;
        previous.resize(count, None);
        next.resize(count, None);
        for (i, node) in doc.nodes().iter().enumerate() {
            if node.first_child.is_none() {
                continue;
            }
            let Some(parent) = NodeId::from_index(i as u32) else {
                return Err(Error::Limit("sibling index nodes"));
            };
            let mut last: Option<NodeId> = None;
            for child in doc.children(parent) {
                b.work(1)?;
                if !matches!(
                    doc.node(child).map(|n| &n.kind),
                    Some(NodeKind::Element { .. })
                ) {
                    continue;
                }
                previous[child.index() as usize] = last;
                if let Some(p) = last {
                    next[p.index() as usize] = Some(child);
                }
                last = Some(child);
            }
        }
        Ok(Self { previous, next })
    }
    fn previous(&self, id: NodeId) -> Option<NodeId> {
        self.previous.get(id.index() as usize).copied().flatten()
    }
    fn next(&self, id: NodeId) -> Option<NodeId> {
        self.next.get(id.index() as usize).copied().flatten()
    }
}
// Cache only the exact attribute slot, not computed matches or class tokens.
// This saves repeated class-name attribute scans while all token membership
// checks still use the existing bounded exact-token algorithm. The index is
// attached to one immutable Document and never enters a parsed-sheet cache.
const MAX_CLASS_ATTRIBUTE_INDEX_NODES: usize = 1_000_000;
pub(crate) struct ClassAttributeIndex<'a> {
    doc: &'a Document,
    slots: Vec<Option<std::num::NonZeroU32>>,
}
impl<'a> ClassAttributeIndex<'a> {
    pub(crate) fn build(doc: &'a Document, b: &mut Budget) -> Result<Option<Self>, Error> {
        let count = doc.nodes().len();
        if count > MAX_CLASS_ATTRIBUTE_INDEX_NODES {
            return Ok(None);
        }
        b.work(count)?;
        let mut slots = Vec::new();
        if slots.try_reserve_exact(count).is_err() {
            return Ok(None);
        }
        for node in doc.nodes() {
            let mut slot = None;
            if let NodeKind::Element { attributes, .. } = &node.kind {
                for (i, attr) in attributes.iter().enumerate() {
                    // Same exact attribute name comparison and charge as attribute().
                    b.work(
                        attr.name
                            .len()
                            .saturating_add("class".len())
                            .saturating_add(1),
                    )?;
                    if attr.name == "class" {
                        let raw = u32::try_from(i.saturating_add(1))
                            .map_err(|_| Error::Limit("class attribute index"))?;
                        slot = std::num::NonZeroU32::new(raw);
                        break;
                    }
                }
            }
            slots.push(slot);
        }
        Ok(Some(Self { doc, slots }))
    }
}
pub(crate) struct MatchContext<'a> {
    pub doc: &'a Document,
    pub siblings: Option<&'a SiblingIndex>,
    pub class_attributes: Option<&'a ClassAttributeIndex<'a>>,
}
impl<'a> MatchContext<'a> {
    pub(crate) fn class_attribute(
        &self,
        id: NodeId,
        b: &mut Budget,
    ) -> Result<Option<&'a str>, Error> {
        let Some(NodeKind::Element { attributes, .. }) = self.doc.node(id).map(|n| &n.kind) else {
            return Ok(None);
        };
        if let Some(index) = self
            .class_attributes
            .filter(|idx| std::ptr::eq(idx.doc, self.doc))
        {
            b.work(1)?;
            if let Some(slot) = index.slots.get(id.index() as usize) {
                if let Some(slot) = slot {
                    if let Some(attr) = attributes.get((slot.get() - 1) as usize) {
                        // A slot is only created for this same immutable DOM element.
                        // Verify the exact name before using its value; a malformed
                        // slot must fall back to the original first-match scan.
                        b.work(
                            attr.name
                                .len()
                                .saturating_add("class".len())
                                .saturating_add(1),
                        )?;
                        if attr.name == "class" {
                            return Ok(Some(&attr.value));
                        }
                    }
                } else {
                    return Ok(None);
                }
            }
        }
        attribute(attributes, "class", b)
    }
}
impl Compound {
    fn matches(&self, ctx: &MatchContext<'_>, id: NodeId, b: &mut Budget) -> Result<bool, Error> {
        b.work(1)?;
        let doc = ctx.doc;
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
                Simple::FirstChild | Simple::LastChild | Simple::OnlyChild => {
                    let Some(siblings) = ctx.siblings else {
                        return Ok(false);
                    };
                    let matched = match simple {
                        Simple::FirstChild => siblings.previous(id).is_none(),
                        Simple::LastChild => siblings.next(id).is_none(),
                        Simple::OnlyChild => {
                            siblings.previous(id).is_none() && siblings.next(id).is_none()
                        }
                        _ => unreachable!(),
                    };
                    if !matched {
                        return Ok(false);
                    }
                }
                Simple::Not(inner) => {
                    // The inner match charges the ordinary compound, attribute and
                    // sibling work; errors must propagate, never become a negated match.
                    if inner.matches(ctx, id, b)? {
                        return Ok(false);
                    }
                }
                Simple::Class(value) => {
                    let Some(a) = ctx.class_attribute(id, b)? else {
                        return Ok(false);
                    };
                    // Class splitting scans the attribute once. String equality rejects
                    // unequal lengths without comparing bytes; equal-length comparisons
                    // consume at most the disjoint token lengths in this same attribute.
                    // Include a per-token bound as well, rather than charging a quadratic
                    // substring search which this exact-token algorithm does not perform.
                    b.work(
                        a.len()
                            .saturating_mul(3)
                            .saturating_add(value.len())
                            .saturating_add(1),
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
    pub(crate) fn needs_class_attributes(&self) -> bool {
        self.parts.iter().any(Compound::needs_class_attributes)
    }
    pub(crate) fn needs_siblings(&self) -> bool {
        self.combinators
            .iter()
            .any(|c| matches!(c, Combinator::Adjacent | Combinator::Subsequent))
            || self.parts.iter().any(Compound::needs_siblings)
    }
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
        ctx: &MatchContext<'_>,
        id: NodeId,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        self.at(ctx, self.parts.len() - 1, id, b)
    }
    fn at(
        &self,
        ctx: &MatchContext<'_>,
        index: usize,
        id: NodeId,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        let doc = ctx.doc;
        if !self.parts[index].matches(ctx, id, b)? {
            return Ok(false);
        }
        if index == 0 {
            return Ok(true);
        }
        match self.combinators[index - 1] {
            Combinator::Child => {
                if let Some(p) = parent(doc, id) {
                    self.at(ctx, index - 1, p, b)
                } else {
                    Ok(false)
                }
            }
            Combinator::Adjacent => {
                if let Some(p) = ctx.siblings.and_then(|s| s.previous(id)) {
                    self.at(ctx, index - 1, p, b)
                } else {
                    Ok(false)
                }
            }
            Combinator::Subsequent => {
                let Some(siblings) = ctx.siblings else {
                    return Ok(false);
                };
                let mut prev = siblings.previous(id);
                while let Some(p) = prev {
                    b.work(1)?;
                    if self.at(ctx, index - 1, p, b)? {
                        return Ok(true);
                    }
                    prev = siblings.previous(p);
                }
                Ok(false)
            }
            Combinator::Descendant => {
                let mut ancestor = parent(doc, id);
                while let Some(p) = ancestor {
                    b.work(1)?;
                    // Backtrack across matching ancestors: the nearest match may fail a prior child combinator.
                    if self.at(ctx, index - 1, p, b)? {
                        return Ok(true);
                    }
                    ancestor = parent(doc, p);
                }
                Ok(false)
            }
        }
    }
}

#[cfg(test)]
mod class_attribute_index_tests {
    use super::*;
    use crate::html::{self, ScanMode};
    #[test]
    fn slot_is_compact_and_cross_document_index_is_not_authoritative() {
        assert_eq!(std::mem::size_of::<Option<std::num::NonZeroU32>>(), 4);
        let a = html::parse(
            b"<p id=x class=first data-other=alpha>One</p>",
            html::Limits::default(),
            ScanMode::Auto,
        )
        .unwrap();
        let c = html::parse(
            b"<p class=second id=x data-other=beta>Two</p>",
            html::Limits::default(),
            ScanMode::Auto,
        )
        .unwrap();
        let mut budget = Budget::new(super::super::Limits::default()).unwrap();
        let index = ClassAttributeIndex::build(&a, &mut budget)
            .unwrap()
            .unwrap();
        let aid = a.first_element("p").unwrap();
        let cid = c.first_element("p").unwrap();
        assert_eq!(aid, cid);
        let ctx = MatchContext {
            doc: &a,
            siblings: None,
            class_attributes: Some(&index),
        };
        assert_eq!(
            ctx.class_attribute(aid, &mut budget).unwrap(),
            Some("first")
        );
        let wrong = MatchContext {
            doc: &c,
            siblings: None,
            class_attributes: Some(&index),
        };
        assert_eq!(
            wrong.class_attribute(cid, &mut budget).unwrap(),
            Some("second")
        );
        let short = ClassAttributeIndex {
            doc: &a,
            slots: Vec::new(),
        };
        let ctx = MatchContext {
            doc: &a,
            siblings: None,
            class_attributes: Some(&short),
        };
        assert_eq!(
            ctx.class_attribute(aid, &mut budget).unwrap(),
            Some("first")
        );
        let mut bad = ClassAttributeIndex::build(&a, &mut budget)
            .unwrap()
            .unwrap();
        bad.slots[aid.index() as usize] = std::num::NonZeroU32::new(1); // points at id, not class
        let ctx = MatchContext {
            doc: &a,
            siblings: None,
            class_attributes: Some(&bad),
        };
        assert_eq!(
            ctx.class_attribute(aid, &mut budget).unwrap(),
            Some("first")
        );
        bad.slots[aid.index() as usize] = std::num::NonZeroU32::new(u32::MAX);
        let ctx = MatchContext {
            doc: &a,
            siblings: None,
            class_attributes: Some(&bad),
        };
        assert_eq!(
            ctx.class_attribute(aid, &mut budget).unwrap(),
            Some("first")
        );
        let invalid = NodeId::from_index(1000).unwrap();
        assert_eq!(ctx.class_attribute(invalid, &mut budget).unwrap(), None);
        let mut small = Budget::new(super::super::Limits {
            max_match_work: 1,
            ..Default::default()
        })
        .unwrap();
        assert!(matches!(
            ClassAttributeIndex::build(&a, &mut small),
            Err(Error::Limit("selector/cascade work"))
        ));
    }

    #[test]
    fn original_first_attribute_and_case_semantics_remain_exact() {
        let doc = html::parse(
            b"<p CLASS=MiXeD class=second data-other=alpha>Text</p>",
            html::Limits::default(),
            ScanMode::Auto,
        )
        .unwrap();
        let id = doc.first_element("p").unwrap();
        let mut b = Budget::new(super::super::Limits::default()).unwrap();
        let idx = ClassAttributeIndex::build(&doc, &mut b).unwrap().unwrap();
        let ctx = MatchContext {
            doc: &doc,
            siblings: None,
            class_attributes: Some(&idx),
        };
        let Some(NodeKind::Element { attributes, .. }) = doc.node(id).map(|n| &n.kind) else {
            panic!("expected element")
        };
        assert_eq!(
            attribute(attributes, "class", &mut b).unwrap(),
            Some("MiXeD")
        );
        assert_eq!(ctx.class_attribute(id, &mut b).unwrap(), Some("MiXeD"));
        let style = super::super::compute(
            &doc,
            &[".MiXeD{color:red}.mixed{color:blue}.second{color:green}"],
            super::super::Limits::default(),
        )
        .unwrap();
        assert_eq!(style.get(id, super::super::Property::Color), Some("red"));
    }
}
