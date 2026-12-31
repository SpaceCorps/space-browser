//! Bounded immutable projection of the real space_browser HTML arena. No mutable DOM or HTML injection.
use crate::Error;
use serde_json::{Value, json};
use space_browser::html::{Document, NodeId, NodeKind};
use std::collections::BTreeSet;

const MAX_NODES: usize = 4096;
const MAX_DOCUMENT_BYTES: usize = 256 * 1024;
const MAX_PROJECTED_BYTES: usize = 64 * 1024;
const MAX_WORK: usize = 16_384;
const MAX_ID_BYTES: usize = 256;
const MAX_TEXT_BYTES: usize = 4096;

pub(crate) fn snapshot(doc: &Document) -> Result<Value, Error> {
    if doc.nodes().len() > MAX_NODES || doc.payload_bytes() > MAX_DOCUMENT_BYTES {
        return Err(Error::DomQuota);
    }
    let mut ids = BTreeSet::new();
    let mut entries = Vec::new();
    let mut stack = vec![doc.root()];
    let mut budget = MAX_WORK;
    let mut total = 0usize;
    while let Some(nodeid) = stack.pop() {
        budget = budget.checked_sub(1).ok_or(Error::DomQuota)?;
        let n = doc.node(nodeid).ok_or(Error::DomQuota)?;
        if let NodeKind::Element { name, attributes } = &n.kind
            && let Some(id) = attributes
                .iter()
                .find(|a| a.name == "id")
                .map(|a| a.value.as_str())
        {
            if id.len() > MAX_ID_BYTES {
                return Err(Error::DomQuota);
            }
            // First matching element in actual tree order; never use HTML source regex.
            if !id.is_empty() && ids.insert(id.to_string()) {
                let text = bounded_text(doc, nodeid, &mut budget)?;
                total = total
                    .checked_add(id.len() + name.len() + text.len() + 64)
                    .ok_or(Error::DomQuota)?;
                if total > MAX_PROJECTED_BYTES {
                    return Err(Error::DomQuota);
                }
                entries
                    .push(json!({"id":id,"tagName":name.to_ascii_uppercase(),"textContent":text}));
            }
        }
        let children: Vec<_> = doc.children(nodeid).collect();
        if children.len() > MAX_NODES {
            return Err(Error::DomQuota);
        }
        stack.extend(children.into_iter().rev());
    }
    let value = Value::Array(entries);
    if serde_json::to_vec(&value)
        .map_err(|_| Error::DomQuota)?
        .len()
        > MAX_PROJECTED_BYTES
    {
        return Err(Error::DomQuota);
    }
    Ok(value)
}
fn bounded_text(doc: &Document, id: NodeId, budget: &mut usize) -> Result<String, Error> {
    let mut out = String::new();
    let mut stack = vec![id];
    while let Some(id) = stack.pop() {
        *budget = budget.checked_sub(1).ok_or(Error::DomQuota)?;
        let n = doc.node(id).ok_or(Error::DomQuota)?;
        if let NodeKind::Text(s) = &n.kind {
            if out.len() + s.len() > MAX_TEXT_BYTES {
                return Err(Error::DomQuota);
            }
            out.push_str(s)
        }
        let children: Vec<_> = doc.children(id).collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}
/// A minimal `document.getElementById` read API over frozen data, not a standards DOM.
/// The snapshot is captured in lexical closure, removed from globals before untrusted script.
pub(crate) const BOOTSTRAP: &str = r#"
(() => {
  'use strict';
  const entries = globalThis.__spaceFixtureDocument;
  delete globalThis.__spaceFixtureDocument;
  const byId = Object.create(null);
  for (const entry of entries) byId[entry.id] = Object.freeze(entry);
  const getElementById = id => typeof id === 'string' && Object.hasOwn(byId, id) ? byId[id] : null;
  Object.defineProperty(globalThis, 'document', {value:Object.freeze({getElementById}),writable:false,configurable:false});
  for (const name of ['Atomics','SharedArrayBuffer','WebAssembly','console','print','loadScript','scriptArgs']) Reflect.deleteProperty(globalThis,name);
})();
"#;
