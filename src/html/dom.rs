//! Compact arena DOM and a conservative subset of HTML tree construction.
use super::{Attribute, Doctype, Error, Limits, ScanMode, Stats, Token, Tokenizer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct NodeId(std::num::NonZeroU32);
impl NodeId {
    pub const ROOT: Self = Self(std::num::NonZeroU32::MIN);
    /// Numeric arena index; the internal one-based representation gives Option<NodeId>
    /// a four-byte niche instead of a separate discriminant.
    pub const fn index(self) -> u32 {
        self.0.get() - 1
    }
    pub const fn from_index(index: u32) -> Option<Self> {
        match index.checked_add(1) {
            Some(n) => match std::num::NonZeroU32::new(n) {
                Some(n) => Some(Self(n)),
                None => None,
            },
            None => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Document,
    Doctype(Box<Doctype>),
    Element {
        name: String,
        attributes: Vec<Attribute>,
    },
    Text(String),
    Comment(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub next_sibling: Option<NodeId>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    nodes: Vec<Node>,
    html: NodeId,
    head: NodeId,
    body: NodeId,
    payload_bytes: usize,
    stats: Stats,
    tree_recoveries: u64,
}
/// A fixture-only edit of one existing leaf text node. No markup is parsed and no node or
/// attribute is created. The expected old text makes a batch generation-safe within its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixtureTextEdit {
    pub node: NodeId,
    pub expected: String,
    pub replacement: String,
}
impl Document {
    /// A narrow text-only subset for explicitly trusted interactive fixture documents. Only
    /// ordinary body elements with a single existing Text child can be updated. This does not
    /// implement the general DOM `textContent` replacement algorithm for arbitrary trees.
    pub fn fixture_text_child(&self, element: NodeId) -> Option<NodeId> {
        let n = self.node(element)?;
        let NodeKind::Element { name, .. } = &n.kind else {
            return None;
        };
        if !matches!(
            name.as_str(),
            "p" | "div"
                | "span"
                | "button"
                | "label"
                | "output"
                | "li"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "strong"
                | "em"
                | "b"
                | "i"
                | "small"
        ) {
            return None;
        }
        let child = n.first_child?;
        if n.last_child != Some(child) || !matches!(self.node(child)?.kind, NodeKind::Text(_)) {
            return None;
        }
        let mut ancestor = n.parent;
        // Bounded by the actual arena. Exclude head and raw/script/style/form value contexts.
        for _ in 0..self.nodes.len() {
            let id = ancestor?;
            if id == self.body {
                return Some(child);
            }
            let a = self.node(id)?;
            if matches!(&a.kind, NodeKind::Element { name, .. } if matches!(name.as_str(), "script" | "style" | "textarea" | "template" | "noscript" | "svg" | "math"))
            {
                return None;
            }
            ancestor = a.parent;
        }
        None
    }
    /// Transactional, bounded fixture patch. Check the entire batch before changing any text or
    /// payload accounting. Keep existing arena IDs/tree links; empty text remains an empty leaf.
    pub fn apply_fixture_text_edits(&mut self, edits: &[FixtureTextEdit]) -> Result<(), Error> {
        if edits.len() > 64 || self.nodes.len() > 1024 || self.payload_bytes > 256 * 1024 {
            return Err(Error::Limit("fixture DOM edits"));
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut removed = 0usize;
        let mut added = 0usize;
        for edit in edits {
            if !seen.insert(edit.node)
                || edit.expected.len() > 4096
                || edit.replacement.len() > 4096
            {
                return Err(Error::Limit("fixture text edits"));
            }
            let Some(n) = self.node(edit.node) else {
                return Err(Error::Limit("fixture text target"));
            };
            if !matches!(&n.kind, NodeKind::Text(s) if s == &edit.expected)
                || n.parent.and_then(|id| self.fixture_text_child(id)) != Some(edit.node)
            {
                return Err(Error::Limit("fixture stale or invalid text target"));
            }
            removed = removed
                .checked_add(edit.expected.len())
                .ok_or(Error::Limit("fixture text bytes"))?;
            added = added
                .checked_add(edit.replacement.len())
                .ok_or(Error::Limit("fixture text bytes"))?;
        }
        if added > 64 * 1024 || removed > 64 * 1024 {
            return Err(Error::Limit("fixture text bytes"));
        }
        let payload = self
            .payload_bytes
            .checked_sub(removed)
            .and_then(|n| n.checked_add(added))
            .filter(|n| *n <= 256 * 1024)
            .ok_or(Error::Limit("fixture DOM bytes"))?;
        for edit in edits {
            self.nodes[edit.node.index() as usize].kind = NodeKind::Text(edit.replacement.clone());
        }
        self.payload_bytes = payload;
        debug_assert!(self.validate_links());
        Ok(())
    }
    pub fn root(&self) -> NodeId {
        NodeId::ROOT
    }
    pub fn html(&self) -> NodeId {
        self.html
    }
    pub fn head(&self) -> NodeId {
        self.head
    }
    pub fn body(&self) -> NodeId {
        self.body
    }
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index() as usize)
    }
    pub fn payload_bytes(&self) -> usize {
        self.payload_bytes
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn tree_recoveries(&self) -> u64 {
        self.tree_recoveries
    }
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            document: self,
            next: self.node(id).and_then(|n| n.first_child),
        }
    }
    pub fn first_element(&self, name: &str) -> Option<NodeId> {
        self.nodes
            .iter()
            .position(|n| matches!(&n.kind,NodeKind::Element{name:n,..} if n==name))
            .map(|n| NodeId::from_index(n as u32).unwrap())
    }
    /// Iterative ordered descendant text; comments and element attributes do not contribute.
    pub fn text_content(&self, id: NodeId) -> Option<String> {
        self.node(id)?;
        let mut result = String::new();
        let mut current = Some(id);
        while let Some(n) = current {
            let node = self.node(n)?;
            if let NodeKind::Text(s) = &node.kind {
                result.push_str(s);
            }
            if let Some(child) = node.first_child {
                current = Some(child);
                continue;
            }
            let mut up = n;
            loop {
                if up == id {
                    current = None;
                    break;
                }
                let node = self.node(up)?;
                if let Some(next) = node.next_sibling {
                    current = Some(next);
                    break;
                }
                up = node.parent?;
            }
        }
        Some(result)
    }
    /// Tree links are checked independently of parser insertion logic; useful in fuzz/regression tests.
    pub fn validate_links(&self) -> bool {
        if self.nodes.is_empty() || self.nodes[0].parent.is_some() {
            return false;
        }
        let mut seen = vec![false; self.nodes.len()];
        seen[0] = true;
        for (i, p) in self.nodes.iter().enumerate() {
            let mut child = p.first_child;
            let mut last = None;
            while let Some(id) = child {
                let Some(n) = self.node(id) else { return false };
                let index = id.index() as usize;
                if index <= i
                    || seen[index]
                    || n.parent != Some(NodeId::from_index(i as u32).unwrap())
                {
                    return false;
                }
                seen[index] = true;
                last = Some(id);
                child = n.next_sibling;
            }
            if last != p.last_child {
                return false;
            }
            if matches!(
                p.kind,
                NodeKind::Text(_) | NodeKind::Comment(_) | NodeKind::Doctype(_)
            ) && p.first_child.is_some()
            {
                return false;
            }
        }
        seen.into_iter().all(|v| v)
            && matches!(self.node(self.html).map(|n|&n.kind),Some(NodeKind::Element{name,..}) if name=="html")
            && matches!(self.node(self.head).map(|n|&n.kind),Some(NodeKind::Element{name,..}) if name=="head")
            && matches!(self.node(self.body).map(|n|&n.kind),Some(NodeKind::Element{name,..}) if name=="body")
    }
}
pub struct Children<'a> {
    document: &'a Document,
    next: Option<NodeId>,
}
impl Iterator for Children<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<Self::Item> {
        let id = self.next?;
        self.next = self.document.node(id)?.next_sibling;
        Some(id)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    BeforeHtml,
    BeforeHead,
    InHead,
    AfterHead,
    InBody,
    AfterBody,
}
// The preceding sibling is recorded when an open table is created. Foster
// insertion never rescans a potentially enormous sibling list.
struct OpenTable {
    id: NodeId,
    stack_index: usize,
    previous: Option<NodeId>,
}
struct Builder {
    limits: Limits,
    nodes: Vec<Node>,
    stack: Vec<NodeId>,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    mode: Mode,
    doctype_seen: bool,
    strip_initial_lf: Option<NodeId>,
    open_tables: Vec<OpenTable>,
    active_formatting: Vec<NodeId>,
    formatting_work: usize,
    table_text: String,
    fostered: bool,
    payload: usize,
    recoveries: u64,
}
impl Builder {
    fn new(limits: Limits) -> Self {
        Self {
            limits,
            nodes: vec![Node {
                kind: NodeKind::Document,
                parent: None,
                first_child: None,
                last_child: None,
                next_sibling: None,
            }],
            stack: vec![],
            html: None,
            head: None,
            body: None,
            mode: Mode::BeforeHtml,
            doctype_seen: false,
            strip_initial_lf: None,
            open_tables: vec![],
            active_formatting: vec![],
            formatting_work: 0,
            table_text: String::new(),
            fostered: false,
            payload: 0,
            recoveries: 0,
        }
    }
    fn error(&mut self) {
        self.recoveries = self.recoveries.saturating_add(1);
    }
    fn current(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(NodeId::ROOT)
    }
    fn name(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id.index() as usize].kind {
            NodeKind::Element { name, .. } => Some(name),
            _ => None,
        }
    }
    fn charge(&mut self, n: usize) -> Result<(), Error> {
        self.payload = self
            .payload
            .checked_add(n)
            .filter(|&n| n <= self.limits.max_dom_bytes)
            .ok_or(Error::Limit("DOM payload bytes"))?;
        Ok(())
    }
    fn allocate_node(&mut self, parent: NodeId, kind: NodeKind) -> Result<NodeId, Error> {
        if self.nodes.len() >= self.limits.max_nodes {
            return Err(Error::Limit("DOM nodes"));
        }
        let charge = match &kind {
            NodeKind::Document => 0,
            NodeKind::Text(s) | NodeKind::Comment(s) => s.len(),
            NodeKind::Doctype(d) => {
                d.name.len()
                    + d.public_id.as_ref().map_or(0, String::len)
                    + d.system_id.as_ref().map_or(0, String::len)
            }
            NodeKind::Element { name, attributes } => {
                name.len()
                    + attributes
                        .iter()
                        .map(|a| a.name.len() + a.value.len())
                        .sum::<usize>()
            }
        };
        self.charge(charge)?;
        let id = NodeId::from_index(self.nodes.len() as u32).unwrap();
        self.nodes.push(Node {
            kind,
            parent: Some(parent),
            first_child: None,
            last_child: None,
            next_sibling: None,
        });
        Ok(id)
    }
    fn add(&mut self, parent: NodeId, kind: NodeKind) -> Result<NodeId, Error> {
        let last = self.nodes[parent.index() as usize].last_child;
        let id = self.allocate_node(parent, kind)?;
        if let Some(last) = last {
            self.nodes[last.index() as usize].next_sibling = Some(id);
        } else {
            self.nodes[parent.index() as usize].first_child = Some(id);
        }
        self.nodes[parent.index() as usize].last_child = Some(id);
        Ok(id)
    }
    fn text(&mut self, parent: NodeId, s: String) -> Result<(), Error> {
        if s.is_empty() {
            return Ok(());
        }
        if let Some(last) = self.nodes[parent.index() as usize].last_child
            && matches!(self.nodes[last.index() as usize].kind, NodeKind::Text(_))
        {
            self.charge(s.len())?;
            if let NodeKind::Text(t) = &mut self.nodes[last.index() as usize].kind {
                t.push_str(&s);
            }
            return Ok(());
        }
        self.add(parent, NodeKind::Text(s))?;
        Ok(())
    }
    fn element(
        &mut self,
        name: String,
        attributes: Vec<Attribute>,
        push: bool,
    ) -> Result<NodeId, Error> {
        self.element_adjusted(name, attributes, push, false)
    }
    fn element_adjusted(
        &mut self,
        name: String,
        attributes: Vec<Attribute>,
        push: bool,
        foster: bool,
    ) -> Result<NodeId, Error> {
        if push && self.stack.len() >= self.limits.max_depth {
            return Err(Error::Limit("open element depth"));
        }
        let is_table = name == "table" && push;
        let parent = self.current();
        let previous = self.nodes[parent.index() as usize].last_child;
        let kind = NodeKind::Element { name, attributes };
        let id = if foster {
            self.foster_node(kind)?
        } else {
            self.add(parent, kind)?
        };
        if is_table {
            // Closed tables are discarded lazily; metadata stays depth-bounded.
            while self
                .open_tables
                .last()
                .is_some_and(|t| self.stack.get(t.stack_index) != Some(&t.id))
            {
                self.open_tables.pop();
            }
            self.open_tables.push(OpenTable {
                id,
                stack_index: self.stack.len(),
                previous,
            });
        }
        if push {
            self.stack.push(id);
        }
        Ok(id)
    }
    fn table_index(&self) -> Option<usize> {
        for (i, &id) in self.stack.iter().enumerate().rev() {
            match self.name(id) {
                Some("table") => return Some(i),
                Some("template") => break,
                _ => {}
            }
        }
        None
    }
    fn table_target(&self) -> Option<usize> {
        if !matches!(
            self.current_name(),
            "table" | "tbody" | "tfoot" | "thead" | "tr"
        ) {
            return None;
        }
        let id = self.stack[self.table_index()?];
        self.open_tables.iter().rposition(|t| t.id == id)
    }
    fn foster_node(&mut self, kind: NodeKind) -> Result<NodeId, Error> {
        let Some(index) = self.table_target() else {
            return self.add(self.current(), kind);
        };
        let table = self.open_tables[index].id;
        let previous = self.open_tables[index].previous;
        let parent = self.nodes[table.index() as usize]
            .parent
            .expect("open table has parent");
        let id = self.allocate_node(parent, kind)?;
        self.nodes[id.index() as usize].next_sibling = Some(table);
        if let Some(prev) = previous {
            self.nodes[prev.index() as usize].next_sibling = Some(id);
        } else {
            self.nodes[parent.index() as usize].first_child = Some(id);
        }
        self.open_tables[index].previous = Some(id);
        self.fostered = true;
        Ok(id)
    }
    fn flush_table_text(&mut self) -> Result<(), Error> {
        if self.table_text.is_empty() {
            return Ok(());
        }
        let text = std::mem::take(&mut self.table_text);
        if whitespace(&text) {
            return self.text(self.current(), text);
        }
        self.error();
        if let Some(i) = self.table_target()
            && let Some(prev) = self.open_tables[i].previous
            && matches!(self.nodes[prev.index() as usize].kind, NodeKind::Text(_))
        {
            self.charge(text.len())?;
            if let NodeKind::Text(existing) = &mut self.nodes[prev.index() as usize].kind {
                existing.push_str(&text);
            }
            return Ok(());
        }
        self.foster_node(NodeKind::Text(text))?;
        Ok(())
    }
    // A table character run is classified as a whole; tokenizer chunk boundaries
    // must not change whether preceding spaces stay inside or move before the table.
    // Pending bytes count against the same DOM payload budget before allocation.
    fn queue_table_text(&mut self, text: String) -> Result<(), Error> {
        self.payload
            .checked_add(self.table_text.len())
            .and_then(|n| n.checked_add(text.len()))
            .filter(|&n| n <= self.limits.max_dom_bytes)
            .ok_or(Error::Limit("DOM payload bytes"))?;
        self.table_text
            .try_reserve(text.len())
            .map_err(|_| Error::Limit("table text allocation"))?;
        self.table_text.push_str(&text);
        Ok(())
    }
    fn clear_to_table_context(&mut self, names: &[&str]) {
        if let Some(table) = self.table_index()
            && let Some(i) = (table..self.stack.len())
                .rev()
                .find(|&i| self.name(self.stack[i]).is_some_and(|s| names.contains(&s)))
        {
            self.stack.truncate(i + 1);
        }
    }
    fn select_in_scope(&self) -> bool {
        self.element_in_scope("select")
    }
    fn element_in_scope(&self, target: &str) -> bool {
        for &id in self.stack.iter().rev() {
            match self.name(id) {
                Some(name) if name == target => return true,
                Some(
                    "applet" | "caption" | "html" | "table" | "td" | "th" | "marquee" | "object"
                    | "template",
                ) => break,
                _ => {}
            }
        }
        false
    }
    fn implied_end_tags(&mut self, except_optgroup: bool) {
        while matches!(
            self.current_name(),
            "dd" | "dt" | "li" | "option" | "optgroup" | "p" | "rb" | "rp" | "rt" | "rtc"
        ) && !(except_optgroup && self.current_name() == "optgroup")
        {
            self.stack.pop();
        }
    }
    // The public arena has always been parent-before-child, and consumers
    // additionally inspect source-order indices. Foster insertion is the first
    // case requiring earlier sibling positions: canonicalize to tree order once,
    // before NodeIds are exposed. A 4-byte permutation per node is temporary,
    // and no second arena or string copies are needed.
    fn canonicalize_order(&mut self) -> Result<(), Error> {
        if !self.fostered {
            return Ok(());
        }
        let mut order = Vec::new();
        order
            .try_reserve_exact(self.nodes.len())
            .map_err(|_| Error::Limit("DOM order allocation"))?;
        order.resize(self.nodes.len(), u32::MAX);
        let mut current = Some(NodeId::ROOT);
        for next in 0..self.nodes.len() {
            let id = current.ok_or(Error::Poisoned)?;
            let slot = order.get_mut(id.index() as usize).ok_or(Error::Poisoned)?;
            if *slot != u32::MAX {
                return Err(Error::Poisoned);
            }
            *slot = next as u32;
            let n = &self.nodes[id.index() as usize];
            if let Some(child) = n.first_child {
                current = Some(child);
                continue;
            }
            let mut up = id;
            current = loop {
                let n = &self.nodes[up.index() as usize];
                if let Some(sibling) = n.next_sibling {
                    break Some(sibling);
                }
                if let Some(parent) = n.parent {
                    // Every allocation used an existing parent. Preserve the
                    // strict parent-before-child invariant even before reindexing.
                    if parent >= up {
                        return Err(Error::Poisoned);
                    }
                    up = parent;
                } else {
                    break None;
                }
            };
        }
        if current.is_some() {
            return Err(Error::Poisoned);
        }
        let remap = |id: NodeId| NodeId::from_index(order[id.index() as usize]).unwrap();
        for n in &mut self.nodes {
            n.parent = n.parent.map(remap);
            n.first_child = n.first_child.map(remap);
            n.last_child = n.last_child.map(remap);
            n.next_sibling = n.next_sibling.map(remap);
        }
        self.html = self.html.map(remap);
        self.head = self.head.map(remap);
        self.body = self.body.map(remap);
        for i in 0..order.len() {
            while order[i] as usize != i {
                let target = order[i] as usize;
                self.nodes.swap(i, target);
                order.swap(i, target);
            }
        }
        Ok(())
    }
    fn implied(&mut self, name: &str) -> Result<NodeId, Error> {
        self.element(name.into(), vec![], true)
    }
    fn merge_attrs(&mut self, id: NodeId, attrs: Vec<Attribute>) -> Result<(), Error> {
        // Repeated html/body starts can mutate an already-open protected ancestor.
        self.active_formatting.clear();
        for a in attrs {
            let NodeKind::Element { attributes, .. } = &self.nodes[id.index() as usize].kind else {
                unreachable!()
            };
            if attributes.iter().any(|old| old.name == a.name) {
                continue;
            }
            if attributes.len() >= self.limits.max_attributes {
                return Err(Error::Limit("attributes per element"));
            }
            self.charge(a.name.len() + a.value.len())?;
            if let NodeKind::Element { attributes, .. } = &mut self.nodes[id.index() as usize].kind
            {
                attributes.push(a);
            }
        }
        Ok(())
    }
    fn html(&mut self, attrs: Vec<Attribute>) -> Result<(), Error> {
        if let Some(id) = self.html {
            return self.merge_attrs(id, attrs);
        }
        let id = self.element("html".into(), attrs, true)?;
        self.html = Some(id);
        self.mode = Mode::BeforeHead;
        Ok(())
    }
    fn head(&mut self, attrs: Vec<Attribute>) -> Result<(), Error> {
        let id = self.element("head".into(), attrs, true)?;
        self.head = Some(id);
        self.mode = Mode::InHead;
        Ok(())
    }
    fn leave_head(&mut self) {
        self.stack.truncate(1);
        self.mode = Mode::AfterHead;
    }
    fn body(&mut self, attrs: Vec<Attribute>) -> Result<(), Error> {
        if let Some(id) = self.body {
            return self.merge_attrs(id, attrs);
        }
        self.stack.truncate(1);
        let id = self.element("body".into(), attrs, true)?;
        self.body = Some(id);
        self.mode = Mode::InBody;
        Ok(())
    }
    fn close(&mut self, name: &str) -> bool {
        if let Some(i) = self
            .stack
            .iter()
            .rposition(|&id| self.name(id) == Some(name))
        {
            // HTML/body roots cannot be removed by ordinary close operations.
            if i >= 2 {
                self.stack.truncate(i);
                return true;
            }
        }
        false
    }
    fn close_in_scope(&mut self, names: &[&str], boundaries: &[&str]) -> bool {
        for i in (2..self.stack.len()).rev() {
            let name = self.name(self.stack[i]).unwrap_or("");
            if names.contains(&name) {
                self.stack.truncate(i);
                return true;
            }
            if boundaries.contains(&name) {
                break;
            }
        }
        false
    }
    fn current_name(&self) -> &str {
        self.name(self.current()).unwrap_or("")
    }
    // Phase A: only ordinary body formatting with no furthest special block.
    // The active list stores arena IDs, not copied attributes or detached nodes.
    fn formatting_charge(&mut self, amount: usize) -> Result<(), Error> {
        let cap = self
            .limits
            .max_input_bytes
            .saturating_mul(64)
            .min(8 * 1024 * 1024);
        self.formatting_work = self
            .formatting_work
            .checked_add(amount)
            .filter(|&n| n <= cap)
            .ok_or(Error::Limit("active formatting work"))?;
        Ok(())
    }
    fn formatting_scope(&mut self) -> Result<bool, Error> {
        // No stack walk occurs for ordinary text without active formatting.
        for i in 0..self.stack.len() {
            let id = self.stack[i];
            let NodeKind::Element { name, attributes } = &self.nodes[id.index() as usize].kind
            else {
                return Err(Error::Poisoned);
            };
            let cost = formatting_cost(name, attributes);
            self.formatting_charge(cost)?;
            let NodeKind::Element { name, attributes } = &self.nodes[id.index() as usize].kind
            else {
                return Err(Error::Poisoned);
            };
            if !formatting_context(name) || !formatting_attrs(attributes) {
                return Ok(false);
            }
        }
        Ok(self.body.is_some() && self.stack.get(1) == self.body.as_ref())
    }
    fn formatting_stack_position(&mut self, id: NodeId) -> Result<Option<usize>, Error> {
        // Precharge the conservative maximum number of inspected entries.
        self.formatting_charge(self.stack.len())?;
        Ok(self.stack.iter().rposition(|&n| n == id))
    }
    fn remove_formatting(&mut self, at: usize) -> Result<(), Error> {
        self.formatting_charge(self.active_formatting.len() - at)?;
        self.active_formatting.remove(at);
        Ok(())
    }
    fn remember_formatting(&mut self, id: NodeId) -> Result<(), Error> {
        // The tokenizer keeps the first attribute of each name, so equality
        // of the complete small allowed attribute set is independent of order.
        let mut oldest = None;
        let mut equal = 0usize;
        for i in 0..self.active_formatting.len() {
            let old = self.active_formatting[i];
            let NodeKind::Element {
                name: old_name,
                attributes: old_attrs,
            } = &self.nodes[old.index() as usize].kind
            else {
                return Err(Error::Poisoned);
            };
            let NodeKind::Element { name, attributes } = &self.nodes[id.index() as usize].kind
            else {
                return Err(Error::Poisoned);
            };
            let cost = 1usize
                .saturating_add(name.len())
                .saturating_add(old_name.len());
            let attr_work = attributes
                .len()
                .saturating_mul(formatting_attribute_cost(old_attrs))
                .saturating_add(
                    old_attrs
                        .len()
                        .saturating_mul(formatting_attribute_cost(attributes)),
                );
            // Precharge the complete bounded Cartesian comparison before any
            // string equality, including both attribute name and value bytes.
            // Both actual sets have at most five first-wins entries.
            self.formatting_charge(cost.saturating_add(attr_work))?;
            let NodeKind::Element {
                name: old_name,
                attributes: old_attrs,
            } = &self.nodes[old.index() as usize].kind
            else {
                return Err(Error::Poisoned);
            };
            let NodeKind::Element { name, attributes } = &self.nodes[id.index() as usize].kind
            else {
                return Err(Error::Poisoned);
            };
            let same = old_name == name
                && old_attrs.len() == attributes.len()
                && attributes
                    .iter()
                    .all(|attr| old_attrs.iter().any(|old| old == attr));
            if same {
                oldest = oldest.or(Some(i));
                equal += 1;
            }
        }
        // Noah's Ark: remove only the oldest active-list entry, not its open node.
        if equal >= 3 {
            self.remove_formatting(oldest.ok_or(Error::Poisoned)?)?;
        }
        if self.active_formatting.len() >= self.limits.max_depth.min(128) {
            return Err(Error::Limit("active formatting entries"));
        }
        self.active_formatting
            .try_reserve(1)
            .map_err(|_| Error::Limit("active formatting allocation"))?;
        self.active_formatting.push(id);
        Ok(())
    }
    fn clone_formatting(&mut self, id: NodeId) -> Result<NodeId, Error> {
        let NodeKind::Element { name, attributes } = &self.nodes[id.index() as usize].kind else {
            return Err(Error::Poisoned);
        };
        let cost = formatting_cost(name, attributes);
        self.formatting_charge(cost)?;
        let NodeKind::Element { name, attributes } = &self.nodes[id.index() as usize].kind else {
            return Err(Error::Poisoned);
        };
        if !formatting_name(name) || !formatting_attrs(attributes) {
            return Err(Error::Poisoned);
        }
        let payload = attributes.iter().fold(name.len(), |n, a| {
            n.saturating_add(a.name.len()).saturating_add(a.value.len())
        });
        if self.nodes.len() >= self.limits.max_nodes {
            return Err(Error::Limit("DOM nodes"));
        }
        if self.stack.len() >= self.limits.max_depth {
            return Err(Error::Limit("open element depth"));
        }
        if self
            .payload
            .checked_add(payload)
            .is_none_or(|n| n > self.limits.max_dom_bytes)
        {
            return Err(Error::Limit("DOM payload bytes"));
        }
        // Charge before copying. The ordinary element insertion charges actual
        // additional retained DOM payload a second time in its own budget.
        self.nodes
            .try_reserve(1)
            .map_err(|_| Error::Limit("DOM allocation"))?;
        self.stack
            .try_reserve(1)
            .map_err(|_| Error::Limit("open element allocation"))?;
        let NodeKind::Element { name, attributes } = &self.nodes[id.index() as usize].kind else {
            return Err(Error::Poisoned);
        };
        let name = formatting_copy(name)?;
        let mut copied = Vec::new();
        copied
            .try_reserve_exact(attributes.len())
            .map_err(|_| Error::Limit("formatting attribute allocation"))?;
        for attr in attributes {
            copied.push(Attribute {
                name: formatting_copy(&attr.name)?,
                value: formatting_copy(&attr.value)?,
            });
        }
        self.element(name, copied, true)
    }
    fn reconstruct_formatting(&mut self) -> Result<(), Error> {
        let Some(last) = self.active_formatting.last().copied() else {
            return Ok(());
        };
        self.formatting_charge(1)?;
        if self.current() == last || self.formatting_stack_position(last)?.is_some() {
            return Ok(());
        }
        if !self.formatting_scope()? {
            self.active_formatting.clear();
            return Ok(());
        }
        let mut first = self.active_formatting.len() - 1;
        while first > 0 {
            let previous = self.active_formatting[first - 1];
            if self.formatting_stack_position(previous)?.is_some() {
                break;
            }
            first -= 1;
        }
        for i in first..self.active_formatting.len() {
            let original = self.active_formatting[i];
            let cloned = self.clone_formatting(original)?;
            self.active_formatting[i] = cloned;
        }
        Ok(())
    }
    // Return true only if this scoped end tag was handled. No furthest-block
    // adoption, node relocation, or table foster metadata is implemented here.
    fn close_formatting(&mut self, name: &str) -> Result<bool, Error> {
        if self.active_formatting.is_empty() || !formatting_name(name) {
            return Ok(false);
        }
        let mut target = None;
        for i in (0..self.active_formatting.len()).rev() {
            let id = self.active_formatting[i];
            let candidate = self.name(id).ok_or(Error::Poisoned)?;
            let cost = 1usize
                .saturating_add(candidate.len())
                .saturating_add(name.len());
            self.formatting_charge(cost)?;
            if self.name(id) == Some(name) {
                target = Some(i);
                break;
            }
        }
        let Some(at) = target else {
            return Ok(false);
        };
        if !self.formatting_scope()? {
            self.active_formatting.clear();
            return Ok(false);
        }
        let id = self.active_formatting[at];
        let Some(position) = self.formatting_stack_position(id)? else {
            self.error();
            self.remove_formatting(at)?;
            return Ok(true);
        };
        if position < 2 {
            return Err(Error::Poisoned);
        }
        // Only ordinary inline suffixes are eligible. Any block or supported
        // parser context outside the subset keeps the previous close behavior.
        for i in position + 1..self.stack.len() {
            let id = self.stack[i];
            let suffix = self.name(id).ok_or(Error::Poisoned)?;
            self.formatting_charge(suffix.len().saturating_add(1))?;
            let suffix = self.name(id).ok_or(Error::Poisoned)?;
            if !formatting_name(suffix) && suffix != "span" {
                self.active_formatting.clear();
                return Ok(false);
            }
        }
        if position + 1 != self.stack.len() {
            self.error();
        }
        self.stack.truncate(position);
        self.remove_formatting(at)?;
        Ok(true)
    }
    fn insert_body_start(
        &mut self,
        name: String,
        attrs: Vec<Attribute>,
        slash: bool,
    ) -> Result<(), Error> {
        // Classify incoming protection before any reconstruction or implicit pop.
        let formatting_candidate = formatting_name(&name);
        let mut formatting_allowed = false;
        if formatting_candidate || !self.active_formatting.is_empty() {
            self.formatting_charge(formatting_cost(&name, &attrs))?;
            formatting_allowed = formatting_context(&name) && formatting_attrs(&attrs);
            if !formatting_allowed {
                self.active_formatting.clear();
            }
        }
        if name == "html" {
            self.error();
            return self.merge_attrs(self.html.unwrap(), attrs);
        }
        if name == "body" {
            self.error();
            return self.merge_attrs(self.body.unwrap(), attrs);
        }
        if name == "head" {
            self.error();
            return Ok(());
        }
        if name == "li" {
            self.close_in_scope(&["li"], &["ol", "ul", "menu"]);
            self.close_in_scope(&["p"], &["table", "td", "th"]);
        }
        if matches!(name.as_str(), "dt" | "dd") {
            self.close_in_scope(&["dt", "dd"], &["dl"]);
            self.close_in_scope(&["p"], &["table", "td", "th"]);
        }
        // Current HTML Standard uses ordinary in-body processing for customizable
        // selects, with these specific scope rules rather than the old in-select mode.
        if matches!(name.as_str(), "select" | "input") && self.select_in_scope() {
            self.error();
            self.close("select");
            if name == "select" {
                return Ok(());
            }
        }
        if matches!(name.as_str(), "option" | "optgroup" | "hr") && self.select_in_scope() {
            self.implied_end_tags(name == "option");
            if self.element_in_scope("option")
                || (name != "option" && self.element_in_scope("optgroup"))
            {
                self.error();
            }
        } else if matches!(name.as_str(), "option" | "optgroup") && self.current_name() == "option"
        {
            self.close("option");
        }
        if heading(&name) && heading(self.current_name()) {
            let n = self.current_name().to_owned();
            self.close(&n);
        }
        if closes_p(&name) {
            self.close_in_scope(&["p"], &["table", "td", "th", "button"]);
        }
        if matches!(
            name.as_str(),
            "caption" | "col" | "colgroup" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
        ) && self.table_index().is_none()
        {
            self.error();
            return Ok(());
        }
        match name.as_str() {
            "thead" | "tbody" | "tfoot" => {
                self.close_in_scope(&["td", "th"], &["table"]);
                self.close_in_scope(&["tr"], &["table"]);
                self.close_in_scope(&["thead", "tbody", "tfoot"], &["table"]);
                self.clear_to_table_context(&["table"]);
            }
            "tr" => {
                self.close_in_scope(&["td", "th"], &["table"]);
                self.close_in_scope(&["tr"], &["table"]);
                self.clear_to_table_context(&["table", "thead", "tbody", "tfoot"]);
                if self.current_name() == "table" {
                    self.implied("tbody")?;
                }
            }
            "td" | "th" => {
                self.close_in_scope(&["td", "th"], &["tr", "table"]);
                self.clear_to_table_context(&["table", "thead", "tbody", "tfoot", "tr"]);
                if self.current_name() == "table" {
                    self.implied("tbody")?;
                }
                if matches!(self.current_name(), "thead" | "tbody" | "tfoot") {
                    self.implied("tr")?;
                }
            }
            "caption" | "colgroup" => self.clear_to_table_context(&["table"]),
            "col" if self.current_name() == "table" => {
                self.implied("colgroup")?;
            }
            "table"
                if self.table_index().is_some_and(|table| {
                    !self.stack[table + 1..]
                        .iter()
                        .any(|&id| matches!(self.name(id), Some("td" | "th" | "caption")))
                }) =>
            {
                self.error();
                self.close("table");
            }
            _ => {}
        }
        let void = is_void(&name);
        if slash && !void {
            self.error();
        }
        let strip = matches!(name.as_str(), "pre" | "listing" | "textarea");
        let structural = matches!(
            name.as_str(),
            "table"
                | "caption"
                | "col"
                | "colgroup"
                | "thead"
                | "tbody"
                | "tfoot"
                | "tr"
                | "td"
                | "th"
                | "style"
                | "script"
                | "template"
                | "form"
        ) || (name == "input"
            && attrs
                .iter()
                .any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden")));
        let foster = !structural && self.table_target().is_some();
        if foster {
            self.error();
        }
        let mut remember = false;
        if foster {
            self.active_formatting.clear();
        } else if formatting_allowed {
            if formatting_candidate || matches!(name.as_str(), "span" | "br" | "wbr") {
                self.reconstruct_formatting()?;
            }
            if formatting_candidate {
                remember = self.formatting_scope()?;
                if !remember {
                    self.active_formatting.clear();
                }
            }
        }
        let id = self.element_adjusted(name, attrs, !void, foster)?;
        if remember {
            self.remember_formatting(id)?;
        }
        if strip {
            self.strip_initial_lf = Some(id);
        }
        Ok(())
    }
    fn consume(&mut self, mut token: Token) -> Result<(), Error> {
        if let Some(id) = self.strip_initial_lf.take()
            && self.current() == id
            && let Token::Text(s) = &mut token
            && s.starts_with('\n')
        {
            s.remove(0);
            if s.is_empty() {
                return Ok(());
            }
        }
        if self.mode == Mode::InBody
            && self.table_target().is_some()
            && let Token::Text(text) = token
        {
            return self.queue_table_text(text);
        }
        self.flush_table_text()?;
        loop {
            if let Token::Text(s) = &mut token {
                match self.mode {
                    Mode::BeforeHtml | Mode::BeforeHead => {
                        let n = s.len() - s.trim_start_matches(html_space).len();
                        if n > 0 {
                            s.drain(..n);
                        }
                        if s.is_empty() {
                            return Ok(());
                        }
                    }
                    Mode::InHead if self.current() == self.head.unwrap() => {
                        let n = s.len() - s.trim_start_matches(html_space).len();
                        if n > 0 && n < s.len() {
                            let remainder = s.split_off(n);
                            let prefix = std::mem::replace(s, remainder);
                            self.text(self.current(), prefix)?;
                        }
                    }
                    Mode::AfterHead => {
                        let n = s.len() - s.trim_start_matches(html_space).len();
                        if n > 0 && n < s.len() {
                            let remainder = s.split_off(n);
                            let prefix = std::mem::replace(s, remainder);
                            self.text(self.current(), prefix)?;
                        }
                    }
                    _ => {}
                }
            }
            match self.mode {
                Mode::BeforeHtml => match token {
                    Token::Doctype(d) => {
                        if self.doctype_seen {
                            self.error();
                        } else {
                            self.add(NodeId::ROOT, NodeKind::Doctype(Box::new(d)))?;
                            self.doctype_seen = true;
                        }
                        return Ok(());
                    }
                    Token::Comment(s) => {
                        self.add(NodeId::ROOT, NodeKind::Comment(s))?;
                        return Ok(());
                    }
                    Token::Text(ref s) if whitespace(s) => return Ok(()),
                    Token::StartTag {
                        name, attributes, ..
                    } if name == "html" => return self.html(attributes),
                    _ => {
                        self.html(vec![])?;
                        continue;
                    }
                },
                Mode::BeforeHead => match token {
                    Token::Text(ref s) if whitespace(s) => return Ok(()),
                    Token::Comment(s) => {
                        self.add(self.current(), NodeKind::Comment(s))?;
                        return Ok(());
                    }
                    Token::Doctype(_) => {
                        self.error();
                        return Ok(());
                    }
                    Token::StartTag {
                        name, attributes, ..
                    } if name == "head" => return self.head(attributes),
                    Token::StartTag {
                        name, attributes, ..
                    } if name == "html" => return self.merge_attrs(self.html.unwrap(), attributes),
                    _ => {
                        self.head(vec![])?;
                        continue;
                    }
                },
                Mode::InHead => {
                    if self.current() != self.head.unwrap() {
                        match token {
                            Token::Text(s) => return self.text(self.current(), s),
                            Token::Comment(s) => {
                                self.add(self.current(), NodeKind::Comment(s))?;
                                return Ok(());
                            }
                            Token::EndTag { name } if self.name(self.current()) == Some(&name) => {
                                self.stack.pop();
                                return Ok(());
                            }
                            _ => {
                                self.error();
                                self.stack.truncate(2);
                                continue;
                            }
                        }
                    }
                    match token {
                        Token::Text(ref s) if whitespace(s) => {
                            if let Token::Text(s) = token {
                                return self.text(self.current(), s);
                            } else {
                                unreachable!()
                            }
                        }
                        Token::Comment(s) => {
                            self.add(self.current(), NodeKind::Comment(s))?;
                            return Ok(());
                        }
                        Token::Doctype(_) => {
                            self.error();
                            return Ok(());
                        }
                        Token::StartTag {
                            name, attributes, ..
                        } if name == "html" => {
                            return self.merge_attrs(self.html.unwrap(), attributes);
                        }
                        Token::StartTag {
                            name, attributes, ..
                        } if matches!(
                            name.as_str(),
                            "base" | "basefont" | "bgsound" | "link" | "meta"
                        ) =>
                        {
                            self.element(name, attributes, false)?;
                            return Ok(());
                        }
                        Token::StartTag {
                            name, attributes, ..
                        } if matches!(name.as_str(), "title" | "style" | "script" | "noframes") => {
                            self.element(name, attributes, true)?;
                            return Ok(());
                        }
                        Token::StartTag { name, .. } if name == "head" => {
                            self.error();
                            return Ok(());
                        }
                        Token::EndTag { name } if name == "head" => {
                            self.leave_head();
                            return Ok(());
                        }
                        _ => {
                            self.leave_head();
                            continue;
                        }
                    }
                }
                Mode::AfterHead => match token {
                    Token::Text(ref s) if whitespace(s) => {
                        if let Token::Text(s) = token {
                            return self.text(self.current(), s);
                        } else {
                            unreachable!()
                        }
                    }
                    Token::Comment(s) => {
                        self.add(self.current(), NodeKind::Comment(s))?;
                        return Ok(());
                    }
                    Token::Doctype(_) => {
                        self.error();
                        return Ok(());
                    }
                    Token::StartTag {
                        name, attributes, ..
                    } if name == "body" => return self.body(attributes),
                    Token::StartTag {
                        name, attributes, ..
                    } if name == "html" => return self.merge_attrs(self.html.unwrap(), attributes),
                    _ => {
                        self.body(vec![])?;
                        continue;
                    }
                },
                Mode::InBody => match token {
                    Token::Text(s) => {
                        self.reconstruct_formatting()?;
                        return self.text(self.current(), s);
                    }
                    Token::Comment(s) => {
                        self.add(self.current(), NodeKind::Comment(s))?;
                        return Ok(());
                    }
                    Token::Doctype(_) => {
                        self.error();
                        return Ok(());
                    }
                    Token::StartTag {
                        name,
                        attributes,
                        self_closing,
                    } => return self.insert_body_start(name, attributes, self_closing),
                    Token::EndTag { name } => {
                        if !formatting_context(&name) || matches!(name.as_str(), "body" | "html") {
                            self.active_formatting.clear();
                        }
                        if self.close_formatting(&name)? {
                            return Ok(());
                        }
                        if name == "body" || name == "html" {
                            self.stack.truncate(2);
                            self.mode = Mode::AfterBody;
                        } else if name == "br" {
                            self.error();
                            self.element("br".into(), vec![], false)?;
                        } else if name == "p"
                            && !self.close_in_scope(&["p"], &["table", "td", "th", "button"])
                        {
                            self.error();
                            self.element("p".into(), vec![], false)?;
                        } else if name != "p" && !self.close(&name) {
                            self.error();
                        }
                        return Ok(());
                    }
                },
                Mode::AfterBody => match token {
                    Token::Comment(s) => {
                        self.add(self.html.unwrap(), NodeKind::Comment(s))?;
                        return Ok(());
                    }
                    Token::EndTag { name } if name == "html" => return Ok(()),
                    Token::Text(ref s) if whitespace(s) => {
                        self.mode = Mode::InBody;
                        let r = self.consume(token);
                        self.mode = Mode::AfterBody;
                        return r;
                    }
                    _ => {
                        self.error();
                        self.mode = Mode::InBody;
                        continue;
                    }
                },
            }
        }
    }
    fn finish(mut self, stats: Stats) -> Result<Document, Error> {
        self.flush_table_text()?;
        if self.html.is_none() {
            self.html(vec![])?;
        }
        if self.head.is_none() {
            self.head(vec![])?;
        }
        if self.body.is_none() {
            self.leave_head();
            self.body(vec![])?;
        }
        self.canonicalize_order()?;
        let doc = Document {
            nodes: self.nodes,
            html: self.html.unwrap(),
            head: self.head.unwrap(),
            body: self.body.unwrap(),
            payload_bytes: self.payload,
            stats,
            tree_recoveries: self.recoveries,
        };
        if self.fostered && !doc.validate_links() {
            return Err(Error::Poisoned);
        }
        debug_assert!(doc.validate_links());
        Ok(doc)
    }
}
// Deliberately excludes anchors/nobr, controls, resource and foreign/raw
// elements, tables, templates, unknown contexts and protected attribute sets.
fn formatting_name(name: &str) -> bool {
    matches!(
        name,
        "b" | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}
fn formatting_context(name: &str) -> bool {
    formatting_name(name)
        || matches!(
            name,
            "html"
                | "body"
                | "p"
                | "div"
                | "span"
                | "br"
                | "wbr"
                | "address"
                | "article"
                | "aside"
                | "blockquote"
                | "dl"
                | "dt"
                | "dd"
                | "footer"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "header"
                | "hgroup"
                | "main"
                | "menu"
                | "nav"
                | "ol"
                | "ul"
                | "li"
                | "section"
        )
}
fn formatting_attrs(attributes: &[Attribute]) -> bool {
    attributes.len() <= 5
        && attributes
            .iter()
            .all(|a| matches!(a.name.as_str(), "class" | "id" | "lang" | "dir" | "title"))
}
fn attribute_cost(a: &Attribute) -> usize {
    1usize
        .saturating_add(a.name.len())
        .saturating_add(a.value.len())
}
fn formatting_attribute_cost(attributes: &[Attribute]) -> usize {
    attributes
        .iter()
        .fold(0usize, |cost, a| cost.saturating_add(attribute_cost(a)))
}
fn formatting_cost(name: &str, attributes: &[Attribute]) -> usize {
    1usize
        .saturating_add(name.len())
        .saturating_add(formatting_attribute_cost(attributes))
}
fn formatting_copy(text: &str) -> Result<String, Error> {
    let mut copied = String::new();
    copied
        .try_reserve_exact(text.len())
        .map_err(|_| Error::Limit("formatting string allocation"))?;
    copied.push_str(text);
    Ok(copied)
}
fn html_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}
fn whitespace(s: &str) -> bool {
    s.chars().all(html_space)
}
fn heading(s: &str) -> bool {
    matches!(s, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}
fn closes_p(s: &str) -> bool {
    matches!(
        s,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "div"
            | "dl"
            | "fieldset"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "listing"
            | "section"
            | "table"
            | "ul"
    )
}
fn is_void(s: &str) -> bool {
    matches!(
        s,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
            | "basefont"
            | "bgsound"
            | "keygen"
    )
}

/// Streaming document parser: tokens are consumed directly into the arena, never buffered as a Vec.
pub struct Parser {
    tokenizer: Tokenizer,
    builder: Builder,
}
impl Parser {
    pub fn new(limits: Limits, scan: ScanMode) -> Result<Self, Error> {
        let limits = limits.validate()?;
        Ok(Self {
            tokenizer: Tokenizer::new(limits, scan)?,
            builder: Builder::new(limits),
        })
    }
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let builder = &mut self.builder;
        self.tokenizer.push(bytes, &mut |t| builder.consume(t))
    }
    pub fn finish(mut self) -> Result<Document, Error> {
        let builder = &mut self.builder;
        self.tokenizer.finish(&mut |t| builder.consume(t))?;
        self.builder.finish(self.tokenizer.stats())
    }
}
pub fn parse(bytes: &[u8], limits: Limits, scan: ScanMode) -> Result<Document, Error> {
    let mut p = Parser::new(limits, scan)?;
    p.push(bytes)?;
    p.finish()
}
