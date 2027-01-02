# Native author CSS cascade vertical

The compact HTML DOM can now be styled directly in dependency-free Rust. This is a conservative author CSS subset informed by the primary [CSS Syntax Level 3](https://www.w3.org/TR/css-syntax-3/), [Selectors Level 4](https://www.w3.org/TR/selectors-4/), and [CSS Cascading and Inheritance Level 5](https://www.w3.org/TR/css-cascade-5/). It is **not a complete CSS engine, CSSOM, sanitizer or renderer**.

## Implemented pipeline

1. Bounded UTF-8 lexical scan of CSS identifiers, Unicode escapes, strings, hash/ID tokens, numeric/dimension/percentage tokens, whitespace, punctuation and comments. An initial BOM is accepted. Malformed strings and unfinished comments recover conservatively.
2. Qualified author rules with comma-separated selectors and declarations. Supported compound selectors include type, universal, ID, class and attribute presence/equality/includes/dash/prefix/suffix/substring, including explicit ASCII-insensitive/sensitive flags. HTML type/attribute names are matched ASCII-insensitively; default attribute values and class/ID remain case-sensitive. Descendant, child, adjacent sibling (+) and subsequent sibling (~) combinators match right-to-left with budgeted tree/sibling backtracking. Structural :root, :first-child, :last-child and :only-child are supported; bounded flat :not() accepts one compound of supported simple selectors (including these nonfunctional pseudos); non-element text/comment siblings do not count.
3. Index each selector once by its rightmost ID, class, type or universal key. An element only examines relevant key candidates, not every rule. Specificity is a lexicographic ID/class-or-attribute/type tuple. An invalid or unsupported selector invalidates its entire ordinary selector list; unsupported at-rules are skipped as complete blocks, never accidentally applied. Explicit screen viewport APIs evaluate a bounded subset of @media conditions; without a viewport, all @media blocks are skipped.
4. Author cascade ranks declaration importance, style-attribute (inline) attachment, specificity and source order, in that order. Embedded style elements are read in DOM order, skipping disabled, non-CSS type and unsupported media attributes (only empty/all/screen are modeled); explicitly supplied local CSS files follow in caller order, and inline styles are parsed per element. No stylesheet URL is fetched. Malformed/unsupported declarations do not overwrite previous supported values.
5. Inherited properties take the parent's resolved value; CSS-wide inherit, initial and unset are implemented, and currentcolor resolves for the supported color properties. Small deterministic HTML defaults cover block/list/table/hidden display, body/paragraph/heading/list spacing, heading sizes, link color, and preformatted whitespace. Author rules override them. The cascade also supplies basic emphasis and link decoration metadata; host paint support remains limited. These are pilot UA-like defaults, not a normative full UA stylesheet.
6. Final per-element style arrays contain interned value IDs, equal complete records share one style ID, element-to-style links are four bytes per DOM arena slot, and unreferenced declaration values plus rule/selector intermediates are discarded after computation.

The public output is **resolved author property strings**, not full standards-defined computed/used CSS values. Most units, font keywords and formatting context still require layout/font/paint conversion. Supported relative font sizes (em, percentage, larger/smaller) are resolved before inheritance rather than reapplied at each nested element. Rem retains the pilot 16px root approximation. For example width can be `50%` or `auto`, line-height can be `normal` or `1.5`, and font-size can be `medium` or `18px`. The output is useful as a render pipeline input without claiming a completed web platform.

## Supported property subset

Curated longhands cover display/visibility/opacity; basic color/background color; typography and text; width/height/min/max; margin/padding; per-side border width/style/color; box sizing, position and offsets; overflow; basic flex direction/wrap/alignment/gap and cursor. The `gap` property accepts one or two supported lengths/normal values (row then column); individual gap longhands remain unsupported. Conservative value checking supports common keywords, finite numeric/length/percentage values, common named/hex/simple rgb colors and font-family names. Simple 1–4-value margin/padding and border component shorthand, simple border/side width-style-color, simple color-only background, overflow expansion and common font size/line-height/family shorthands are supported atomically.

Not implemented: complete CSS Syntax token categories (e.g. specialized URL/bad-URL/function handling), full property grammars/color sets/unit conversion, full custom-property token substitution and variable shorthands, `calc()`, transforms, animations/transitions, gradients, images/fonts/resource fetching, pseudo-classes other than :root/:first-child/:last-child/:only-child and restricted :not(), pseudo-elements, namespaces, shadow DOM, CSS nesting, full @media grammar (ranges, query lists, device features, media attributes)/@supports/@import/@layer, multiple cascade origins/layers/scopes, revert/revert-layer, presentational hints beyond the pilot defaults, full HTML attribute case rules, CSSOM/mutation/invalidations or layout/paint. Unsupported rules/declarations are ignored; dangerous-looking or unsupported resource expressions never cause I/O. There is no JavaScript execution or browser security boundary.

## Resource limits

| Resource | Default |
|---|---:|
| Total parsed local/embedded/inline CSS input | 4 MiB |
| Tokens | 300,000 |
| Accumulated identifier/string/token bytes | 64 KiB |
| Qualified rules | 20,000 |
| Parsed selectors | 40,000 |
| Accepted/expanded declarations | 120,000 |
| Selector parts / simple selectors | 32 / 64 |
| Selector/cascade work units | 80,000,000 |
| Interned value payload | 4 MiB |
| Unique style records | 100,000 |

The existing HTML parser's DOM limits also apply. Selector recursion is limited to at most 64 parts; every candidate/ancestor/comparison/declaration operation is charged conservatively, including potentially expensive attribute substrings. Exceeding a fatal resource budget returns an error without a partial StyleTable. These limits are logical resource/work budgets, not a measured operating-system CPU or RSS cap.

## Native usage

```rust
use space_browser::{html, css::{self, Property}};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let doc = html::parse(b"<style>p { color:red }</style><p>Hello", html::Limits::default(), html::ScanMode::Auto)?;
    let styles = css::compute(&doc, &[], css::Limits::default())?;
    let p = doc.first_element("p").unwrap();
    assert_eq!(styles.get(p, Property::Color), Some("red"));
    Ok(())
}
```

```sh
cargo test --locked
cargo run --release --locked -- --style fixtures/css-pilot.html --css fixtures/css-pilot.css --chunk 7
cargo run --release --locked -- --style fixtures/css-pilot.html --node 12
cargo run --release --locked -- --style-benchmark --iterations 9 --sections 2000 --irrelevant 1000
```

The inspector prints actual DOM node IDs and style IDs; `--node ID` prints all supported resolved properties for an element. It rejects non-element/missing IDs. The style benchmark times CSS lexing, parsing, indexed matching, cascade and interned records over a prebuilt DOM. It records exact actual candidate attempts, the hypothetical naive element-selector Cartesian product, shared style-record storage and raw timing samples. Those structural metrics are not a measured unindexed implementation, total heap usage, RSS or a full-browser benchmark. See the [benchmark plan](benchmarks.md) for controlled full-browser comparisons.

### Explicit responsive screen queries

`compute_with_viewport` and `compute_linked_with_viewport` accept a validated positive CSS-pixel `MediaViewport`. The latter keeps embedded and already host-approved linked CSS in document order. Supported `@media` conditions: screen/all, exact/min/max width and height in px (including zero), portrait/landscape, and up to eight AND clauses. Nested matching media blocks cap at eight levels; nonmatching, malformed and unsupported conditions skip their entire blocks. No imports, remote evaluation, device probing or external fetch is introduced. Repeated token traversal is charged to the existing match-work budget. Android static native rendering and local MCP sessions supply their actual CSS viewport. Existing `AuthorSheetCache::compute` and `compute_linked` remain context-free; new `compute_with_options` / `compute_linked_with_options` carry exact `CacheOptions { limits, viewport: Option<MediaViewport>, cancel }`. Scope, limits, ordered raw sources and exact viewport (including `None`) all participate in cache identity. Cache hits restore the viewport for computed font math and charge original parse/work counters; bypasses use the exact same reference viewport and limits. LRU limits remain unchanged; no document-specific styles are shared. Desktop native viewport integration remains separate. Media attributes, complex range/query-list syntax and full browser CSS remain unsupported.

### Bounded custom properties and variable substitution

The author cascade now accepts ASCII dashed custom names (case-sensitive), including those set by `:root`, normal compound selectors and inline styles. Custom declarations use the same importance, specificity and source-order precedence as ordinary properties. Their computed values inherit; same-element cycles, including references in unused fallbacks, are invalid, and ordinary longhand winners with unavailable/invalid substitutions use inherited or initial values rather than reviving a losing declaration. Literal values and an entire `var(--name[, fallback])` longhand value are supported, including nested fallback references. The existing color-only `background` shorthand accepts one complete var() reference through the same color cascade; image/gradient/mixed shorthand values remain unsupported. Substitution is validated with existing longhand grammars before becoming a style. Embedded/mixed variable expressions are unsupported and conservatively invalid, and variable-dependent shorthand parsing, registrations, full token concatenation, non-ASCII custom names, CSSOM and dynamic restyling remain unimplemented.

Explicit implementation bounds: each custom/deferred value 4 KiB, 128 variable names per element, 128 references per parsed value, max nested resolution depth 16, 65,536 retained custom-map entries per computation plus existing source/token/value/work limits. Child nodes share an immutable computed-map index unless they have local custom winners. Parsed variable expressions are memoized only within one cascade; even the parsed-author cache recomputes document-specific custom environments each use. No resource fetch or script execution occurs. See [CSS Variables Level 1](https://www.w3.org/TR/css-variables-1/) for the target cycle, inheritance and invalid-value semantics.

### Bounded element sibling selectors

A parsed-author sheet triggers a temporary element sibling index only if it actually contains supported sibling combinators or structural child pseudo-classes. The index follows each parent's real child links (including the parser's fostered nodes), excluding non-elements. Two compact optional NodeId arrays (4 bytes per slot each) provide constant-time previous/next lookup; allocation is capped at one million DOM nodes and charged to the match-work budget. Subsequent-sibling and ancestor backtracking share the existing work budget and return a bounded error rather than a partial style table. Each cache hit rebuilds the index for the current document instead of sharing relationships across documents. The restricted trusted query API intentionally keeps its previous syntax allowlist; no new script execution, query permissions or network I/O.

### Explicit grid track subset

The cascade accepts bounded explicit pixel, percentage and fractional column tracks, fixed-count repeat() and minmax(0, fraction). Common unsupported but recognized track/placement settings remain specified so layout can choose readable normal flow, while malformed declarations are ignored. Grid row/column/area placement shorthands are metadata for fallback only; full CSS Grid track sizing, named lines, areas, implicit/explicit placement, order, alignment and shorthand behavior remain incomplete. No external resources are fetched.

### Bounded responsive comparison lengths

`min()`, `max()`, and `clamp()` accept a flat list of nonnegative literal lengths (px/em/rem/vw/vh/vmin/vmax/%; at most 8 operands, 256 bytes; clamp exactly 3). The parser rejects nested functions, `calc()`, unitless operands, unsupported dynamic viewport units such as `svh`, negative/nonfinite/malformed values, and incompatible percentage contexts. Math may be used in modeled length longhands and margin/padding/inset/border-width/gap shorthands with top-level whitespace splitting; whole-value custom-property substitution follows the existing restricted mechanism. It does not enable mixed-token var() or font shorthand math. CSS clamp uses `max(min,min(preferred,max))`, so an inverted minimum still wins. Existing root rem=16 approximation and integer layout rounding remain. Actual containing-axis basis and explicit viewport feed layout resolution; font math resolves once before inheritance when the actual CSS viewport is supplied, with the existing max 256px/known-parent bound. The no-viewport style cache ignores viewport-dependent font math declarations (and retains its previously supported fallback); it does not pretend an unknown viewport exists. Unsupported evaluated font math falls back to inherited size. Percentage-containing math cannot bypass the existing grid gap, inline icon or indefinite height guards. Every expression is bounded/nonrecursive; cascade math work is charged to existing limits. No transport or script behavior is changed.

### Bounded flat negation selectors

Author :not() accepts one compound with existing type/universal, ID, class, attribute and supported nonfunctional structural pseudos. It contributes exactly the argument specificity, does not index a negative key, inherits the existing shared simple-selector and match-work bounds, and charges boxed argument storage in the parsed-author cache. No nested functional pseudo, selector list, combinator, pseudo-element or unsupported argument is accepted inside :not(); the enclosing ordinary selector list remains invalid in that case. The trusted query API retains its previous ASCII allowlist; no query or resource authority changes. Parsed caches retain no document-specific matches or indexes.

The indexed cascade reuses only the exact positive rightmost tag, ID or class slot created from a selector's index key and reached by the corresponding live-element map lookup (including case-sensitive ID/class tokens). Unproved slots (including duplicate ID/class conditions), negative arguments and all ancestor/sibling checks use the ordinary matcher. Same-element flat negatives on a compound with a required left chain can be postponed until the left chain actually matches; every executed step and error remains budgeted. ID and inline-style candidate attributes share one first-exact-match traversal, preserving first occurrences, with actual visit and name comparison charges. These are bounded work reductions, not changed selector specificity, global budget increases or newly authorized query syntax.
