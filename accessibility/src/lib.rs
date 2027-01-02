//! Read-only bounded semantic view over the committed document/style/display.
//! No event dispatch, permission grants, input values, remote JS or invented boxes.
use space_browser::{
    css::{Property, StyleTable},
    html::{Attribute, Document, Node, NodeId, NodeKind},
    layout::{DisplayList, DrawKind, Rect, Scroll, Viewport},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidScope,
    InvalidTree,
    InvalidLimits,
    Limit(&'static str),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "semantic snapshot: {self:?}")
    }
}
impl std::error::Error for Error {}

/// Supplied by the trusted host for the exact committed document generation.
/// The snapshot does not normalize or independently authorize an origin.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct DocumentScope {
    origin: String,
    frame: u64,
    navigation: u64,
}
impl DocumentScope {
    pub fn new(origin: &str, frame: u64, navigation: u64) -> Result<Self, Error> {
        if origin.is_empty()
            || origin.len() > 512
            || !origin.is_ascii()
            || origin
                .bytes()
                .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
            || frame == 0
            || navigation == 0
        {
            return Err(Error::InvalidScope);
        }
        Ok(Self {
            origin: origin.into(),
            frame,
            navigation,
        })
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn frame(&self) -> u64 {
        self.frame
    }
    pub fn navigation(&self) -> u64 {
        self.navigation
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScopedNode {
    pub scope: DocumentScope,
    pub node: NodeId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Document,
    Text,
    Generic,
    Group,
    Heading,
    Link,
    Button,
    TextBox,
    SearchBox,
    CheckBox,
    Radio,
    ComboBox,
    ListBox,
    Option,
    SpinButton,
    Slider,
    Image,
    Main,
    Navigation,
    Banner,
    ContentInfo,
    Complementary,
    Article,
    Region,
    Form,
    List,
    ListItem,
    Table,
    Caption,
    Row,
    Cell,
    ColumnHeader,
    RowHeader,
    Figure,
    ProgressBar,
    Status,
    Alert,
    Separator,
    Details,
    Summary,
    Switch,
    Tab,
    TabList,
    Dialog,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Checked {
    False,
    True,
    Mixed,
}
/// Semantic DOM properties only; not a claim that the current engine can focus,
/// edit, submit or activate an element. Offscreen nodes may be semantically
/// focusable but have no visible geometry. No field value is exported.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct States {
    pub disabled: bool,
    pub focusable: bool,
    pub tabbable: bool,
    pub checked: Option<Checked>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub readonly: bool,
    pub protected: bool,
    pub level: Option<u8>,
}
/// Union of actual visible, nontransparent display commands for this node and
/// exposed descendants, clipped to current CSS viewport. Not a hit target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bounds {
    pub rect: Rect,
    pub fragments: u32,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SemanticNode {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub role: Role,
    pub name: String,
    pub name_truncated: bool,
    pub states: States,
    pub bounds: Option<Bounds>,
}
impl SemanticNode {
    pub fn visible_focus_candidate(&self) -> bool {
        self.bounds.is_some() && self.states.focusable && !self.states.disabled
    }
}
#[derive(Clone, Debug)]
pub struct Snapshot {
    scope: DocumentScope,
    pub viewport: Viewport,
    pub scroll: Scroll,
    nodes: Vec<SemanticNode>,
}
impl Snapshot {
    pub fn scope(&self) -> &DocumentScope {
        &self.scope
    }
    pub fn nodes(&self) -> &[SemanticNode] {
        &self.nodes
    }
    pub fn key(&self, id: NodeId) -> Option<ScopedNode> {
        self.nodes
            .binary_search_by_key(&id, |n| n.id)
            .ok()
            .map(|_| ScopedNode {
                scope: self.scope.clone(),
                node: id,
            })
    }
    pub fn lookup(&self, key: &ScopedNode) -> Option<&SemanticNode> {
        if key.scope != self.scope {
            return None;
        }
        self.nodes
            .binary_search_by_key(&key.node, |n| n.id)
            .ok()
            .map(|i| &self.nodes[i])
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_dom_nodes: usize,
    pub max_output_nodes: usize,
    pub max_depth: usize,
    pub max_paint_items: usize,
    pub max_name_bytes: usize,
    pub max_total_name_bytes: usize,
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_dom_nodes: 32_768,
            max_output_nodes: 4096,
            max_depth: 128,
            max_paint_items: 65536,
            max_name_bytes: 256,
            max_total_name_bytes: 256 * 1024,
            max_work: 2_000_000,
        }
    }
}
impl Limits {
    fn validate(self) -> Result<Self, Error> {
        if self.max_dom_nodes == 0
            || self.max_dom_nodes > 100_000
            || self.max_output_nodes == 0
            || self.max_output_nodes > 16_384
            || self.max_depth == 0
            || self.max_depth > 256
            || self.max_paint_items == 0
            || self.max_paint_items > 200_000
            || self.max_name_bytes == 0
            || self.max_name_bytes > 4096
            || self.max_total_name_bytes == 0
            || self.max_total_name_bytes > 4 * 1024 * 1024
            || self.max_work == 0
            || self.max_work > 20_000_000
        {
            return Err(Error::InvalidLimits);
        }
        Ok(self)
    }
}
#[derive(Clone, Copy, Default)]
struct Meta {
    hidden: bool,
    // Some(None) is a closed disclosure with no direct summary.
    closed_summary: Option<Option<NodeId>>,
    disabled: bool,
    protected: bool,
    depth: usize,
    semantic: Option<usize>,
}
fn attrs(n: &Node) -> &[Attribute] {
    if let NodeKind::Element { attributes, .. } = &n.kind {
        attributes
    } else {
        &[]
    }
}
fn attr<'a>(n: &'a Node, name: &str) -> Option<&'a str> {
    attrs(n)
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name))
        .map(|a| a.value.as_str())
}
fn has(n: &Node, name: &str) -> bool {
    attr(n, name).is_some()
}
fn flag(n: &Node, name: &str) -> bool {
    attr(n, name).is_some_and(|s| s.eq_ignore_ascii_case("true"))
}
fn bool_attr(n: &Node, name: &str) -> Option<bool> {
    match attr(n, name) {
        Some(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Some(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}
fn tag(n: &Node) -> &str {
    if let NodeKind::Element { name, .. } = &n.kind {
        name
    } else {
        ""
    }
}
fn input_type(n: &Node) -> &str {
    attr(n, "type").unwrap_or("text")
}
fn is_password(n: &Node) -> bool {
    tag(n) == "input" && input_type(n).eq_ignore_ascii_case("password")
}
fn editable(n: &Node) -> bool {
    tag(n) == "textarea"
        || attr(n, "contenteditable").is_some_and(|v| {
            v.is_empty() || v.eq_ignore_ascii_case("true") || v == "plaintext-only"
        })
}
fn input_role(n: &Node) -> Role {
    let t = input_type(n);
    if t.eq_ignore_ascii_case("checkbox") {
        Role::CheckBox
    } else if t.eq_ignore_ascii_case("radio") {
        Role::Radio
    } else if ["button", "submit", "reset", "image"]
        .iter()
        .any(|x| t.eq_ignore_ascii_case(x))
    {
        Role::Button
    } else if t.eq_ignore_ascii_case("search") {
        Role::SearchBox
    } else if t.eq_ignore_ascii_case("number") {
        Role::SpinButton
    } else if t.eq_ignore_ascii_case("range") {
        Role::Slider
    } else {
        Role::TextBox
    }
}
fn native_role(n: &Node) -> Option<Role> {
    Some(match &n.kind {
        NodeKind::Document => Role::Document,
        NodeKind::Text(s) if !s.trim().is_empty() => Role::Text,
        NodeKind::Element { name, .. } => match name.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Role::Heading,
            "a" if has(n, "href") => Role::Link,
            "button" => Role::Button,
            "input" => input_role(n),
            "textarea" => Role::TextBox,
            "select"
                if has(n, "multiple")
                    || attr(n, "size")
                        .and_then(|v| v.parse::<u32>().ok())
                        .is_some_and(|z| z > 1) =>
            {
                Role::ListBox
            }
            "select" => Role::ComboBox,
            "option" => Role::Option,
            "img"
                if attr(n, "alt") == Some("")
                    && !has(n, "aria-label")
                    && !has(n, "aria-labelledby") =>
            {
                return None;
            }
            "img" => Role::Image,
            "main" => Role::Main,
            "nav" => Role::Navigation,
            "header" => Role::Banner,
            "footer" => Role::ContentInfo,
            "aside" => Role::Complementary,
            "article" => Role::Article,
            "section" if has(n, "aria-label") || has(n, "aria-labelledby") => Role::Region,
            "form" => Role::Form,
            "ul" | "ol" | "dl" => Role::List,
            "li" | "dt" | "dd" => Role::ListItem,
            "table" => Role::Table,
            "caption" => Role::Caption,
            "tr" => Role::Row,
            "td" => Role::Cell,
            "th" if attr(n, "scope") == Some("row") => Role::RowHeader,
            "th" => Role::ColumnHeader,
            "figure" => Role::Figure,
            "progress" | "meter" => Role::ProgressBar,
            "output" => Role::Status,
            "hr" => Role::Separator,
            "details" => Role::Details,
            "summary" => Role::Summary,
            "dialog" => Role::Dialog,
            "fieldset" => Role::Group,
            _ if editable(n) => Role::TextBox,
            _ if has(n, "tabindex") || has(n, "aria-label") || has(n, "aria-labelledby") => {
                Role::Generic
            }
            _ => return None,
        },
        _ => return None,
    })
}
fn aria_role(s: &str) -> Option<Role> {
    Some(match s {
        "heading" => Role::Heading,
        "link" => Role::Link,
        "button" => Role::Button,
        "textbox" => Role::TextBox,
        "searchbox" => Role::SearchBox,
        "checkbox" => Role::CheckBox,
        "radio" => Role::Radio,
        "combobox" => Role::ComboBox,
        "listbox" => Role::ListBox,
        "option" => Role::Option,
        "spinbutton" => Role::SpinButton,
        "slider" => Role::Slider,
        "img" => Role::Image,
        "main" => Role::Main,
        "navigation" => Role::Navigation,
        "banner" => Role::Banner,
        "contentinfo" => Role::ContentInfo,
        "complementary" => Role::Complementary,
        "article" => Role::Article,
        "region" => Role::Region,
        "form" => Role::Form,
        "list" => Role::List,
        "listitem" => Role::ListItem,
        "table" | "grid" => Role::Table,
        "row" => Role::Row,
        "cell" | "gridcell" => Role::Cell,
        "columnheader" => Role::ColumnHeader,
        "rowheader" => Role::RowHeader,
        "figure" => Role::Figure,
        "progressbar" => Role::ProgressBar,
        "status" => Role::Status,
        "alert" => Role::Alert,
        "separator" => Role::Separator,
        "switch" => Role::Switch,
        "tab" => Role::Tab,
        "tablist" => Role::TabList,
        "dialog" => Role::Dialog,
        "group" | "radiogroup" => Role::Group,
        "generic" => Role::Generic,
        _ => return None,
    })
}
fn native_focus(n: &Node) -> bool {
    matches!(
        tag(n),
        "button" | "input" | "select" | "textarea" | "summary"
    ) || (tag(n) == "a" && has(n, "href"))
        || editable(n)
}
fn role(n: &Node) -> Option<Role> {
    if let Some(r) = attr(n, "role").and_then(|s| s.split_ascii_whitespace().next()) {
        if matches!(r, "none" | "presentation") && !native_focus(n) && !has(n, "tabindex") {
            return None;
        }
        if let Some(r) = aria_role(r) {
            return Some(r);
        }
    }
    native_role(n)
}
fn states(n: &Node, r: Role, m: Meta) -> States {
    let tabindex = attr(n, "tabindex").and_then(|v| v.parse::<i32>().ok());
    let focusable = !m.disabled && (native_focus(n) || tabindex.is_some());
    let checked = if matches!(r, Role::CheckBox | Role::Radio | Role::Switch) {
        match attr(n, "aria-checked") {
            Some("mixed") => Some(Checked::Mixed),
            Some("true") => Some(Checked::True),
            Some("false") => Some(Checked::False),
            _ if tag(n) == "input" => Some(if has(n, "checked") {
                Checked::True
            } else {
                Checked::False
            }),
            _ => None,
        }
    } else {
        None
    };
    let selected = bool_attr(n, "aria-selected")
        .or_else(|| (r == Role::Option && tag(n) == "option").then(|| has(n, "selected")));
    let expanded =
        bool_attr(n, "aria-expanded").or_else(|| (r == Role::Details).then(|| has(n, "open")));
    let level = if r == Role::Heading {
        attr(n, "aria-level")
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|v| *v > 0)
            .or_else(|| {
                tag(n)
                    .strip_prefix('h')
                    .and_then(|s| s.parse().ok())
                    .filter(|v| *v > 0)
            })
    } else {
        None
    };
    States {
        disabled: m.disabled,
        focusable,
        tabbable: focusable && tabindex.unwrap_or(0) >= 0,
        checked,
        selected,
        expanded,
        readonly: has(n, "readonly") || flag(n, "aria-readonly"),
        protected: m.protected,
        level,
    }
}
fn hidden(n: &Node, style: &StyleTable, id: NodeId) -> bool {
    matches!(
        tag(n),
        "head" | "script" | "style" | "template" | "title" | "noscript"
    ) || has(n, "hidden")
        || has(n, "inert")
        || flag(n, "aria-hidden")
        || (tag(n) == "input" && input_type(n).eq_ignore_ascii_case("hidden"))
        || style.get(id, Property::Display) == Some("none")
        || matches!(
            style.get(id, Property::Visibility),
            Some("hidden" | "collapse")
        )
        || style
            .get(id, Property::Opacity)
            .and_then(|s| s.parse::<f32>().ok())
            .is_some_and(|x| x <= 0.)
}
struct Budget {
    remaining: usize,
}
impl Budget {
    fn charge(&mut self, n: usize) -> Result<(), Error> {
        self.remaining = self.remaining.checked_sub(n).ok_or(Error::Limit("work"))?;
        Ok(())
    }
}
struct Name {
    value: String,
    truncated: bool,
    cap: usize,
}
impl Name {
    fn new(cap: usize) -> Self {
        Self {
            value: String::new(),
            truncated: false,
            cap,
        }
    }
    fn add(&mut self, s: &str, b: &mut Budget) -> Result<(), Error> {
        let mut space = !self.value.is_empty();
        for c in s.chars() {
            b.charge(1)?;
            if c.is_whitespace() {
                space = !self.value.is_empty();
                continue;
            }
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                continue;
            }
            let need = c.len_utf8() + usize::from(space);
            if self.value.len() + need > self.cap {
                self.truncated = true;
                break;
            }
            if space {
                self.value.push(' ');
                space = false
            }
            self.value.push(c);
        }
        Ok(())
    }
}
fn text(
    doc: &Document,
    meta: &[Meta],
    root: NodeId,
    name: &mut Name,
    b: &mut Budget,
) -> Result<(), Error> {
    let mut cur = Some(root);
    while let Some(id) = cur {
        b.charge(1)?;
        let n = doc.node(id).ok_or(Error::InvalidTree)?;
        let m = meta[id.index() as usize];
        let skip = m.hidden || m.protected;
        if !skip {
            match &n.kind {
                NodeKind::Text(t) => name.add(t, b)?,
                NodeKind::Element { name: tag, .. } if tag == "img" => {
                    if let Some(a) = attr(n, "alt") {
                        name.add(a, b)?
                    }
                }
                _ => {}
            }
        }
        if name.truncated {
            return Ok(());
        }
        if !skip && let Some(child) = n.first_child {
            cur = Some(child);
            continue;
        }
        let mut up = id;
        loop {
            b.charge(1)?;
            if up == root {
                cur = None;
                break;
            }
            let node = doc.node(up).ok_or(Error::InvalidTree)?;
            if let Some(next) = node.next_sibling {
                cur = Some(next);
                break;
            }
            up = node.parent.ok_or(Error::InvalidTree)?;
        }
    }
    Ok(())
}
struct Names<'a> {
    doc: &'a Document,
    meta: &'a [Meta],
    ids: BTreeMap<&'a str, Option<NodeId>>,
    labels: BTreeMap<&'a str, Vec<NodeId>>,
}
impl Names<'_> {
    fn name(&self, id: NodeId, r: Role, cap: usize, b: &mut Budget) -> Result<Name, Error> {
        let n = self.doc.node(id).ok_or(Error::InvalidTree)?;
        let mut result = Name::new(cap);
        if let Some(refs) = attr(n, "aria-labelledby") {
            for key in refs.split_ascii_whitespace().take(8) {
                b.charge(key.len())?;
                if let Some(Some(target)) = self.ids.get(key)
                    && *target != id
                {
                    text(self.doc, self.meta, *target, &mut result, b)?
                }
            }
            if !result.value.is_empty() {
                return Ok(result);
            }
        }
        if let Some(a) = attr(n, "aria-label") {
            result.add(a, b)?;
            if !result.value.is_empty() {
                return Ok(result);
            }
        }
        if matches!(tag(n), "input" | "textarea" | "select" | "button") {
            if let Some(key) = attr(n, "id")
                && self.ids.get(key) == Some(&Some(id))
                && let Some(labels) = self.labels.get(key)
            {
                for label in labels {
                    text(self.doc, self.meta, *label, &mut result, b)?
                }
            }
            if result.value.is_empty() {
                let mut p = n.parent;
                while let Some(pid) = p {
                    b.charge(1)?;
                    let parent = self.doc.node(pid).ok_or(Error::InvalidTree)?;
                    if tag(parent) == "label" {
                        text(self.doc, self.meta, pid, &mut result, b)?;
                        break;
                    }
                    p = parent.parent;
                }
            }
            if !result.value.is_empty() {
                return Ok(result);
            }
        }
        if r == Role::Image
            && let Some(a) = attr(n, "alt")
        {
            result.add(a, b)?;
            return Ok(result);
        }
        if matches!(
            r,
            Role::Text
                | Role::Heading
                | Role::Link
                | Role::Button
                | Role::Option
                | Role::ListItem
                | Role::Cell
                | Role::ColumnHeader
                | Role::RowHeader
                | Role::Caption
                | Role::Summary
                | Role::Tab
                | Role::Status
                | Role::Alert
                | Role::CheckBox
                | Role::Radio
                | Role::Switch
        ) {
            text(self.doc, self.meta, id, &mut result, b)?;
            if !result.value.is_empty() {
                return Ok(result);
            }
        }
        if let Some(title) = attr(n, "title") {
            result.add(title, b)?;
        }
        Ok(result)
    }
}
fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = (a.x + a.width as i32).max(b.x + b.width as i32);
    let bottom = (a.y + a.height as i32).max(b.y + b.height as i32);
    Rect {
        x,
        y,
        width: (right - x) as u32,
        height: (bottom - y) as u32,
    }
}

/// Pass the actual committed DOM, computed styles and display list from the
/// same document generation. This does not inspect a live process by itself.
pub fn snapshot(
    scope: DocumentScope,
    doc: &Document,
    style: &StyleTable,
    display: &DisplayList,
    scroll: Scroll,
    limits: Limits,
) -> Result<Snapshot, Error> {
    let limits = limits.validate()?;
    if doc.nodes().len() > limits.max_dom_nodes {
        return Err(Error::Limit("DOM nodes"));
    }
    if display.commands().len() > limits.max_paint_items {
        return Err(Error::Limit("paint items"));
    }
    if display
        .commands()
        .iter()
        .any(|item| doc.node(item.node).is_none())
    {
        return Err(Error::InvalidTree);
    }
    if !doc.validate_links() {
        return Err(Error::InvalidTree);
    }
    let mut meta = vec![Meta::default(); doc.nodes().len()];
    let mut budget = Budget {
        remaining: limits.max_work,
    };
    let mut ids = BTreeMap::new();
    let mut labels: BTreeMap<&str, Vec<NodeId>> = BTreeMap::new();
    for (i, n) in doc.nodes().iter().enumerate() {
        budget.charge(1 + attrs(n).len())?;
        let id = NodeId::from_index(i as u32).ok_or(Error::InvalidTree)?;
        let inherited = n
            .parent
            .map(|p| meta[p.index() as usize])
            .unwrap_or_default();
        let depth = inherited.depth + usize::from(n.parent.is_some());
        if depth > limits.max_depth {
            return Err(Error::Limit("depth"));
        }
        // A closed details element exposes at most its first direct summary.
        // Scan actual sibling links once per disclosure and charge every visit.
        let closed_summary = if tag(n) == "details" && !has(n, "open") {
            let mut child = n.first_child;
            let mut summary = None;
            while let Some(cid) = child {
                budget.charge(1)?;
                let c = doc.node(cid).ok_or(Error::InvalidTree)?;
                if tag(c) == "summary" {
                    summary = Some(cid);
                    break;
                }
                child = c.next_sibling;
            }
            Some(summary)
        } else {
            None
        };
        let excluded = inherited
            .closed_summary
            .is_some_and(|summary| summary != Some(id));
        let m = Meta {
            hidden: inherited.hidden || excluded || hidden(n, style, id),
            closed_summary,
            disabled: inherited.disabled || has(n, "disabled") || flag(n, "aria-disabled"),
            protected: inherited.protected || is_password(n) || editable(n),
            depth,
            semantic: None,
        };
        meta[i] = m;
        if !m.hidden {
            if let Some(key) = attr(n, "id").filter(|v| !v.is_empty() && v.len() <= 256) {
                ids.entry(key).and_modify(|v| *v = None).or_insert(Some(id));
            }
            if tag(n) == "label"
                && let Some(key) = attr(n, "for").filter(|v| !v.is_empty() && v.len() <= 256)
            {
                let a = labels.entry(key).or_default();
                if a.len() < 4 {
                    a.push(id)
                }
            }
        }
    }
    let mut nodes = Vec::<SemanticNode>::new();
    let mut total = 0usize;
    // First pass determines the nearest semantic ancestor through any generic nodes.
    for (i, n) in doc.nodes().iter().enumerate() {
        let inherited = n.parent.and_then(|p| meta[p.index() as usize].semantic);
        meta[i].semantic = inherited;
        if meta[i].hidden
            || n.parent.is_some_and(|p| meta[p.index() as usize].protected)
            || (meta[i].protected && matches!(n.kind, NodeKind::Text(_)))
        {
            continue;
        }
        let Some(r) = role(n) else { continue };
        if nodes.len() >= limits.max_output_nodes {
            return Err(Error::Limit("semantic nodes"));
        }
        let id = NodeId::from_index(i as u32).ok_or(Error::InvalidTree)?;
        let st = states(n, r, meta[i]);
        let parent = inherited.map(|p| nodes[p].id);
        meta[i].semantic = Some(nodes.len());
        nodes.push(SemanticNode {
            id,
            parent,
            role: r,
            name: String::new(),
            name_truncated: false,
            states: st,
            bounds: None,
        });
    }
    let names = Names {
        doc,
        meta: &meta,
        ids,
        labels,
    };
    for n in &mut nodes {
        let nm = names.name(n.id, n.role, limits.max_name_bytes, &mut budget)?;
        total = total
            .checked_add(nm.value.len())
            .filter(|v| *v <= limits.max_total_name_bytes)
            .ok_or(Error::Limit("name bytes"))?;
        n.name = nm.value;
        n.name_truncated = nm.truncated;
    }
    let scroll = display.clamp_scroll(scroll);
    for v in display.visible(scroll) {
        budget.charge(1)?;
        let ni = v.command.node.index() as usize;
        let m = meta.get(ni).ok_or(Error::InvalidTree)?;
        if m.hidden
            || matches!(v.command.kind,DrawKind::Fill(c)|DrawKind::Text{color:c,..} if c.3==0)
        {
            continue;
        }
        let mut current = m.semantic;
        while let Some(i) = current {
            budget.charge(1)?;
            let n = &mut nodes[i];
            n.bounds = Some(match n.bounds {
                None => Bounds {
                    rect: v.clip,
                    fragments: 1,
                },
                Some(old) => Bounds {
                    rect: union(old.rect, v.clip),
                    fragments: old.fragments.saturating_add(1),
                },
            });
            current = n.parent.and_then(|p| meta[p.index() as usize].semantic);
        }
    }
    Ok(Snapshot {
        scope,
        viewport: display.viewport(),
        scroll,
        nodes,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use space_browser::{css, html, layout};
    const FIXTURE: &str = r#"<!doctype html><html><head><title>Fixture</title><style>.css-hidden{display:none}.invisible{visibility:hidden}.zero{opacity:0}</style></head><body><main><h1>Account overview</h1><nav><a href='local:guide'>Help guide</a></nav><form aria-label='Registration'><label for='secret'>Passphrase</label><input id='secret' type='password' value='SECRET_PASSWORD_987'><label for='account'>Account</label><input id='account' value='PRIVATE_VALUE_123'><label>Notes<textarea>PRIVATE_TEXTAREA_456</textarea></label><span id='custom'>Custom label</span><button aria-labelledby='custom' aria-label='wrong'>Wrong visual label</button><button disabled>Disabled action</button><input type='checkbox' checked disabled aria-label='Accept terms'><div role='checkbox' aria-checked='mixed' aria-label='Partial selection' tabindex='0'>Selection</div><fieldset disabled><button>Fieldset action</button></fieldset><div contenteditable='true' aria-label='Private editor'><span>PRIVATE_EDITOR_789</span><button aria-label='PRIVATE_EDITOR_CHILD_987'>editor child</button></div></form><table><caption>Project costs</caption><tr><th scope='col'>Project</th><th scope='col'>Cost</th></tr><tr><th scope='row'>Browser</th><td>12</td></tr></table><div hidden><button>HIDDEN_HTML_LEAK</button></div><div class='css-hidden'><button>HIDDEN_CSS_LEAK</button></div><div aria-hidden='true'><button>ARIA_HIDDEN_LEAK</button></div><div inert><button>INERT_LEAK</button></div><div class='invisible'><button>CSS_VISIBILITY_LEAK</button></div><div class='zero'><button>CSS_OPACITY_LEAK</button></div></main></body></html>"#;
    fn engine(source: &str, view: Viewport) -> (Document, StyleTable, DisplayList) {
        let doc = html::parse(
            source.as_bytes(),
            html::Limits::default(),
            html::ScanMode::Auto,
        )
        .unwrap();
        let st = css::compute(&doc, &[], css::Limits::default()).unwrap();
        let display = layout::layout(&doc, &st, view, layout::Limits::default()).unwrap();
        (doc, st, display)
    }
    fn scope() -> DocumentScope {
        DocumentScope::new("local:semantic-fixture", 1, 7).unwrap()
    }
    fn find<'a>(s: &'a Snapshot, name: &str, r: Role) -> &'a SemanticNode {
        s.nodes()
            .iter()
            .find(|n| n.name == name && n.role == r)
            .unwrap_or_else(|| panic!("missing {r:?}: {name}"))
    }
    #[test]
    fn native_roles_labels_state_and_private_redaction() {
        let (d, c, l) = engine(
            FIXTURE,
            Viewport {
                width: 900,
                height: 1500,
            },
        );
        let s = snapshot(scope(), &d, &c, &l, Scroll::default(), Limits::default()).unwrap();
        assert_eq!(
            find(&s, "Account overview", Role::Heading).states.level,
            Some(1)
        );
        assert!(find(&s, "Help guide", Role::Link).states.focusable);
        assert!(find(&s, "Registration", Role::Form).parent.is_some());
        let password = find(&s, "Passphrase", Role::TextBox);
        assert!(password.states.protected && password.states.focusable);
        assert!(find(&s, "Account", Role::TextBox).states.focusable);
        assert!(find(&s, "Notes", Role::TextBox).states.protected);
        assert!(find(&s, "Custom label", Role::Button).states.focusable);
        assert!(find(&s, "Disabled action", Role::Button).states.disabled);
        assert!(!find(&s, "Fieldset action", Role::Button).states.focusable);
        let cb = find(&s, "Accept terms", Role::CheckBox);
        assert_eq!(cb.states.checked, Some(Checked::True));
        assert!(!cb.states.focusable);
        let mixed = find(&s, "Partial selection", Role::CheckBox);
        assert_eq!(mixed.states.checked, Some(Checked::Mixed));
        assert!(mixed.states.tabbable);
        find(&s, "Project costs", Role::Caption);
        find(&s, "Project", Role::ColumnHeader);
        find(&s, "Browser", Role::RowHeader);
        find(&s, "12", Role::Cell);
        let data = format!("{s:?}");
        for forbidden in [
            "SECRET_PASSWORD_987",
            "PRIVATE_VALUE_123",
            "PRIVATE_TEXTAREA_456",
            "PRIVATE_EDITOR_789",
            "PRIVATE_EDITOR_CHILD_987",
            "HIDDEN_HTML_LEAK",
            "HIDDEN_CSS_LEAK",
            "ARIA_HIDDEN_LEAK",
            "INERT_LEAK",
            "CSS_VISIBILITY_LEAK",
            "CSS_OPACITY_LEAK",
        ] {
            assert!(!data.contains(forbidden), "leaked {forbidden}")
        }
    }
    #[test]
    fn closed_disclosures_never_export_hidden_names_or_references() {
        let src = "<details>SECRET_TEXT<div id='private'>SECRET_REFERENCE</div><summary>Public summary</summary><summary>SECRET_SECOND_SUMMARY</summary><a href='local:guide'>SECRET_LINK</a></details><button aria-labelledby='private' aria-label='Public fallback'>Visible</button><details><div>SECRET_NO_SUMMARY</div></details><details open='false'><summary>Open summary</summary><p>Open contents</p></details>";
        let (d, c, l) = engine(
            src,
            Viewport {
                width: 320,
                height: 320,
            },
        );
        let s = snapshot(scope(), &d, &c, &l, Scroll::default(), Limits::default()).unwrap();
        find(&s, "Public summary", Role::Summary);
        find(&s, "Public fallback", Role::Button);
        find(&s, "Open contents", Role::Text);
        assert!(!format!("{s:?}").contains("SECRET_"));
    }

    #[test]
    fn exact_visible_clipped_geometry_and_offscreen_nodes() {
        let src = "<html><body><a href='local:about'>Visible link</a><div style='height:700px'>Spacer</div><button>Lower button</button></body></html>";
        let (d, c, l) = engine(
            src,
            Viewport {
                width: 320,
                height: 140,
            },
        );
        let first = snapshot(scope(), &d, &c, &l, Scroll::default(), Limits::default()).unwrap();
        let link = find(&first, "Visible link", Role::Link);
        assert!(link.visible_focus_candidate());
        let r = link.bounds.unwrap().rect;
        assert!(
            r.x >= 0 && r.y >= 0 && r.x + r.width as i32 <= 320 && r.y + r.height as i32 <= 140
        );
        assert!(l.hit_test(first.scroll, r.x, r.y).is_some());
        let lower = find(&first, "Lower button", Role::Button);
        assert!(lower.bounds.is_none());
        assert!(!lower.visible_focus_candidate());
        let second = snapshot(
            scope(),
            &d,
            &c,
            &l,
            Scroll { x: 0, y: u32::MAX },
            Limits::default(),
        )
        .unwrap();
        assert_eq!(second.scroll, l.clamp_scroll(Scroll { x: 0, y: u32::MAX }));
        assert!(find(&second, "Visible link", Role::Link).bounds.is_none());
        assert!(find(&second, "Lower button", Role::Button).bounds.is_some());
        assert_eq!(lower.id, find(&second, "Lower button", Role::Button).id);
    }
    #[test]
    fn document_node_handles_never_match_another_generation() {
        let (d, c, l) = engine(
            "<h1>Same</h1>",
            Viewport {
                width: 320,
                height: 140,
            },
        );
        let a = snapshot(scope(), &d, &c, &l, Scroll::default(), Limits::default()).unwrap();
        let key = a.key(find(&a, "Same", Role::Heading).id).unwrap();
        assert!(a.lookup(&key).is_some());
        for other in [
            DocumentScope::new("local:semantic-fixture", 1, 8).unwrap(),
            DocumentScope::new("local:semantic-fixture", 2, 7).unwrap(),
            DocumentScope::new("local:other", 1, 7).unwrap(),
        ] {
            let b = snapshot(other, &d, &c, &l, Scroll::default(), Limits::default()).unwrap();
            assert!(b.lookup(&key).is_none())
        }
        assert!(DocumentScope::new("local:bad origin", 1, 1).is_err());
    }
    #[test]
    fn caps_duplicate_labels_utf8_and_paint_are_conservative() {
        let src = "<p id='dupe'>Wrong first</p><p id='dupe'>Wrong second</p><button aria-labelledby='dupe' aria-label='Fallback title'>button</button><h1>Ångström 東京long</h1>";
        let (d, c, l) = engine(
            src,
            Viewport {
                width: 320,
                height: 200,
            },
        );
        let s = snapshot(scope(), &d, &c, &l, Scroll::default(), Limits::default()).unwrap();
        find(&s, "Fallback title", Role::Button);
        let short = snapshot(
            scope(),
            &d,
            &c,
            &l,
            Scroll::default(),
            Limits {
                max_name_bytes: 7,
                ..Limits::default()
            },
        )
        .unwrap();
        let heading = short
            .nodes()
            .iter()
            .find(|n| n.role == Role::Heading)
            .unwrap();
        assert!(heading.name_truncated && heading.name.len() <= 7);
        for limits in [
            Limits {
                max_dom_nodes: 1,
                ..Limits::default()
            },
            Limits {
                max_output_nodes: 1,
                ..Limits::default()
            },
            Limits {
                max_paint_items: 1,
                ..Limits::default()
            },
            Limits {
                max_work: 1,
                ..Limits::default()
            },
            Limits {
                max_total_name_bytes: 1,
                ..Limits::default()
            },
        ] {
            assert!(matches!(
                snapshot(scope(), &d, &c, &l, Scroll::default(), limits),
                Err(Error::Limit(_))
            ))
        }
    }
}
