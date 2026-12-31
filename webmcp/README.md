# WebMCP internal document registry

## Status

Space Browser implements a **native policy and provider registry**, independently tested. It is not a web JavaScript implementation, a network listener, or a compliance claim. Space Browser does not yet execute general web page JavaScript. No website receives an invented navigator, document or window API.

Research (2026-12-31):
- [WebML Community Group WebMCP living draft](https://webmachinelearning.github.io/webmcp/) sections 4–6. The current draft models tool registration coupled to a document, snapshot registrations, distinct discovery and invocation, and browser-agent observation. Cross-origin discovery requires provider and caller opt-in. The browser-agent composition rule checks the complete embedding ancestry and the permissions-policy feature.
- [Chromium Early Preview guide](https://developer.chrome.com/docs/ai/webmcp/imperative-api) and [API updates](https://developer.chrome.com/docs/ai/webmcp/updates). The shipping experiment's naming/shape differs from the living draft as it evolves; the docs describe document.modelContext while the newer living draft describes window.toolManager and model-context consumers. Treat both as evolving, not finalized cross-browser standards.
- [JSON Schema 2020-12](https://json-schema.org/draft/2020-12/json-schema-validation). The compile step implements a small explicit fail-closed subset; see below.

The native API intentionally does not commit to draft JavaScript names. A future JS binding must map real document/frame identity from the engine and schedule the actually registered callback on its own event loop. Browser agents are not privileged page scripts. A future MCP stdio adapter exposes policy-filtered metadata and sends proposed calls to trusted UI; it must never accept approval decisions, provider IDs, worker callback output, clock values, frame handles or navigation events from untrusted remote requests.

## Registry lifecycle and host integration
1. The host calls Registry::navigate(frame, canonical_origin, parent_document, composition_allowed) only after a committed real cross-document navigation. A new generation retires the previous document and descendants even if the origin is unchanged. For fragment-only same-document navigation, keep the same generation. Document and registration identities are opaque and process-unique; never infer handles from names. Returned cancellation IDs belong to the host provider dispatcher.
2. On trusted registration from that exact document, compile each schema; call register(document, ToolSpec, ProviderId). Duplicate names in a document fail; another document may have the same name. The provider ID is assigned by the trusted host only. ToolHandle is a specific immutable snapshot; unregister verifies owner and generation, aborts affected calls, and cannot remove a newer registration. No fake live code registration from arbitrary data or remote RPC.
3. For an explicitly user-approved active tab, grant_agent(top_document) creates a scoped browser-agent session. It provides discovery only, not invocation authorization. Caller::Browser(agent) is confined to that document tree; ancestor-origin composition and host permissions-policy must allow each ancestor. Caller::Page additionally requires exact two-sided cross-origin opt-in and same active tree. Exact canonical origin includes origin port; no wildcard, opaque, data, file or insecure non-loopback HTTP. Origin::fixture is separate, host-created approved local fixture identity, never an actual web origin.
4. Discover returns scoped, alphabetically sorted ToolView snapshots; annotation values and descriptions are tainted page data. Readiness is an advisory registration-completion signal, not authorization; pending readiness times out after 10 seconds. Never treat a claimed readOnlyHint or apparently benign description as proof of effect. Origin is always shown in trusted UI.
5. The agent proposes prepare(caller, tool, input, monotonic_ms). It validates the schema, checks exposure, creates time-bounded immutable request. Show actual origin, exact name and exact confirmation input using approval_request(request_id), the trusted stored request; page description is untrusted context. Only an independently confirmed trusted human decision may call decide(request_id, Approve/Deny, host_monotonic_ms). Even read-only claims require explicit confirmation in this conservative implementation. A denial is consumed and cannot be replayed.
6. begin(approval_id, host_time) consumes approval once and returns the exact immutable previously reviewed input and a host dispatch identity (Execution getters; no externally mutable fields). Recheck exposure/schema; never substitute agent-supplied payload. Dispatch only a genuinely registered document callback or trusted fixture provider. Registry does not implement arbitrary JS evaluation. Cancelled execution IDs from close/navigation/revoke/unregister/expire must abort provider work where possible. Cancellation cannot guarantee rollback of already committed external actions; do not imply otherwise.
7. finish(execution_id, exact_provider_id, result, host_time) accepts only a current pending execution, rechecks document, tool, permission and output schema/size. ResultEnvelope is always tainted even if output annotation claims otherwise. reject accepts only typed provider failure without returning arbitrary exception text. Late/stale/cancelled/invalid results are not returned; providers themselves must implement correct cancellation and transaction boundaries. Host report errors without echoing arbitrary sensitive input.

### Bounds and conservative schema subset
32 documents, 16 agent sessions, 64 tools/document, 256 total tools, 64 pending request/approval records, 16 executing calls. Exact allowlist maximum 16 origins. Request expires in 30 seconds; provider execution expires in 60 seconds. Host monotonic clock cannot go backwards. Value/schema max 32 KiB serialized, 12 nesting levels, 1024 nodes, 128 members, 8192 UTF-8 bytes/string; property name/key max 128 bytes; integer numbers outside the interoperable JS safe range are rejected.

Supported explicit object/array/string/integer/number/boolean/null types, properties, required, boolean additionalProperties (default true), nested items, min/max Items, Properties, Length, numeric minimum/maximum, enum and non-executing documentation keywords. Unsupported types, unresolved references, external references, regex, union/combinator schemas, formats and other assertions fail **closed**; no remote schema retrieval. This is not a full JSON Schema validator; the wire parser also must enforce framing size and reject unexpected/duplicate control fields. Native values cannot smuggle function objects, Blob or Date; the future WebIDL/structured-clone layer will require separate conformance work.

## Actual local fixture

fixtures::FixtureStore installs read_note and replace_note on a truly approved local fixture document. Both use the same schema and approval lifecycle. FixtureStore::run retrieves the exact stored pending execution rather than caller's mutable copy; changing a returned Execution copy does not change the authorized input. The mutable in-memory note changes only following a successful validated completion. No disk, network, browser-page script execution, actual accounts, or auth credentials. Host calls prune after navigation to free retired fixture state.

## Reproduce

From repository root:

```powershell
cargo test --manifest-path webmcp/Cargo.toml
cargo clippy --manifest-path webmcp/Cargo.toml --all-targets -- -D warnings
```

Focused tests cover secure origin canonicalization (including default ports and IDNA), rejected opaque/unsafe origins, nested schema and unsupported keywords, duplicate names, stale snapshots, two-sided frame opt-ins, ancestor composition, exact user authorization, denial/replay, wrong providers, invalid output, expiration and cancellation, and local fixture read/write with attempted payload substitution. No live website WebMCP execution is claimed.
