# Streaming HTML parser vertical

This is a native Rust parsing foundation informed by the [WHATWG HTML parsing standard](https://html.spec.whatwg.org/multipage/parsing.html) and the [DOM tree model](https://dom.spec.whatwg.org/#concept-tree). It is **not a conforming browser HTML parser yet**, and must not be used as an HTML sanitizer or security boundary.

## Architecture

1. Receive UTF-8 bytes incrementally, preserving unfinished scalars across push calls. Strip an initial UTF-8 BOM, normalize CR/CRLF and replace malformed UTF-8 before tokenization. No complete source buffer is required.
2. Runtime-dispatched AVX2/scalar scanning locates input controls and ordinary data-state delimiters. CPU capability is resolved once per tokenizer; a short scalar prefix catches adjacent tags before entering the vectorized scan. Unaligned loads read complete 32-byte blocks only, with a portable tail; unsupported CPUs use the same scalar semantics. A fixed-size text accumulator emits UTF-8-safe chunks.
3. Stateful tokenizer emits owned start/end tags, ordered first-wins attributes, text, comments and doctype. Supports quoted/unquoted values, basic malformed markup recovery, raw text/RCDATA/plaintext, all 2,231 named character references (including legacy forms) from the pinned official [machine-readable table](https://html.spec.whatwg.org/entities.json), longest named-prefix matching and numeric reference replacement rules. Numeric digit accumulation is bounded even when the input contains arbitrarily many digits.
4. Tree construction consumes tokens immediately into an arena; no intermediate token list, recursive node objects, or per-node child Vec. Stable four-byte niche-encoded NodeId indices with compact optional parent/first child/last child/next sibling support O(1) append and iterative traversal. The rare doctype payload is boxed so it does not inflate every node. Adjacent text tokens coalesce. Implied html/head/body, a conservative subset of body/list/paragraph/table optional closures, initial preformatted linefeed handling and void elements are implemented.
5. The public parser rejects fatal resource limits, poisons that stream and returns no partially built Document. A successful document exposes read-only arena links, payload accounting and tokenization/tree-recovery statistics.

The parser is intentionally deterministic in scalar and automatic SIMD modes, independent of byte/network chunk boundaries. Parallelism belongs at document/tab/task boundaries for now: arbitrary parallel token cuts are not safe because HTML is stateful. This crate has no runtime dependencies.

## Default hard logical budgets

| Resource | Default |
| --- | ---: |
| Raw input | 32 MiB |
| Accumulated markup name/value and comment/doctype bytes | 256 KiB per token |
| Attribute occurrences per tag | 256 |
| UTF-8 text emission chunk | 16 KiB |
| Arena nodes | 500,000 |
| Open element depth | 512 |
| DOM decoded string payload | 64 MiB |

The UTF-8 carry retains at most three bytes between calls; all named-reference candidates are bounded by the official maximum name length. The DOM node count and string-payload limits are separate: allocator capacity, metadata, input buffers and runtime overhead also consume memory, so these numbers are **not** an operating-system RSS limit. Future untrusted renderer execution must impose process-level memory/CPU/time limits and cancellation too.

## Deliberate compatibility gaps

- UTF-8 only; no legacy encoding sniffing/reparse, no complete input preprocessing/control-character diagnostics, and NUL is conservatively replaced with U+FFFD.
- Simplified comment/doctype recovery; no complete quirks-mode table or full parse-error taxonomy.
- Ordinary raw text/RCDATA matching is supported, but not the complete script escaped/double-escaped tokenizer states or dynamic parser re-entry.
- HTML-only tree subset; no foreign namespaces, SVG/MathML integration, full adoption-agency algorithm (including furthest-block relocation), full table/form/template/frameset/noscript insertion modes, fragment-context parsing, or HTML DOM API compliance. The tokenizer currently derives raw text context from recognized tag names rather than full insertion-mode feedback.
- This HTML vertical does not itself evaluate CSS or render. The separate [author CSS subset](css.md) resolves style strings over the arena. There is no JavaScript/Wasm, networking, cookies, navigation, sandbox/security model, accessibility tree or GUI here. Executable-looking source is only inert text.

The scoped table recovery supports ordinary misnested elements before the nearest table, whole contiguous character runs (whitespace-only stays inside), row-group/cell context clearing, implied colgroups, and ignoring stray table structure outside a table. Foster insertion is not the full table insertion-mode machine; template handling, form element pointers, formatting reconstruction inside table/foster contexts, complex malformed table/caption/column-group cases and foreign namespaces remain unsupported. Table predecessor metadata is bounded by the open-element depth and insertion is constant-time in sibling count; pending text counts against the DOM payload limit. If a node was inserted before a table, a temporary 4-byte-per-node permutation canonicalizes the final arena to actual tree order before publishing IDs, with no second DOM allocation.

The current [HTML Standard parsing rules](https://html.spec.whatwg.org/multipage/parsing.html#parsing-main-inbody) support customizable select content in ordinary in-body processing, rather than the historical in-select mode. The parser now closes a select in scope on nested select/input starts and generates the appropriate implied option/optgroup end tags on option/optgroup/hr starts. Full form semantics, custom select UI, fragment parsing, and formatting reconstruction within select/control contexts remain unsupported.

### Scoped ordinary active formatting (phase A)

The parser tracks a bounded list of actual NodeIds for the ordinary formatting
elements b/big/code/em/font/i/s/small/strike/strong/tt/u. Eligible in-body text
and ordinary inline start tags reconstruct only the orphan suffix of the
list, using newly allocated ordinary child elements and the existing stack
and DOM limits. An ordinary formatting end tag with no furthest special block
can pop the actual open suffix/remove the matching active entry. Same-name,
equal allowed attribute sets use a maximum of three active entries, retaining
the original DOM nodes. Comments do not cause reconstruction. The adopted
scope intentionally handles the original conformance fixture
`<p><b><i>One</b><span id=x>Two</span></i></p>`, with the span expected under a
reconstructed i. It does not implement full adoption-agency behavior; the
separate furthest-block fixture remains a known gap. Test expectations are
not a measured pass count until the actual suite passes.

This lane requires an ordinary supported stack and accepts only class, id,
lang, dir and title attribute sets. Existing parsed nodes remain unchanged
when a context is unsupported. Incoming protected/unknown/raw/foreign/table,
anchor/nobr, form/control/resource and unmodeled attribute contexts clear
the active list before reconstruction. Repeated html/body attr merges also
clear it, and current ancestor protection is checked on admission and
orphan reconstruction. No node is detached or reparented; no foster-table
metadata or tokenizer mode is changed. Authored allowed attributes can be
copied on reconstruction just as ordinary HTML recovery does; no new
URL/form/event/resource authority is cloned. This is not a CSS visibility
or security policy, and is not an HTML sanitizer.

The private active list is limited to min(open-depth limit, 128) NodeIds.
The separate cumulative formatting work budget is min(64 × configured input
byte limit, 8 Mi work units), precharging conservative stack/list search maxima, actual name and
attribute lengths, complete bounded attribute-pair equality work, array
removal shifts and cloned payload. Metadata-length inspection is bounded by
the existing token/attribute limits; this is a conservative budget, not an
exact observed operation count. The ordinary no-active text path does not walk the stack or create
a second DOM buffer. Reconstruction checks the original node/depth/payload
limits before fallible allocations; errors poison the parser and expose no
partial document. All previously supported table/select/raw paths remain
outside this scoped reconstruction lane. Full furthest-block adoption,
foreign namespaces, and active formatting inside protected contexts need
a separately reviewed tree/authority design.

The next compatibility gate is a pinned upstream HTML tokenizer/tree corpus (e.g. html5lib/Web Platform Tests), plus differential tests against a conforming reference; record failures explicitly rather than calling this a complete web engine. Integrate with a standards-capable renderer only after the security/process architecture is settled.

## Running

```sh
cargo test --locked
cargo run --release --locked -- --parse fixtures/parser-pilot.html --chunk 7 --tree
cargo run --release --locked -- --parse fixtures/parser-pilot.html --scalar
cargo run --release --locked -- --benchmark --iterations 9 --sections 2000 --chunk 16384
```

The benchmark alternates full parse/DOM construction modes, warms each once, checks complete DOM equality before timing and reports median MiB/s. It does not measure rendering, JavaScript, network, startup UI or browser-process RSS. Use the existing full-browser benchmark plan for Strawberry comparison.
