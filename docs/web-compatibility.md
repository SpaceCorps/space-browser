# Web compatibility: measured static-engine baseline

Initial baseline: source commit `87d3a2d50778bae1bebd1140758f0aab30daef65` (Android HTTPS preview merged), 19/29 passing original cases before later increments. The current 33-case matrix includes responsive media-query, parser recovery, bounded custom-property, basic flex, element sibling-selector, explicit grid and scoped absolute-positioning increments described below. The last exact merged-source static gate still reports 32 pass / 1 known gap; this is not a web-wide compatibility percentage. This is an engineering coverage matrix, not a percent of websites that work. No website corpus, pixel-level comparison, complete browser performance, or general WPT pass rate has been measured.

## Reproducible tests

Run:

    cargo test --locked --offline --test conformance -- --nocapture

The original small HTML/CSS cases in `tests/conformance.rs` run **actual** scalar HTML parse, seven-byte chunked automatic parse (require identical DOM), author CSS computation with explicit viewport context, and CPU layout/display-list construction at 360×640 CSS px. Bounds: source 4 KiB, DOM 256 nodes/depth 32/payload 16 KiB, CSS 4 KiB/250k matching work/256 styles, layout 512 draws/64 KiB retained/8,192 px extent. No external files, script, network, reference fonts, or mutable profile. Geometry assertions use deterministic core text measurement, not Android or desktop pixel rendering.

33 conformance cases after responsive media, parser recovery, bounded custom-variable, basic flex, element sibling-selector and explicit grid increments (one local test run, not a benchmark):

| Host-independent capability | Pass | Exact known gaps |
|---|---:|---|
| HTML tree, character references, attributes | 14 | 1: formatting reconstruction/adoption agency |
| CSS author cascade/selectors | 9 | 0 in this narrow fixture set |
| Layout geometry | 7 | 0 in this narrow fixture set |
| Nonexecuting script/style source suppression | 2 | 0 |
| Total | 32 | 1 |

Each expected gap includes its exact observed value (e.g. formatting reconstruction fails; grid children stack; unsupported selector returns default black). It is not ignored or marked conformant. An error, panic, changed output, previously working feature failure, or unexpectedly fixed gap fails CI; when implementation improves, independently verify standard behavior and promote the case to pass in the same fix. Do not change expected standards behavior to match engine output. This tiny set deliberately chooses gaps as well as successes; numbers cannot extrapolate to website market share.

## What the actual browser supports today

The following combines the above **measured** tests with scope from source and existing documented platform tests. "Not measured here" is not a pass and absence is not a defect if explicitly outside the preview scope.

| Area | Measured / implemented | Remaining for ordinary websites |
|---|---|---|
| HTML | Above; streaming UTF-8 compact arena, all WHATWG named entities, ordinary raw-text/RCDATA, conservative recovery, implied structure | Full insertion modes, foreign SVG/MathML namespaces/integration, templates, forms, fragment parser, encodings, quirks; differential tree corpus |
| CSS | Above; basic type/class/ID/attribute/child/descendant/sibling and structural child selectors, important, inline, inherit/source order; indexed bounded cascade | Full selector semantics, full CSS variable substitution and computed values (whole var() longhand and :root now supported), complete viewport-dependent grammar (explicit actual mobile and desktop viewport context, bounded width/height comparisons and literal min/max/clamp are implemented), feature/container queries, author sheets/imports, cascade layers, units/shorthand accuracy |
| Layout and paint | Above; normal flow, wrapping, dimensions, margins/padding, basic backgrounds/borders, bounded flex-row wrapping and grid, scoped absolute boxes, authored aspect-ratio and fitted images, bounded rounded solid fills and gradient text; Android two-axis pan and desktop responsive reflow have actual native tests | Complete flex sizing/wrap, Grid, table and inline-block, margin collapse, positioning/sticky/fixed/stacking, floats, overflow/scroll/clip, full line breaking/bidi, scalable compositing; visual reftests |
| Resources | Windows native static lane has bounded same-origin CSS and selected raster decoders; Android static HTTPS uses a bounded same-origin linked CSS lane (at most two sheets, 64 KiB each), restricted visible raster candidates and isolated decoding with actual native image paint | Complete resource policy and stylesheet order/imports, cache semantics, srcset/picture, SVG, font loading, media; no general cross-origin or hidden-resource fetch claim |
| DOM + JS | Existing bounded QuickJS local trusted-fixture realm, retained callback machinery, separate WebMCP approval registry; actual opt-in native local process fixture Count 0 → 1 → 2 and stale-input termination; no ordinary website JS | Mutable standards DOM, Web IDL and event-loop semantics, async microtasks/tasks, events, navigation/history, fetch, workers, timers, storage, forms; no remote JS before isolation |
| Security | Android public HTTPS only, TLS hostname verification, DNS/IP/redirect bounds and no cookies/private LAN; Windows restricted static navigation; separate renderer process pilot | Actual hostile-site OS isolation (synthetic Linux capability-denial and request-mediation probes are not integrated renderer containment), origin/partition/security principals, full CSP/CORS, permissions, credential/cookie lifecycle, safe downloads/process limits; no logins or sensitive use in this preview |
| Extensions | Isolated local trusted MV3 fixture registry, per-extension realms and limited runtime/storage bridge | Actual extension browser APIs, permission checks/origin isolation, service-worker lifecycle, remote content scripts not enabled; no general Chromium extension compatibility claim |
| Accessibility | Separate native local accessibility foundation, Android visible-link activation and explicit local MCP bounded semantic-tree inspection; no remote automation or new action authority | Accessible names/roles, focus/keyboard, screen-reader trees, semantics/forms, live regions; dedicated real host tests |
| Web APIs | Not measured by this harness | Fetch/URL/DOM, storage, events, forms, workers, WebSocket, Canvas/WebGL, clipboard/files, media; explicit feature and security tests |

## Merged source versus published binaries (2027-01-02)

This describes verified source and ordinary hosted test evidence, not new release availability. The public release inventory checked on this date contains Windows v0.1.0 and v0.1.1 only; no official Android APK is listed. See [release availability and signing gates](RELEASING.md). Later source work is not automatically part of those binaries.

- [Merged source 79aa4ec5](https://github.com/SpaceCorps/space-browser/tree/79aa4ec5ca95d66971a023c674c54a41e4ae419d) includes bounded inherited ASCII text transformation. Actual [static gate](https://github.com/SpaceCorps/space-browser/actions/runs/53293266192) passed 32 of 33 target fixtures with the one known parser gap, and the actual [Android gate](https://github.com/SpaceCorps/space-browser/actions/runs/53293266211) passed 24 mobile Rust tests, strict lint, both ABI builds, isolated decoding denial/stale/death/recovery, legacy fitted and v7 rounded Canvas pixel assertions, native public HTTPS/linked CSS, touch, history, blocked URL and uninstall smoke. This is a scoped static engine and test-only emulator build, not a released company-signed APK or proof of arbitrary website security.
- The [actual desktop native gate](https://github.com/SpaceCorps/space-browser/actions/runs/53285495972) covers native paint including asymmetric fractional clipped rounded fill pixels against a pixel reference, strict lint and local trusted interactive fixture. The separate retained-image fit and viewport reflow paths have native tests. No complete CSS backgrounds, layout or pixel parity with Chromium is claimed.
- The synthetic local/trusted JS, Linux denial probe, same-origin mediation and explicit local semantic-tree surfaces remain separate bounded foundations. No visited-site JavaScript, ordinary login/credentials, general web automation, full extension compatibility or integrated hostile-site sandbox is enabled.

## Standards and test expansion

- [WHATWG HTML parsing](https://html.spec.whatwg.org/multipage/parsing.html): insertion modes, active formatting reconstruction and foster parenting; [CSS Cascade](https://www.w3.org/TR/css-cascade-3/), [Selectors](https://www.w3.org/TR/selectors-4/), [Media Queries](https://www.w3.org/TR/mediaqueries-4/), [Custom Properties](https://www.w3.org/TR/css-variables-1/), [Flexbox](https://www.w3.org/TR/css-flexbox-1/), [Grid](https://www.w3.org/TR/css-grid-1/), [Positioning](https://www.w3.org/TR/css-position-3/).
- Official [Web Platform Tests](https://web-platform-tests.org/) and [test types](https://web-platform-tests.org/writing-tests/): JavaScript assertion tests require a real document/testharness environment; reftests compare finished rendering against standards-independent reference rendering; crashtests are distinct from conformance. The current native suite is original narrow component testing, not WPT or a substitute.
- Next: pin a reviewed WPT/html5lib commit, select small tree/tokenizer cases and copy only permitted fixtures with exact upstream license/provenance; build a reference-format adapter, run bounded corpus without JS. Then add CSS geometry/pixel reftests rendered on the same host/font/device with deterministic reference. Stage script WPT only after secure ordinary page execution, correct DOM binding and controlled event loop. Track unsupported explicitly (not skipped silently); publish test IDs, status, engine revision, host, and scope.

## Practical roadmap and component choices

1. **Static compatibility first.** Prioritize valid omitted markup, tables and HTML parser recovery, CSS media queries and variables, actual flex/grid/positioning, text/font consistency, resource loading, responsive pages. Every feature must reduce a known corpus gap and preserve existing security bounds. Add tiny fixtures from reported breakage, not proprietary website source.
2. **Compare mature Rust building blocks in an isolated branch before writing another complete implementation.**
   - [html5ever](https://github.com/servo/html5ever) is the Rust WHATWG-oriented parser and tree-builder with TreeSink integration. Candidate: bounded custom arena sink, namespace/context support, input/node/depth limits, compare identical corpus, peak memory and latency; a parser alone cannot supply browser DOM or Web APIs.
   - [rust-cssparser](https://github.com/servo/rust-cssparser) covers CSS tokenization/component values, not the complete cascade/computed values/layout. Candidate: compare current parser plus styles with its syntax handling, review license/transitive costs.
   - [Taffy](https://docs.rs/taffy/latest/taffy/) implements block/flex/grid calculation as a Rust layout library. Evaluate with the same geometry fixture and existing text measurer, but it does not supply CSS parsing, browser formatting contexts, full inline layout/positioning/paint or DOM. Do not present a UI layout engine as full web compliance.
   - [Servo embedding](https://book.servo.org/embedding/overview.html) has genuine Rust web-engine embedding, including [Android ServoView architecture](https://book.servo.org/design-documentation/android.html). This is the strongest candidate for broad standards coverage without OS WebView, not a promise of Chromium parity or a tiny dependency. Evaluate current pinned source, actual WPT results and platform restrictions, build size, licenses, accessibility, engine security, JS/DOM boundary, crash isolation, memory, cold/warm navigation on both Windows and Android. Servo uses a full engine stack rather than only pure Rust components; distinguish Rust-first from a strict all-Rust requirement. Do not adopt or build a large engine during this small test PR.
3. **Dynamic compatibility is a separate secure milestone.** Existing bounded QuickJS execution is useful for trusted scripts. Embedding an ECMAScript engine does not implement browser API semantics. Design explicit typed realm/origin/navigation identities, OS containment, bounded resource broker and event-loop cancel/teardown before remote scripts. Compare actual standards APIs with a trusted fixture harness; remote JS and credentials remain fail closed until those gates.
4. **Measure product compatibility and performance separately.** Pin original pages representing docs/news/forms/shop/dashboard and a larger approved public corpus with privacy-preserving captures when legally permitted, independently test same-device reference Chrome/Firefox/Servo. Track load/render correctness, navigation ability, critical interactions, memory RSS/peak, time-to-paint and crashes. Report feature parity context; a static reader that omits JS/images must not be presented as faster than a full browser. Release only capabilities that passed actual host integration and security tests, not just core fixtures.

## Parser increment after initial baseline

The original 29-case baseline used an outdated legacy select insertion-mode assumption. The current [WHATWG in-body rules](https://html.spec.whatwg.org/multipage/parsing.html#parsing-main-inbody) preserve customizable select content; the old div-removal expected gap was a standards-reference error, corrected to assert that the div is a direct child of select. This is not an implementation-driven improvement.

Actual parser code now fixes the previously measured table foster-parent case and adds four passing cases for nested select, input closing select, separator ending option/optgroup, and stray table-cell rejection. Adoption agency remains a known gap. Full parser details and limitations: [parser design](parser.md). Scoped original source measurement on the parser branch based on 0df39a29: **25 pass / 8 known gaps of 33; no unexpected results**, plus 17 focused HTML regression tests, including malformed byte tests, every network split in the foster fixture, alternative text batching, nested tables and hard DOM limits. The merged media-query feature adds one further measured pass: the combined branch is **26 pass / 7 known gaps of 33** after checking the exact combined source. No general table layout or form support is implied.

The bounded custom-property increment then promotes the original variable case after actual cascade/paint verification: **27 pass / 6 known gaps of 33**. Additional direct tests exercise case-sensitive inheritance, same-element cycles, nested fallback, invalid computed values, malformed parse-time rejection, actual display-list paint and cache isolation. Whole-value longhand var() substitution is a scoped subset, not complete CSS Variables conformance.

## Flex layout increment

The former row geometry gap now passes using actual DOM/CSS and display commands; no fixture-specific branch. Local measurement on the flex branch based on a5e89846, before the CSS variables merge: **27 pass / 6 known gaps of 33; no unexpected results**. After combining with merged variable support: **28 pass / 5 known gaps of 33**. Nine separate real-layout tests exercise explicit and simple measured item widths, row/column gap/alignment/stretch, box boundaries, nested layout, mobile text and exact painted link hits, unsupported-feature fallback and output limits. Only the implemented single-line subset is claimed: [layout design](layout.md#bounded-single-line-flex-subset).

The element sibling-selector increment promotes the existing adjacent-sibling and first-child cases after actual cascade/paint verification: **30 pass / 3 known gaps of 33**. Direct tests also cover subsequent siblings, last/only-child, comments/text, foster-parented element order, complex backtracking, cache isolation, unchanged restricted trusted query syntax and work bounds. This small set is not full Selectors conformance.

The explicit grid-column increment promotes the existing fixed 1fr/1fr same-row case after actual layout verification: **31 pass / 2 known gaps of 33**. Direct tests cover pixel/percent/fraction tracks, gaps, fixed repeat/minmax zero, responsive media and custom property columns, natural row stretching, measured card links and nested flex, normal-flow fallback, malformed declaration preservation and extent limits. Still not full CSS Grid or general website conformance.

The bounded media-query parser also accepts single Media Queries Level 4 width/height comparisons with `<`, `<=`, `=`, `>=`, and `>` in feature-first or value-first form, using an explicit CSS-pixel viewport, literal px values, and the existing conjunction limit. This targets real modern responsive syntax such as `(width<=900px)` and `(width>=981px) and (width<=1180px)`. It intentionally does not implement chained ranges, comma/or/not, range functions or other units/features. Unknown or malformed clauses remain fail-closed, and there is no implicit viewport for older APIs. The style pass caches only exact class attribute slots for its current immutable DOM (at most four bytes per node and a fixed one-million-node cap; otherwise use the original scan), retaining no document-specific index in the parsed-sheet cache. All class token membership remains exact and bounded. Actual mobile navigation paint changes are covered by original linked-stylesheet fixtures; this does not establish full responsive fidelity.

The static layout now honors closed HTML `<details>` disclosure content: only the first direct summary is painted, or a basic default label if absent. HTML boolean `open` uses attribute presence, and open details continue to paint their children. Closed descendants cannot create hidden paint or link targets; bounded sibling scans count against layout visits, and complex closed flex/grid/auto-intrinsic formatting falls back to normal flow. Interactive summary toggling, full UA marker behavior, and complete open-details generated-summary styling are not implemented.


### Scoped direct absolute boxes

The static layout now supports direct absolute children of a positioned block (padding-box containing rect), and direct static body children against the initial viewport, with nonnegative supported lengths and explicit size or opposing insets. Deferred boxes no longer affect normal block/flex/grid flow. Local isolated stacking sorts supported z-index layers stably, negative layers behind normal child paint; hit testing follows the resulting real paint order. Bounded positioned-box count, visit budget, global extent and translated paint work prevent unbounded processing. This is not complete positioning: indirect containing blocks, relative offsets, fixed/sticky, shrink-to-fit, nonzero margins, full stacking contexts, later grid/flex stretch reflow, transforms, negative coordinates and partially clipped paint are not implemented. Unsupported absolute/fixed, sticky and nonzero relative positioning fallbacks and later stretch are explicitly counted, and Android reports the positioning fallback; unsupported partial clipping against the containing rect or the positioned box’s own padding rect fails rather than claiming clipped paint. Canvas remains nonexecuting; no decorative canvas, gradient, or network image content is invented.


### Scoped atomic inline text boxes

Actual single-line inline-block and inline-flex text boxes now reserve bounded margin,
padding, border, intrinsic or explicit content dimensions and wrap as one atom
alongside surrounding text. Solid author background/borders paint beneath the
actual text and share its real link ancestry/hit target. Simple row alignment,
normal/nowrap whitespace and supported min/max dimensions are respected; complex
children, narrow internal text wrap, full baseline/bidi alignment and flex
sizing remain outside the subset. A trailing explicitly aria-hidden, small
structural SVG with a bounded authored width/height can reserve **blank**
decorative geometry, but no path pixels are fabricated. Complex/unsupported
inline boxes and omitted decorative paint count as partial layout, and Android
reports that fallback. Tests exercise actual text, fill, link hit, normal/nowrap
row geometry and malformed/complex content, without network, JS or image loading.


The color-only background shorthand subset also recognizes a syntactically
valid one- or two-component position-only declaration (including `0 0`),
which resets the modeled color to transparent because no color is specified.
Invalid axis combinations and unsupported mixed/image/multilayer syntax
retain the prior valid color rather than inventing a background. This restores
actual transparent secondary inline-button paint and foreground contrast;
it does not implement background positioning, images, or gradients.

### Authored static image geometry (no resource fetching)

Rendered image placeholders use bounded authored width/height ratios and a
small positive numeric CSS `aspect-ratio` subset (literal one number or
`number / number`, finite and bounded). A definite CSS width and a clamped
width via supported min/max-width derive auto height from the preferred
ratio, while a definite height can derive auto width. Two explicit dimensions
remain explicit. This corrects tall/stretched placeholder geometry before
any image bytes are fetched. Zero or hidden geometry produces no placeholder;
derived extents outside the existing layout bound fail closed. Complete CSS
replaced-element sizing (including auto+ratio, containing-block percentage
height, height constraints, object-fit/crop, padding/borders and actual
decoded intrinsic sizing) is not implied. No URL fetch, SVG rendering or
decoded raster pixels are enabled by this increment.

### Bounded linear-gradient text paint

The supported author subset is a literal linear gradient with a finite
bounded degree angle, 2–8 explicit monotonic percentage stops and literal
hex colors, together with background-clip:text (including its legacy
vendor alias) and transparent foreground. The actual paint lane initially
requires opaque stops and an ordinary direct-text inline owner with no
unmodeled position/box/nested geometry. The modeled solid/gradient/position
background shorthand resets color, image and clip consistently. Unsupported
multi-layer images, URLs, other gradient syntax or alpha interpolation are
not activated.

The native Rust display list retains actual text fragments, groups only
bounded proven contiguous single-line final geometry and computes the
angle's support-corner line. A collapsed leading blank still advances flow
without becoming part of the glyph box. At most 128 groups/256 gradient
commands are considered; retained output metadata counts against the
layout limit. Ambiguous wrapped/nested/alpha-stop/over-budget gradients
retain transparent fallback with an explicit unsupported count, never a
guessed solid color. SVG emits real user-space gradient glyphs; native CPU
paint samples the projected ramp through actual shaped glyph coverage; the
Android v4 packet strictly validates finite endpoints and typed opaque stops
before creating its real Canvas gradient shader, resetting shader state after
each draw. Existing link/semantic text and isolated raster resource authority
remain separate. This does not claim complete CSS background, color-space,
bidi or multiline inline-decoration behavior.
