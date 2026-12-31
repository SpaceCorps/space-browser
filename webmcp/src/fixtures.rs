//! Explicit local trusted fixture providers. No network, JS or filesystem I/O.
use super::*;
use serde_json::json;
const READ: ProviderId = ProviderId(1);
const WRITE: ProviderId = ProviderId(2);
#[derive(Default)]
pub struct FixtureStore {
    notes: BTreeMap<DocumentHandle, String>,
    tools: BTreeMap<DocumentHandle, (ToolHandle, ToolHandle)>,
}
fn spec(name: &str, description: &str, input: Value, output: Value, read_only: bool) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        input_schema: Schema::compile(input).unwrap(),
        output_schema: Some(Schema::compile(output).unwrap()),
        annotations: Annotations {
            read_only_hint: read_only,
            requires_user_confirmation: !read_only,
            untrusted_content_hint: true,
        },
        exposed_to_origins: BTreeSet::new(),
        composed_under_ancestor_origins: BTreeSet::new(),
    }
}
impl FixtureStore {
    /// Called only for an explicitly approved local fixture top-level document.
    pub fn install(
        &mut self,
        registry: &mut Registry,
        doc: DocumentHandle,
        note: String,
    ) -> Result<(ToolHandle, ToolHandle)> {
        if !registry.origin(doc)?.is_fixture()
            || registry.top(doc)? != doc
            || note.len() > 4096
            || self.tools.contains_key(&doc)
        {
            return Err(Error::Unauthorized);
        }
        self.prune(registry);
        if self.tools.len() >= MAX_DOCUMENTS {
            return Err(Error::Limit);
        }
        let output = json!({"type":"object","properties":{"note":{"type":"string","maxLength":4096}},"required":["note"],"additionalProperties":false});
        let read = registry.register(
            doc,
            spec(
                "read_note",
                "Read the note on this local fixture.",
                json!({"type":"object","additionalProperties":false}),
                output.clone(),
                true,
            ),
            READ,
        )?;
        let write=match registry.register(doc,spec("replace_note","Replace the local fixture note; requires confirmation.",json!({"type":"object","properties":{"note":{"type":"string","maxLength":4096}},"required":["note"],"additionalProperties":false}),output,false),WRITE){Ok(w)=>w,Err(e)=>{registry.unregister(doc,read)?;return Err(e)}};
        self.notes.insert(doc, note);
        self.tools.insert(doc, (read, write));
        Ok((read, write))
    }
    pub fn prune(&mut self, registry: &Registry) {
        self.tools.retain(|d, _| registry.document(*d).is_ok());
        self.notes.retain(|d, _| self.tools.contains_key(d))
    }
    /// Execute exact pending request from authoritative registry. Caller cannot
    /// replace approval input, provider, or tool by supplying an Execution copy.
    pub fn run(
        &mut self,
        registry: &mut Registry,
        id: ExecutionId,
        now: u64,
    ) -> Result<ResultEnvelope> {
        registry.clock(now)?;
        let p = registry.pending.get(&id).ok_or(Error::UnknownExecution)?;
        let e = p.execution.clone();
        if e.deadline_ms <= now {
            return Err(Error::Expired);
        }
        let r = registry.registration(e.tool)?;
        registry.exposed(&e.caller, r)?;
        let doc = e.tool.document;
        let (read, write) = self.tools.get(&doc).ok_or(Error::Unauthorized)?;
        let current = self.notes.get(&doc).ok_or(Error::Unauthorized)?;
        let (next, change) = if e.provider == READ && e.tool == *read {
            (current.clone(), false)
        } else if e.provider == WRITE && e.tool == *write {
            (
                e.input
                    .get("note")
                    .and_then(Value::as_str)
                    .ok_or(Error::InvalidDefinition)?
                    .to_owned(),
                true,
            )
        } else {
            return Err(Error::Unauthorized);
        };
        registry.claim_dispatch(id, e.provider, now)?;
        let out = registry.finish(id, e.provider, json!({"note":next}), now)?;
        if change {
            self.notes.insert(doc, next);
        }
        Ok(out)
    }
}
