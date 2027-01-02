//! Paged, read-only presentation of the existing bounded native semantic snapshot.
//! No ID here is an action capability. Scope and revision are host-supplied.
use serde_json::{Value, json};
use space_browser::{
    css::StyleTable,
    html::{Document, NodeId},
    layout::{DisplayList, Scroll},
};
use space_browser_accessibility::{
    self as ax, Checked, DocumentScope, Role, SemanticNode, Snapshot,
};
pub(super) const MAX_NODES: usize = 4096;
const MAX_ROWS: usize = 128;
#[derive(Default)]
pub(super) struct Cache {
    current: Option<(DocumentScope, u64, Result<Snapshot, &'static str>)>,
}
pub(super) struct Page {
    pub rows: Vec<Value>,
    pub next: Option<usize>,
}
impl Cache {
    pub fn clear(&mut self) {
        self.current = None;
    }
    pub fn snapshot(
        &mut self,
        scope: DocumentScope,
        revision: u64,
        doc: &Document,
        style: &StyleTable,
        paint: &DisplayList,
        scroll: Scroll,
    ) -> Result<&Snapshot, &'static str> {
        if revision == 0 {
            return Err("invalid semantic revision");
        }
        if !self
            .current
            .as_ref()
            .is_some_and(|(current, rev, _)| current == &scope && *rev == revision)
        {
            // Cache both success and refusal exactly once per current view.
            let result = ax::snapshot(
                scope.clone(),
                doc,
                style,
                paint,
                scroll,
                ax::Limits {
                    max_output_nodes: MAX_NODES,
                    ..Default::default()
                },
            )
            .map_err(|_| "semantic snapshot refused by bounded policy");
            self.current = Some((scope, revision, result));
        }
        self.current
            .as_ref()
            .ok_or("semantic snapshot unavailable")?
            .2
            .as_ref()
            .map_err(|e| *e)
    }
}
pub(super) fn page(snapshot: &Snapshot, offset: usize, limit: usize) -> Result<Page, &'static str> {
    if offset > MAX_NODES || !(1..=MAX_ROWS).contains(&limit) {
        return Err("semantic page bounds");
    }
    let nodes = snapshot.nodes();
    let rows: Vec<_> = nodes.iter().skip(offset).take(limit).map(row).collect();
    let end = offset + rows.len();
    Ok(Page {
        rows,
        next: (end < nodes.len()).then_some(end),
    })
}
/// Return exactly the same projection as a paged row, not a second DOM
/// inspection path. Hidden, omitted and nonexistent IDs all return None.
pub(super) fn by_id(snapshot: &Snapshot, id: u32) -> Result<Option<Value>, &'static str> {
    let nodes = snapshot.nodes();
    if nodes.len() > MAX_NODES {
        return Err("semantic snapshot bounds");
    }
    Ok(nodes.iter().find(|n| n.id.index() == id).map(row))
}
fn role_name(role: Role) -> &'static str {
    match role {
        Role::Document => "document",
        Role::Text => "text",
        Role::Generic => "generic",
        Role::Group => "group",
        Role::Heading => "heading",
        Role::Link => "link",
        Role::Button => "button",
        Role::TextBox => "textbox",
        Role::SearchBox => "searchbox",
        Role::CheckBox => "checkbox",
        Role::Radio => "radio",
        Role::ComboBox => "combobox",
        Role::ListBox => "listbox",
        Role::Option => "option",
        Role::SpinButton => "spinbutton",
        Role::Slider => "slider",
        Role::Image => "image",
        Role::Main => "main",
        Role::Navigation => "navigation",
        Role::Banner => "banner",
        Role::ContentInfo => "contentinfo",
        Role::Complementary => "complementary",
        Role::Article => "article",
        Role::Region => "region",
        Role::Form => "form",
        Role::List => "list",
        Role::ListItem => "listitem",
        Role::Table => "table",
        Role::Caption => "caption",
        Role::Row => "row",
        Role::Cell => "cell",
        Role::ColumnHeader => "columnheader",
        Role::RowHeader => "rowheader",
        Role::Figure => "figure",
        Role::ProgressBar => "progressbar",
        Role::Status => "status",
        Role::Alert => "alert",
        Role::Separator => "separator",
        Role::Details => "details",
        Role::Summary => "summary",
        Role::Switch => "switch",
        Role::Tab => "tab",
        Role::TabList => "tablist",
        Role::Dialog => "dialog",
    }
}
fn row(n: &SemanticNode) -> Value {
    let s = n.states;
    let checked = s.checked.map(|c| match c {
        Checked::False => "false",
        Checked::True => "true",
        Checked::Mixed => "mixed",
    });
    json!({"id":n.id.index(),"parent":n.parent.map(NodeId::index),"role":role_name(n.role),"name":n.name,"name_truncated":n.name_truncated,
        "states":{"disabled":s.disabled,"focusable":s.focusable,"tabbable":s.tabbable,"checked":checked,"selected":s.selected,"expanded":s.expanded,"readonly":s.readonly,"protected":s.protected,"level":s.level},
        "bounds":n.bounds.map(|b| json!({"x":b.rect.x,"y":b.rect.y,"width":b.rect.width,"height":b.rect.height,"fragments":b.fragments}))})
}
