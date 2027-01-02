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

#[cfg(test)]
mod cache_policy_tests {
    use super::*;
    use crate::{Scopes, Session};
    use space_browser::layout::Viewport;
    use std::collections::BTreeMap;

    #[test]
    fn actual_semantic_policy_refusal_is_retained_and_navigation_clears_exact_view() {
        // A shallow actual document with more semantic buttons than the
        // semantic output cap, but well below Session's parse/style/layout
        // caps. No network, script or private input.
        let overflow = "<button aria-label=x></button>".repeat(MAX_NODES + 1);
        let pages = BTreeMap::from([
            ("overflow".into(), overflow.into_bytes()),
            ("small".into(), b"<h1>Small approved fixture</h1>".to_vec()),
        ]);
        let mut session = Session::new(
            pages,
            "overflow",
            Viewport {
                width: 411,
                height: 587,
            },
            Scopes {
                scroll: false,
                viewport: true,
                navigate: true,
            },
        )
        .unwrap();
        session.enable_semantic_tree();
        let initial = session.context();
        let initial_scope = DocumentScope::new("local:overflow", 1, session.generation).unwrap();
        let initial_revision = session.revision;

        // Prove the actual reason, rather than accepting an unrelated parser,
        // CSS, layout or accessibility failure as a successful cap test.
        let direct = ax::snapshot(
            initial_scope.clone(),
            &session.doc,
            &session.style,
            &session.paint,
            session.scroll,
            ax::Limits {
                max_output_nodes: MAX_NODES,
                ..Default::default()
            },
        );
        assert!(matches!(direct, Err(ax::Error::Limit("semantic nodes"))));
        let read = |s: &mut Session, context: &Value| {
            s.call(
                "browser.semantic_tree",
                &json!({"context":context,"offset":0,"limit":1}),
            )
        };
        let cached_refusal = |s: &Session| {
            let (scope, revision, result) = s.semantic.current.as_ref().unwrap();
            assert_eq!(scope, &initial_scope);
            assert_eq!(*revision, initial_revision);
            assert_eq!(
                result.as_ref().err().copied(),
                Some("semantic snapshot refused by bounded policy")
            );
        };
        assert!(session.semantic.current.is_none());
        assert_eq!(
            read(&mut session, &initial),
            Err("semantic snapshot refused by bounded policy")
        );
        cached_refusal(&session);
        assert_eq!(
            read(&mut session, &initial),
            Err("semantic snapshot refused by bounded policy")
        );
        assert_eq!(session.context(), initial);
        cached_refusal(&session);

        // A no-op viewport and refused navigation preserve the exact view
        // and its stored refusal.
        session
            .call(
                "browser.set_viewport",
                &json!({"context":initial,"width":411,"height":587}),
            )
            .unwrap();
        assert_eq!(session.context(), initial);
        cached_refusal(&session);
        assert!(
            session
                .call(
                    "browser.navigate",
                    &json!({"context":initial,"page":"not-approved"}),
                )
                .is_err()
        );
        assert_eq!(session.context(), initial);
        cached_refusal(&session);

        // A successful actual document change clears the old refusal even
        // though the new view revision starts at the same numeric value.
        let next = session
            .call(
                "browser.navigate",
                &json!({"context":initial,"page":"small"}),
            )
            .unwrap()["context"]
            .clone();
        assert_ne!(next, initial);
        assert_eq!(session.revision, initial_revision);
        assert!(session.semantic.current.is_none());
        assert!(read(&mut session, &initial).is_err());
        assert!(session.semantic.current.is_none());
        let visible = session
            .call(
                "browser.semantic_tree",
                &json!({"context":next,"offset":0,"limit":128}),
            )
            .unwrap();
        assert!(
            visible["rows"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["name"] == "Small approved fixture")
        );
        let (scope, revision, result) = session.semantic.current.as_ref().unwrap();
        assert_eq!(scope.origin(), "local:small");
        assert_ne!(scope.navigation(), initial_scope.navigation());
        assert_eq!(*revision, initial_revision);
        assert!(result.is_ok());

        let revisit = session
            .call(
                "browser.navigate",
                &json!({"context":next,"page":"overflow"}),
            )
            .unwrap()["context"]
            .clone();
        assert!(session.semantic.current.is_none());
        assert_eq!(
            read(&mut session, &revisit),
            Err("semantic snapshot refused by bounded policy")
        );
        let (scope, revision, result) = session.semantic.current.as_ref().unwrap();
        assert_eq!(scope.origin(), "local:overflow");
        assert_ne!(scope.navigation(), initial_scope.navigation());
        assert_eq!(*revision, initial_revision);
        assert!(result.is_err());
    }
}
