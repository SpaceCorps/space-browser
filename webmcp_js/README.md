# Actual retained JavaScript provider bridge (approved local fixtures)

This is the first **real JS callback dispatch** vertical built on Space Browser's existing QuickJS realm and existing document-scoped WebMCP registry. A local fixture declares metadata and an actual JS function. The registry validates and discovers it; an independently trusted host operator approves an exact invocation; the real retained function executes in its owning realm, reads projected DOM or modifies in-memory fixture state, and returns validated tainted JSON. It is not a fake tool catalog, callback source re-evaluation, or a duplicate JS engine.

The fixture binding is deliberately named spaceBrowserFixture, NOT the evolving document.modelContext/window.toolManager standard API. It does not implement WebIDL, DOM mutation, Promise jobs, AbortSignal, web navigation, real website registration, a renderer process sandbox, or arbitrary remote script execution. No external I/O, network, file, auth, sensitive data or other privileged JS host API is installed. No claim of live WebMCP standards compliance.

## Demonstration

From the repository root run:

    cargo run --manifest-path webmcp_js/Cargo.toml --example local_fixture

The bundled local HTML and actual JavaScript fixture are in fixtures/. The CLI shows canonical origin, exact tool and input and separately labels page metadata untrusted. Type APPROVE to authorize this single in-memory action; anything else declines. The approval expires after 30 seconds. This is a trusted **local operator demonstration**, not a remotely callable approval endpoint or a production consent UI.

The reviewed fixture uses this local-only binding:

    const receipt = spaceBrowserFixture.registerTool(
      {
        name: "advance-counter",
        description: "Increment local counter",
        inputSchema: {type:"object",properties:{delta:{type:"integer"}},required:["delta"],additionalProperties:false},
        outputSchema: {type:"integer"}
      },
      ({delta}) => { counter += delta; return counter; }
    );
    spaceBrowserFixture.unregisterTool(receipt);

The JavaScript number returned by registerTool is an unregistration receipt local to that binding, not a native provider ID, tool handle, execution token or permission. Same-name registration rejects atomically and releases the temporary retained callable. Old receipts cannot remove newly registered tools. Metadata may carry ordinary read-only/untrusted/confirmation annotations; none grants authority. Unsupported schema/metadata/exposure keys reject. Cross-origin tool exposure is handled by the real registry, not by this local-only adapter.

## Trusted host integration

- One Registry for the current host session, shared using Rc<RefCell<Registry>> on its serialized document/realm control thread. One actual Realm created by the existing js_runtime. FixtureBinding::install takes that existing realm and existing DocumentHandle; it reconstructs the exact expected DocumentKey from registry frame, navigation generation and approved local origin. Wrong realm, web/opaque origin, poisoned or cancelled realm refuses installation. Never call this with downloaded/hostile page code or expose this binding to an unapproved realm. Explicitly reviewed local fixtures only.
- FixtureBinding::evaluate_fixture is the trusted host test/provider-loading route, not an MCP/API handler. It evaluates real JS using existing realm quotas. Each registration retains the original Function through CallbackRegistrar in its owning realm and calls register_guarded on the authoritative registry. No page-provided provider ID, receipt authority, approvals, raw context or source replay. A rejected registration removes the retained callable. Failed JS turns retire the entire owning document and its discovered tools, including registrations occurring earlier in that turn.
- Agent discovery, prepare, approval and begin use the existing registry. UI fetches canonical stored request; actual independent user approval is required even if page claims read-only. JS has only register/unregister functions. FixtureBinding::dispatch accepts the trusted immutable Execution from Registry::begin. It checks exact document, tool and provider mapping, then obtains Registry::claim_dispatch. The claim is single-use, still pending, deadline checked, current exposure checked. It prevents executing after cancellation/navigation/revocation or duplicate worker dispatch even if a stale Execution clone remains. Guarded completion/rejection requires the claim.
- Dispatch releases registry/state borrows before invoking the retained function; JS can register/unregister same-document tools while executing, without reentrant RefCell borrow. Actual remaining registry deadline is capped by the realm's existing bounded invocation API. Host monotonic timestamp plus measured wall elapsed time is used for result receipt. A self-unregistered callback's late result drops; cancellation cannot undo already completed local side effects. Invalid output fails schema validation and is not retried. Undefined is rejected, not silently mapped to null. Exceptions and timeouts are typed failures, never arbitrary page exception text; poisoned realms retire their document.
- On actual document teardown, use retire_realm, or the real Registry::navigate/close and drop the stale realm. Explicit detach unlinks exact retained callbacks and unregisters only this bridge's tools. reconcile prunes callback identities removed externally. Cancellation notices from JS unregistration/retirement are returned/drainable, bounded by 256 plus one maximum registry pending batch; no asynchronous task execution exists in this fixture. Host drains notices after each turn. The provider lifetime guard retires before attempting registry cleanup, so dropped bridges cannot expose or invoke tools even if registry is temporarily borrowed. Real navigation/close still reclaims all registry records and emits cancellation IDs.
- The future separate renderer worker must retain actual callback identities and realm inside its process while Registry and reviewed consent remain in trusted broker. Only structured typed registered metadata, opaque host-correlated callback IDs, and exact approved invocations may cross IPC. No automatic remote injection or trust based on annotations.

## Validation

    cargo test --manifest-path webmcp/Cargo.toml
    cargo test --manifest-path webmcp_js/Cargo.toml
    cargo clippy --manifest-path webmcp_js/Cargo.toml --all-targets -- -D warnings

Coverage: actual retained closure after global reassignment, DOM projection, explicit denial, valid exact invocation and cancellation/replay, duplicate/schema rollback, malformed output, self-unregister and new receipt, wrong realm and same-origin navigation, registration-turn exception, callback throw/timeout, guarded Drop even while registry is borrowed, explicit detach and web-origin refusal. The authoritative registry has extra claim/liveness/guarded completion tests independently of JS.
