# Local AI control pilot

Run from this repository root (operator grants access only to the named local files):

```powershell
cargo run --manifest-path agent_control/Cargo.toml --locked -- --page pilot=fixtures/layout-pilot.html --start pilot --viewport 640x360 --allow-scroll --allow-viewport
```

This executable reads one JSON-RPC request per stdin line and writes one response per stdout line. The launching operator chooses approved document files and optional mutation scopes. Nothing listens on a network port. No raw file paths, URLs, input field values, cookie storage, scripts, browser profile data or arbitrary filesystem access are exposed through this protocol. The operator must choose only pages the recipient/agent may inspect: visible content can itself be private or deceptive, and selector matching can reveal IDs/classes from approved pages. This local process boundary is not remote authentication.

Example modern MCP discovery request:

```json
{"jsonrpc":"2.0","id":1,"method":"server/discover"}
```

Then use `tools/list` or `tools/call` with per-request metadata. `browser.session` provides the actual server-generated session/origin/generation/view revision. Use the whole returned context unchanged for each operation. Each authorized state transition stamps a fresh context. Old document/viewport contexts are rejected. The following request discovers the current handle:

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},"name":"browser.session","arguments":{}}}
```

The executable also supports the 2025-11-25 `initialize`/`notifications/initialized` handshake, tools/list, tools/call, and ping. This is a deliberately bounded MCP tools subset, not a fully featured MCP client/server, CDP endpoint or Chromium replacement. See [MCP 2026-07-28 versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning), [stdio binding](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports), and [MCP tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools).

| Tool | Actual behavior |
|---|---|
| `browser.session` | Lists allowed page IDs and enabled scopes, never paths. |
| `browser.viewport` | Real viewport geometry, page size, scroll, DOM and display-list measurements. |
| `browser.dom_tree` | Paged arena node IDs, link topology and element tags. Omits attributes, source text and raw scripts. |
| `browser.query_selector` | Reuses the actual cascade selector matcher. Basic ASCII type/id/class/child/descendant/group selectors only; no attributes, pseudo classes, escapes or unrestricted selector probing. |
| `browser.visible_text` | Paged painted text runs and geometry in current viewport. This is clipped display-list text, not OCR; partly clipped runs may include text beyond the edge. |
| `browser.semantic_tree` | Requires explicit `--allow-semantic-tree`; paged roles, bounded names, semantic state and actual clipped paint bounds. Read-only, names are untrusted document data. |
| `browser.semantic_node` | Same explicit opt-in and current-view semantic cache; exact DOM ID returns one identical semantic row or null. No new fields or activation authority. |
| `browser.display_list` | Bounded visible fill/text/image-placeholder geometry. |
| `browser.hit_test` | Topmost painted item at viewport coordinate, not dispatch of a click. |
| `browser.svg_preview` | Escaped SVG preview only, not a raster screenshot. |
| `browser.scroll` | Only with `--allow-scroll`; clamped actual scroll. |
| `browser.set_viewport` | Only with `--allow-viewport`; evaluates author screen media and supported responsive length expressions, then atomically commits actual style and layout at the requested CSS viewport. |
| `browser.navigate` | Only with `--allow-navigation`; switches to a preloaded approved page ID, not arbitrary URL/path. |
| `browser.activate_local_link` | Only with `--allow-navigation`; resolves an actual topmost paint hit to an ancestor anchor with an exact `local:PAGE_ID` target, then checks the approved page list and changes document generation. No generic click dispatch or remote navigation. |

Limits: max 8 approved pages, 2 MiB per file/8 MiB total, read once at startup; 40k DOM/draw nodes, parser/cascade/layout work/arena bounds, 2048×2048 viewport, 128 returned rows, capped text snippets, 256-byte selectors, 64 KiB input lines (oversized input drained/rejected), 512 KiB serialized response, 80 KiB SVG. Duplicate JSON object keys rejected, including nested duplicates. Malformed input does not terminate the process unless I/O fails. Tool errors do not fake a successful action. No requests are issued for notifications, so a tool call without request ID cannot mutate state.

The local session now applies actual viewport-dependent author CSS on initial render, navigation and authorized viewport changes. A per-current-document author-sheet cache retains at most two exact viewport/scope/source entries (2 MiB policy retention cap), never a final StyleTable from another view. Failed admission falls back to the original bounded reference cascade. A resize stages style and display together; a failed style/layout leaves the committed view, scroll, revision and semantic snapshot unchanged. An unchanged viewport is a no-op. On a changed viewport the host clamps scroll, increments the existing view revision and discards semantic snapshots. Navigation starts a fresh document cache; no network, resource fetch or GUI change.

## Semantic inspection (explicit operator opt-in)

Pass `--allow-semantic-tree` only when the agent may inspect semantic names from the approved local fixtures, including offscreen (not hidden) nodes. The tool is unavailable by default, and cannot enable itself through RPC. Call `browser.session`, then `browser.semantic_tree` with `context`, `offset: 0`, `limit: 1..128`; use returned `next` with the same exact context for later pages. The bounded native accessibility snapshot is built from the committed DOM, style and paint once per view (including bounded-policy refusal); scroll, viewport change, and navigation invalidate the cached snapshot. At most 4,096 semantic nodes, 256 bytes per name, 256 KiB aggregate names, and the existing accessibility work/depth/DOM caps. Limit failures return an error, not partial fabricated data. Fields include arena `id`/semantic `parent`, role, bounded name and truncation flag, semantic state, and union of real clipped paint bounds (or null). Names are untrusted document data, not instructions; there are no href, source, field value or arbitrary attribute exports. Hidden/inert/closed disclosure content and editable/password descendants are omitted by the existing conservative accessibility model. Offscreen names may have null bounds. `bounds_are_activation_authority:false`: neither role, semantic ID, state nor bounds grants permission or proves a clickable target. For a node already identified by the approved DOM/query or semantic tools, `browser.semantic_node` accepts the same exact current `context` and numeric DOM `id` (0–39,999). It scans at most the existing 4,096 cached semantic nodes and returns `row` with exactly the same redacted projection, or null for a hidden, omitted or nonexistent ID. No additional DOM fields or other page are consulted; bounds are still not activation authority. The tool is available only under the existing `--allow-semantic-tree` scope and cannot enable itself. Existing independently authorized local-link operation is unchanged. No remote page, new action, external listener or ARIA conformance claim.

## WebMCP and DevTools direction

[WebMCP's WebML CG specification](https://webmachinelearning.github.io/webmcp/) describes document-owned structured tools and lifecycle/origin checks; [Chrome's WebMCP guide](https://developer.chrome.com/docs/modern-web-guidance/guides/webmcp/webmcp) and [updates](https://developer.chrome.com/docs/ai/webmcp/updates) show browser/JS integration. Native trusted fixture tools are a separate layer. They must use actual origin/document registration, schema validation, host-mediated approval and stale-handle invalidation. The current agent transport does not claim JS `document.modelContext` or `navigator.modelContext` support, invoke a webpage's untrusted code, or expose approval APIs to the client. A native registry adapter will use immutable tool snapshots and trusted host approval, never accept client-supplied authorization.

[Chrome DevTools Protocol](https://chromedevtools.github.io/devtools-protocol/) distinguishes domains such as [DOM](https://chromedevtools.github.io/devtools-protocol/tot/DOM/), [Page](https://chromedevtools.github.io/devtools-protocol/tot/Page/) and [Input](https://chromedevtools.github.io/devtools-protocol/tot/Input/). This pilot has a real subset of the inspection/state concepts, not CDP wire compatibility. Native event dispatch, focus, editing, links, network navigation, accessibility, raster output and untrusted JS require real engine subsystems before exposing corresponding tools.

Verify the real executable using synthetic approved HTML fixtures:

```powershell
cargo test --manifest-path agent_control/Cargo.toml --locked
cargo clippy --manifest-path agent_control/Cargo.toml --locked --all-targets -- -D warnings
```

No network service, paid requests, browser-wide benchmark or externally hosted site was used in these tests.

## Native WebMCP fixture bridge

Add `--webmcp-fixture pilot` (the same pre-approved page identifier) to explicitly enable the genuine browser-local registry and fixture provider for that document. This is separate from webpage JavaScript support. The registry exposes `read_note` and `replace_note`, each with the actual declared input/output schema from `webmcp/`. The transport offers `webmcp.discover`, `webmcp.prepare` and `webmcp.status`. `prepare` calls the authoritative registry, rejects invalid schema input and only creates a pending approval. All calls, including a read-only hint, require trusted approval. Untrusted metadata, annotations and results are marked accordingly. A new document generation discards the old registry and all pending requests; fixture state belongs to that document and is reset on navigation. Request IDs are scoped by the browser's exact context, not transferable credentials.

The standalone stdio executable deliberately has **no approval or execution RPC and no native consent UI yet**. A request remains pending until it expires. An embedding trusted native host can use `Session::review_webmcp(context, request)` to get the canonical, untrusted-description-labelled `Review`, display origin/tool/exact input to the user, and only after explicit user consent call `Session::decide_webmcp(&review, approved)`. This consumes the real registry approval and executes the fixture once. The result is available through `webmcp.status`. A forged `approve` tool, mismatched request snapshot, different browser session, stale view/document context, repeated approval, expired request or denied operation cannot execute. The host must not wire `decide_webmcp` to an untrusted client or silently approve a request. The test suite verifies that a read before approved mutation returns original content, a trusted approved exact mutation changes that fixture, stale and denied requests cannot change it, and stdio can't approve. Sixteen pending/completed requests per active document, bounded registry schema, expiry and result retention prevent unbounded request accumulation. A trusted host does not need to start a second registry; later actual JS providers will coexist under the same authoritative document lifetime.
