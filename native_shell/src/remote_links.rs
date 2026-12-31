//! Static native hyperlink inspection; never dispatches DOM events or fetches.
use space_browser::{
    css::{Property, StyleTable},
    html::{Document, Node, NodeId, NodeKind},
    layout::{DisplayList, DrawKind, Scroll},
};
use space_browser_network::{FetchError, LinkTarget};
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LinkError {
    BlockedAnchor,
    Resolve(FetchError),
    MissingFragment,
    HistoryLimit,
}
impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Static link blocked: {self:?}")
    }
}
impl std::error::Error for LinkError {}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteLink {
    pub node: NodeId,
    pub target: LinkTarget,
}
fn attr<'a>(n: &'a Node, name: &str) -> Option<&'a str> {
    if let NodeKind::Element { attributes, .. } = &n.kind {
        attributes
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .map(|a| a.value.as_str())
    } else {
        None
    }
}
fn hidden(n: &Node, id: NodeId, style: &StyleTable) -> bool {
    attr(n, "hidden").is_some()
        || attr(n, "inert").is_some()
        || attr(n, "aria-hidden").is_some_and(|s| s.eq_ignore_ascii_case("true"))
        || style.get(id, Property::Display) == Some("none")
        || matches!(
            style.get(id, Property::Visibility),
            Some("hidden" | "collapse")
        )
        || style
            .get(id, Property::Opacity)
            .and_then(|s| s.parse::<f32>().ok())
            .is_some_and(|v| v <= 0.)
}
fn actual_ink(kind: DrawKind) -> bool {
    !matches!(kind,DrawKind::Fill(c)|DrawKind::Text{color:c,..} if c.3==0)
}
/// Inspect the real topmost clipped paint hit, then its actual ancestor chain.
/// No fallback to nearby/offscreen/hidden anchors, synthetic click, form or JS.
pub(crate) fn anchor_at<'a>(
    doc: &'a Document,
    style: &StyleTable,
    paint: &DisplayList,
    scroll: Scroll,
    x: i32,
    y: i32,
) -> Option<Result<(NodeId, &'a str), LinkError>> {
    let hit = paint.hit_test(scroll, x, y)?;
    if !actual_ink(hit.command.kind) {
        return None;
    }
    let mut id = hit.command.node;
    let mut candidate = None;
    let mut blocked = false;
    for _ in 0..doc.nodes().len().min(128) {
        let n = doc.node(id)?;
        blocked |= hidden(n, id, style)
            || attr(n, "aria-disabled").is_some_and(|s| s.eq_ignore_ascii_case("true"));
        if let NodeKind::Element { name, attributes } = &n.kind {
            blocked |= attributes.iter().any(|a| a.name.starts_with("on"))
                || matches!(
                    name.as_str(),
                    "button" | "input" | "select" | "textarea" | "form" | "iframe" | "script"
                );
            if name == "a" {
                if candidate.is_some() {
                    blocked = true
                }
                if let Some(href) = attr(n, "href") {
                    candidate = Some((id, href));
                }
                blocked |= attributes.iter().any(|a| {
                    a.name == "download"
                        || a.name == "ping"
                        || (a.name == "target"
                            && !a.value.is_empty()
                            && !a.value.eq_ignore_ascii_case("_self"))
                });
            }
        }
        match n.parent {
            Some(p) => id = p,
            None => {
                return candidate.map(|a| {
                    if blocked {
                        Err(LinkError::BlockedAnchor)
                    } else {
                        Ok(a)
                    }
                });
            }
        }
    }
    None
}
fn under_visible_target(
    doc: &Document,
    style: &StyleTable,
    mut node: NodeId,
    target: NodeId,
) -> bool {
    let mut found = false;
    for _ in 0..doc.nodes().len().min(128) {
        let Some(n) = doc.node(node) else {
            return false;
        };
        if hidden(n, node, style) {
            return false;
        }
        if node == target {
            found = true
        }
        match n.parent {
            Some(p) => node = p,
            None => return found,
        }
    }
    false
}
/// Same-document fragments only. Require a unique exact target and actual
/// nontransparent layout geometry (even if currently offscreen). No invented box.
pub(crate) fn fragment_scroll(
    doc: &Document,
    style: &StyleTable,
    paint: &DisplayList,
    id: &str,
) -> Option<Scroll> {
    if id.is_empty() {
        return Some(Scroll::default());
    }
    let mut target = None;
    for (i, n) in doc.nodes().iter().enumerate() {
        if attr(n, "id") == Some(id)
            || matches!(&n.kind,NodeKind::Element{name,..} if name=="a")
                && attr(n, "name") == Some(id)
        {
            if target.is_some() {
                return None;
            }
            target = NodeId::from_index(i as u32)
        }
    }
    let target = target?;
    let y = paint
        .commands()
        .iter()
        .filter(|cmd| actual_ink(cmd.kind) && under_visible_target(doc, style, cmd.node, target))
        .map(|cmd| cmd.rect.y)
        .min()?;
    Some(paint.clamp_scroll(Scroll {
        x: 0,
        y: y.max(0) as u32,
    }))
}
