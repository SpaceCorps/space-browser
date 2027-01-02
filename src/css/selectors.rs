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
    has_negation: bool,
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
// Exact positive rightmost key proof; the parsed index stores it and the
// cascade selects it only from the corresponding live-element map lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyProof {
    Tag,
    Id(usize),
    Class(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IndexKind {
    Tag,
    Id,
    Class,
}
impl KeyProof {
    pub(crate) fn kind(self) -> IndexKind {
        match self {
            Self::Tag => IndexKind::Tag,
            Self::Id(_) => IndexKind::Id,
            Self::Class(_) => IndexKind::Class,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Universal,
    Tag(String),
    Id(String, usize),
    Class(String, usize),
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
                    compound.has_negation = true;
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
fn one(t: &[Token], b: &Budget, extra_simple_count: usize) -> Result<Option<Selector>, Error> {
    let mut c = Cursor { t: trim(t), i: 0 };
    let mut parts = Vec::new();
    let mut combinators = Vec::new();
    let mut specificity = Specificity::default();
    let mut simple_count = extra_simple_count;
    if simple_count > b.limits.max_simple_selectors {
        return Err(Error::Limit("simple selectors"));
    }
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
// Known generated-content branches in an author stylesheet selector list. The
// native DOM contains no pseudo-elements: validate the supported prefix and
// count the pseudo-element, but never put this branch in the matching index.
// Unknown or malformed branches still reject the complete selector list.
enum RuleBranch {
    Element(Selector),
    InertPseudo,
}

fn rule_branch(t: &[Token], b: &Budget) -> Result<Option<RuleBranch>, Error> {
    let t = trim(t);
    if let Some(i) = t.len().checked_sub(3) {
        let tail = &t[i..];
        if matches!(tail[0].kind, Kind::Colon)
            && matches!(tail[1].kind, Kind::Colon)
            && tail[0].end == tail[1].start
            && tail[1].end == tail[2].start
            && ident(&tail[2]).is_some_and(|name| {
                name.eq_ignore_ascii_case("before") || name.eq_ignore_ascii_case("after")
            })
        {
            // Permit a bare pseudo-element's implicit universal, or a terminal
            // pseudo attached directly to a supported selector. More complex
            // pseudo-element grammar is outside this deliberately narrow lane.
            let prefix = &t[..i];
            if prefix.is_empty() {
                if b.limits.max_simple_selectors < 1 {
                    return Err(Error::Limit("simple selectors"));
                }
                return Ok(Some(RuleBranch::InertPseudo));
            }
            if prefix.last().is_none_or(|last| last.end != tail[0].start)
                || prefix.last().is_some_and(space)
                || one(prefix, b, 1)?.is_none()
            {
                return Ok(None);
            }
            return Ok(Some(RuleBranch::InertPseudo));
        }
    }
    Ok(one(t, b, 0)?.map(RuleBranch::Element))
}

pub(crate) fn parse_list(t: &[Token], b: &mut Budget) -> Result<Option<Vec<Selector>>, Error> {
    let mut result = Vec::new();
    let mut branches = 0usize;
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
                let Some(branch) = rule_branch(&t[start..i], b)? else {
                    return Ok(None);
                };
                if branches >= b.limits.max_selectors {
                    return Err(Error::Limit("selectors"));
                }
                branches += 1;
                if let RuleBranch::Element(selector) = branch {
                    result.push(selector);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Ok(None);
    }
    let Some(branch) = rule_branch(&t[start..], b)? else {
        return Ok(None);
    };
    if let RuleBranch::Element(selector) = branch {
        result.push(selector);
    }
    b.selector(branches + 1)?;
    // A pseudo-only selector list has no generated-content implementation.
    Ok((!result.is_empty()).then_some(result))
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
// ID candidate lookup and inline style both need the first exact attribute.
// Traverse the same immutable attribute list once rather than twice. Length
// dispatch only compares bytes for one possible key; every visit and actual
// name comparison is charged. The general selector attribute API is unchanged.
pub(crate) fn cascade_id_style<'a>(
    attrs: &'a [Attribute],
    b: &mut Budget,
) -> Result<(Option<&'a str>, Option<&'a str>), Error> {
    let (mut id, mut style) = (None, None);
    for a in attrs {
        let n = a.name.len();
        b.work(n.saturating_add(1))?;
        match n {
            2 if id.is_none() => {
                b.work(2)?;
                if a.name == "id" {
                    id = Some(a.value.as_str());
                }
            }
            5 if style.is_none() => {
                b.work(5)?;
                if a.name == "style" {
                    style = Some(a.value.as_str());
                }
            }
            _ => {}
        }
        if id.is_some() && style.is_some() {
            break;
        }
    }
    Ok((id, style))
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
    fn matches(
        &self,
        ctx: &MatchContext<'_>,
        id: NodeId,
        known_key: Option<KeyProof>,
        defer_negation: bool,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        b.work(1)?;
        let doc = ctx.doc;
        let Some(NodeKind::Element { name, attributes }) = doc.node(id).map(|n| &n.kind) else {
            return Ok(false);
        };
        if let Some(tag) = &self.tag {
            if known_key == Some(KeyProof::Tag) {
                b.work(1)?;
            } else {
                b.work(name.len().saturating_add(tag.len()))?;
                if name != tag {
                    return Ok(false);
                }
            }
        }
        for (slot, simple) in self.simples.iter().enumerate() {
            b.work(1)?;
            match simple {
                Simple::Id(value) => {
                    if known_key == Some(KeyProof::Id(slot)) {
                        b.work(1)?;
                        continue;
                    }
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
                    if !defer_negation && inner.matches(ctx, id, None, false, b)? {
                        return Ok(false);
                    }
                }
                Simple::Class(value) => {
                    // This exact positive slot was selected by Selector::key,
                    // stored on its Indexed candidate and reached only from
                    // the current element's exact case-sensitive class-map
                    // lookup. No other slot (even a duplicate) is proven.
                    if known_key == Some(KeyProof::Class(slot)) {
                        b.work(1)?;
                        continue;
                    }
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
    fn matches_deferred_negations(
        &self,
        ctx: &MatchContext<'_>,
        id: NodeId,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        for simple in &self.simples {
            b.work(1)?;
            if let Simple::Not(inner) = simple
                && inner.matches(ctx, id, None, false, b)?
            {
                return Ok(false);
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
        if let Some((slot, id)) = c.simples.iter().enumerate().find_map(|(slot, s)| {
            if let Simple::Id(id) = s {
                Some((slot, id))
            } else {
                None
            }
        }) {
            return Key::Id(id.clone(), slot);
        }
        if let Some((slot, class)) = c.simples.iter().enumerate().find_map(|(slot, s)| {
            if let Simple::Class(class) = s {
                Some((slot, class))
            } else {
                None
            }
        }) {
            return Key::Class(class.clone(), slot);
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
        self.matches_indexed(ctx, id, None, b)
    }
    // A proof is available only in the cascade's current-element exact
    // tag/ID/class candidate lookup, never in the trusted query API.
    pub(crate) fn matches_indexed(
        &self,
        ctx: &MatchContext<'_>,
        id: NodeId,
        known_key: Option<KeyProof>,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        self.at(ctx, self.parts.len() - 1, id, known_key, b)
    }
    fn at(
        &self,
        ctx: &MatchContext<'_>,
        index: usize,
        id: NodeId,
        known_key: Option<KeyProof>,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        let doc = ctx.doc;
        let part = &self.parts[index];
        let defer_negation = index > 0 && part.has_negation;
        if !part.matches(ctx, id, known_key, defer_negation, b)? {
            return Ok(false);
        }
        if index == 0 {
            return Ok(true);
        }
        let left = match self.combinators[index - 1] {
            Combinator::Child => {
                if let Some(p) = parent(doc, id) {
                    self.at(ctx, index - 1, p, None, b)?
                } else {
                    false
                }
            }
            Combinator::Adjacent => {
                if let Some(p) = ctx.siblings.and_then(|s| s.previous(id)) {
                    self.at(ctx, index - 1, p, None, b)?
                } else {
                    false
                }
            }
            Combinator::Subsequent => {
                let Some(siblings) = ctx.siblings else {
                    return Ok(false);
                };
                let mut prev = siblings.previous(id);
                let mut found = false;
                while let Some(p) = prev {
                    b.work(1)?;
                    if self.at(ctx, index - 1, p, None, b)? {
                        found = true;
                        break;
                    }
                    prev = siblings.previous(p);
                }
                found
            }
            Combinator::Descendant => {
                let mut ancestor = parent(doc, id);
                let mut found = false;
                while let Some(p) = ancestor {
                    b.work(1)?;
                    if self.at(ctx, index - 1, p, None, b)? {
                        found = true;
                        break;
                    }
                    ancestor = parent(doc, p);
                }
                found
            }
        };
        if left && defer_negation {
            part.matches_deferred_negations(ctx, id, b)
        } else {
            Ok(left)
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

#[cfg(test)]
mod indexed_proof_tests {
    use super::*;
    use crate::html::{self, ScanMode};

    // Original eager, unproved traversal oracle. Only the internal test uses it.
    fn eager(
        selector: &Selector,
        ctx: &MatchContext<'_>,
        at: usize,
        id: NodeId,
        b: &mut Budget,
    ) -> Result<bool, Error> {
        if !selector.parts[at].matches(ctx, id, None, false, b)? {
            return Ok(false);
        }
        if at == 0 {
            return Ok(true);
        }
        match selector.combinators[at - 1] {
            Combinator::Child => match parent(ctx.doc, id) {
                Some(p) => eager(selector, ctx, at - 1, p, b),
                None => Ok(false),
            },
            Combinator::Adjacent => match ctx.siblings.and_then(|s| s.previous(id)) {
                Some(p) => eager(selector, ctx, at - 1, p, b),
                None => Ok(false),
            },
            Combinator::Descendant | Combinator::Subsequent => {
                let descendant = selector.combinators[at - 1] == Combinator::Descendant;
                let step = |id| {
                    if descendant {
                        parent(ctx.doc, id)
                    } else {
                        ctx.siblings.and_then(|s| s.previous(id))
                    }
                };
                let mut next = step(id);
                while let Some(p) = next {
                    b.work(1)?;
                    if eager(selector, ctx, at - 1, p, b)? {
                        return Ok(true);
                    }
                    next = step(p);
                }
                Ok(false)
            }
        }
    }

    #[test]
    fn exact_live_positive_key_and_deferred_negation_match_eager_oracle() {
        let doc=html::parse(b"<main class='root'><section class='parent skip'><section class=parent><p id=a class='hit other hit' data-x=off>A</p><!--gap--><p id=b CLASS='hit other' class='bad' data-x=ON>B</p><p id=c class='HIT other'>C</p><p id=d class=other>D</p><p id=e class='hit other skip'>E</p></section></section><p id=f class='hit other'>F</p></main>",html::Limits::default(),ScanMode::Auto).unwrap();
        let mut b = Budget::new(super::super::Limits::default()).unwrap();
        let siblings = SiblingIndex::build(&doc, &mut b).unwrap();
        let class = ClassAttributeIndex::build(&doc, &mut b).unwrap().unwrap();
        let ctx = MatchContext {
            doc: &doc,
            siblings: Some(&siblings),
            class_attributes: Some(&class),
        };
        for source in [
            ".hit.hit.other:not(.skip)",
            ".hit:not(.other[data-x=ON i])",
            ".root > .parent:not(.skip) .hit.other",
            ".root .parent:not(.skip) .hit:not(.skip)",
            ".root .parent > .hit:not(.skip):not([data-x=on i])",
            ".hit:not([data-x=off]) + .hit.other",
            ".hit:not([data-x=on i]) ~ .hit:not(.skip)",
            ".parent:not(.skip) > .hit:not(:first-child)",
            ":not(.parent) > p.hit",
            "#a.hit:not(.skip)",
            "#a#a:not(.skip)",
            "#a#b:not(.skip)",
            "p:not(.skip)[data-x=off]",
            ".parent p:not(.skip)",
            "p:not(.skip)",
            ".missing .hit:not([data-x*=off])",
        ] {
            let tokens = super::super::syntax::lex(source, &mut b).unwrap();
            let list = parse_list(&tokens, &mut b).unwrap().unwrap();
            let selector = &list[0];
            for (i, node) in doc.nodes().iter().enumerate() {
                if !matches!(node.kind, NodeKind::Element { .. }) {
                    continue;
                }
                let id = NodeId::from_index(i as u32).unwrap();
                let expected = eager(selector, &ctx, selector.parts.len() - 1, id, &mut b).unwrap();
                let unproved = selector.matches(&ctx, id, &mut b).unwrap();
                assert_eq!(unproved, expected, "unproved {source} {id:?}");
                let proof = match selector.key() {
                    Key::Class(key, slot) => {
                        let actual = ctx.class_attribute(id, &mut b).unwrap().unwrap_or("");
                        let mut proven = false;
                        for token in classes(actual) {
                            if token == key {
                                proven = true;
                                assert_eq!(
                                    selector
                                        .matches_indexed(
                                            &ctx,
                                            id,
                                            Some(KeyProof::Class(slot)),
                                            &mut b
                                        )
                                        .unwrap(),
                                    expected,
                                    "class proof {source} {id:?}"
                                );
                            }
                        }
                        proven.then_some(KeyProof::Class(slot))
                    }
                    Key::Id(key, slot) => {
                        let NodeKind::Element { attributes, .. } = &node.kind else {
                            unreachable!()
                        };
                        (attribute(attributes, "id", &mut b).unwrap() == Some(key.as_str()))
                            .then_some(KeyProof::Id(slot))
                    }
                    Key::Tag(key) => {
                        let NodeKind::Element { name, .. } = &node.kind else {
                            unreachable!()
                        };
                        (name == &key).then_some(KeyProof::Tag)
                    }
                    Key::Universal => continue,
                };
                if let Some(proof) = proof {
                    assert_eq!(
                        selector
                            .matches_indexed(&ctx, id, Some(proof), &mut b)
                            .unwrap(),
                        expected,
                        "exact proof {source} {id:?}"
                    );
                } else {
                    assert!(!expected, "mismatched key {source} {id:?}")
                }
            }
        }
    }

    #[test]
    fn combined_attribute_scan_matches_original_first_exact_values_and_limits() {
        let doc = html::parse(
            b"<p id=first style='color:red' class=a>Text</p>",
            html::Limits::default(),
            ScanMode::Auto,
        )
        .unwrap();
        let NodeKind::Element { attributes, .. } =
            &doc.node(doc.first_element("p").unwrap()).unwrap().kind
        else {
            panic!("element")
        };
        let mut attrs = attributes.clone();
        let mut second = attrs[0].clone();
        second.name = "id".into();
        second.value = "second".into();
        attrs.push(second.clone());
        second.name = "style".into();
        second.value = "color:blue".into();
        attrs.push(second.clone());
        second.name = "ID".into();
        second.value = "upper".into();
        attrs.insert(0, second);
        for sequence in [&attrs[..], &attrs[2..], &attrs[0..1], &[][..]] {
            let mut reference = Budget::new(super::super::Limits::default()).unwrap();
            let expected = (
                attribute(sequence, "id", &mut reference).unwrap(),
                attribute(sequence, "style", &mut reference).unwrap(),
            );
            let mut optimized = Budget::new(super::super::Limits::default()).unwrap();
            assert_eq!(
                cascade_id_style(sequence, &mut optimized).unwrap(),
                expected
            );
        }
        let mut tiny = Budget::new(super::super::Limits {
            max_match_work: 1,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            cascade_id_style(&attrs, &mut tiny),
            Err(Error::Limit("selector/cascade work"))
        );
    }
}

#[cfg(test)]
mod inert_pseudo_tests {
    use super::*;
    use crate::{css, html, layout};

    fn document(markup: &str) -> html::Document {
        html::parse(
            markup.as_bytes(),
            html::Limits::default(),
            html::ScanMode::Auto,
        )
        .unwrap()
    }

    #[test]
    fn actual_company_border_box_reset_survives_inert_pseudo_branches() {
        let doc = document(
            "<style>*,*::before,*::after{box-sizing:border-box} \
             article{width:100px;padding:10px;background-color:red} \
             article::before,article::after{width:7px;background-color:blue}</style>\
             <article>X</article>",
        );
        let styles = css::compute(&doc, &[], css::Limits::default()).unwrap();
        let owner = doc.first_element("article").unwrap();
        assert_eq!(
            styles.get(owner, css::Property::BoxSizing),
            Some("border-box")
        );
        let list = layout::layout(
            &doc,
            &styles,
            layout::Viewport {
                width: 411,
                height: 587,
            },
            layout::Limits::default(),
        )
        .unwrap();
        let red = layout::DrawKind::Fill(layout::Color(255, 0, 0, 255));
        let blue = layout::DrawKind::Fill(layout::Color(0, 0, 255, 255));
        let fills: Vec<_> = list.commands().iter().filter(|c| c.kind == red).collect();
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].node, owner);
        assert_eq!(fills[0].rect.width, 100);
        assert!(!list.commands().iter().any(|c| c.kind == blue));

        let control = document(
            "<style>article{width:100px;padding:10px;background-color:red}</style><article>X</article>",
        );
        let control_styles = css::compute(&control, &[], css::Limits::default()).unwrap();
        let control_list = layout::layout(
            &control,
            &control_styles,
            layout::Viewport {
                width: 411,
                height: 587,
            },
            layout::Limits::default(),
        )
        .unwrap();
        assert_eq!(
            control_list
                .commands()
                .iter()
                .find(|c| c.kind == red)
                .unwrap()
                .rect
                .width,
            120
        );
    }

    #[test]
    fn only_known_terminal_pseudos_are_inert_not_forgiving() {
        let mut b = Budget::new(css::Limits::default()).unwrap();
        for source in [
            "p, q::unknown",
            "p, q::before:hover",
            "p, q::before::after",
            "p, q: :before",
            "p, q:: before",
            "p, q:not(::before)",
            "p, q > ::before",
            "p, q ::before",
            "p, q::before > a",
            "p, q:unknown::after",
        ] {
            let tokens = css::syntax::lex(source, &mut b).unwrap();
            assert!(parse_list(&tokens, &mut b).unwrap().is_none(), "{source}");
        }
        let tokens = css::syntax::lex("p, q.hit::BEFORE, ::after", &mut b).unwrap();
        let before = b.stats.selectors;
        let parsed = parse_list(&tokens, &mut b).unwrap().unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(b.stats.selectors - before, 3);

        let tokens = css::syntax::lex("::before, q::after", &mut b).unwrap();
        assert!(parse_list(&tokens, &mut b).unwrap().is_none());
    }

    #[test]
    fn inert_pseudo_branches_cannot_evade_selector_or_simple_caps() {
        let mut b = Budget::new(css::Limits {
            max_selectors: 2,
            ..css::Limits::default()
        })
        .unwrap();
        let tokens = css::syntax::lex("p, q::before, q::after", &mut b).unwrap();
        assert!(matches!(
            parse_list(&tokens, &mut b),
            Err(Error::Limit("selectors"))
        ));

        let mut b = Budget::new(css::Limits {
            max_simple_selectors: 1,
            ..css::Limits::default()
        })
        .unwrap();
        let tokens = css::syntax::lex("p, .x::before", &mut b).unwrap();
        assert!(matches!(
            parse_list(&tokens, &mut b),
            Err(Error::Limit("simple selectors"))
        ));
    }

    #[test]
    fn actual_hero_percentage_and_search_control_computed_reset() {
        let card_rules = ".demo{width:100%;max-width:570px;padding:clamp(18px,2.4vw,36px);border:1px solid #fff;background:#fff} .search input{width:100%;height:44px;padding:0 44px 0 40px;border:1px solid #111}";
        let mut measurements = Vec::new();
        for reset in ["", "*,*::before,*::after{box-sizing:border-box}"] {
            let markup = format!(
                "<style>body{{margin:0}}.column{{width:300px}}{reset}{card_rules}</style><main class=column><div class=demo>Sample sale</div><div class=search><input type=search placeholder=Search></div></main>"
            );
            let doc = document(&markup);
            let styles = css::compute_with_viewport(
                &doc,
                &[],
                css::Limits::default(),
                css::MediaViewport {
                    width: 411,
                    height: 587,
                },
            )
            .unwrap();
            let card = css::query_basic(&doc, ".demo", 1).unwrap().unwrap()[0];
            let input = doc.first_element("input").unwrap();
            assert_eq!(
                css::query_basic(&doc, ".demo,.demo::before", 2).unwrap(),
                None
            );
            let list = layout::layout(
                &doc,
                &styles,
                layout::Viewport {
                    width: 411,
                    height: 587,
                },
                layout::Limits::default(),
            )
            .unwrap();
            let fill = list
                .commands()
                .iter()
                .find(|c| c.node == card && c.kind == layout::DrawKind::Fill(layout::Color::WHITE))
                .unwrap();
            measurements.push((
                fill.rect.width,
                styles
                    .get(input, css::Property::BoxSizing)
                    .unwrap()
                    .to_owned(),
            ));
        }
        assert_eq!(
            measurements,
            [
                (338, "content-box".to_owned()),
                (300, "border-box".to_owned())
            ]
        );
    }
}
