# Native normal-flow layout and display list

This is the first dependency-free CPU layout/paint vertical over the actual compact `html::Document`. It does not fetch URLs, decode images, execute scripts, shape real fonts, or create a desktop window. The display list and its SVG preview are test fixtures for geometry, resource bounds, and later native renderer integration, not a standards-complete browser engine.

## Pipeline and memory

1. Validate the existing arena links and reject over-budget node counts before layout. Visit in DOM order with a bounded recursion depth (default 128, hard maximum 256). Non-rendered elements are skipped without treating their content as executable.
2. Obtain CSS values through `layout::StyleSource` (`NodeId`, CSS longhand property name). Layout does not parse CSS rules or cascade selectors itself. `Unstyled` provides documented defaults for isolated geometry tests; the actual `css::StyleTable` implements this adapter directly using its existing `Property` and `get` API, without cloning style strings. Text inherits its enclosing element style.
3. Calculate deterministic integer CSS-pixel boxes. Block margins/padding/borders and content width (including min/max width, border-box sizing and simple auto horizontal margins) determine normal flow. Anonymous inline runs share line state; collapse ordinary CSS whitespace, wrap words, split an oversized word only at UTF-8 codepoint boundaries, respect basic `pre`/`pre-wrap`/`nowrap`, and align left/center/right. Text metrics are an explicit fixed-width approximation, not font measurement or Unicode shaping. Images create inert rectangles with optional escaped alt text, based on supported CSS/HTML dimensions; the image URL is not consumed.
4. Store commands in one `Vec<DrawCommand>` and visible text in one `String` arena, referenced by compact offsets. Adjacent runs sharing node/style/line merge, so each word does not require an allocation. `DisplayList::stats()` reports retained capacities of these two output arenas, not DOM memory, CSS memory, allocator overhead, temporary validation bits or system RSS. Output limits bound node count, depth, command count, copied text bytes, retained output bytes and page extents; failures return errors, not a partially successful painting.
5. Keep page-space coordinates, calculate page size separately from viewport size, clamp the scroll position, and yield intersecting translated commands and clip rectangles. The simple linear culling loop is deliberately a baseline. `hit_test` returns the topmost intersecting paint command in viewport coordinates, not a browser pointer event target. `write_svg` streams a silent local preview with escaped text and a viewport clip. No external resources or protected content are embedded. The geometry is deterministic; a viewer's installed fonts may affect how the placeholder text looks.

## Compatibility limits

The initial vertical supports a small, deliberately honest subset of normal-flow layout and the single-line flex subset described below. It uses integer pixel values and a bounded subset of `px`, `%`, `em`/`rem`, `vw`/`vh`/`vmin`/`vmax`, absolute font keywords and supported colors. Negative lengths are ignored. The real cascade resolves supported relative font sizes once before inheritance; arbitrary unresolved StyleSource values still fall back conservatively. Basic ordered and unordered marker text is laid out in normal flow (no full list-style/counter model). CSS height/min-height establish a minimum block size, percentage heights use the viewport basis, and content overflow remains visible. Border style presence affects geometry; painted borders are solid placeholders. Block margins do not collapse. Inline padding/borders, baseline alignment, floats, positioning, full inline-block, grid/table layout, full list-style/counters, writing modes, bidi, font fallback/shaping, image decode, scrolling input/browser event-target hit testing, GPU composition, fixed-position content, and animation are not yet implemented. Unsupported display containers fall back to ordinary block/inline flow; hidden content does not paint. No claim is made about complete browser performance or Strawberry Browser.

## Bounded single-line flex subset

Natural-height row wrapping is also supported as described below.

The actual author cascade now feeds a native flex path for block-level `display:flex` with `flex-direction:row` or `column`, natural-height row wrapping or single-line layout, one/two-value `gap`, and positive-free-space alignment (start/end/center, space-between/around/evenly). Direct in-flow elements are blockified and reuse the normal box implementation. Explicit CSS item widths (including supported percentages/box sizing) use the container content width; small single-text-fragment auto-width items use the same fixed-width or host font measurer as their final paint. Column auto width stretches by default; row auto-height boxes may stretch their background and border to the line height. Explicit heights retain this engine's existing minimum-height/visible-overflow behavior. Direct whitespace-only text does not create items. The measured tests assert actual box geometry, nested row/column positioning, follow-on normal flow, and link hit testing using a host measurer at a mobile viewport.

The path is a **subset**, not the complete [CSS Flexbox algorithm](https://www.w3.org/TR/css-flexbox-1/). There is no flexible-length negotiation (grow/shrink/basis or automatic min-content constraints), column wrapping, reverse directions, inline-flex formatting, order, align-self, baseline, auto margins, complete intrinsic sizing, reflow of stretched nested descendants, positioned/replaced flex items or complex anonymous text runs. Overflow retains readable content instead of creating negative offsets. Unsupported definite/minimum-height wrapping, reverse wrapping/directions, complex auto-size and other explicit unsupported cases fall back to ordinary layout before any child drawing is committed. A `gap` value accepts one length or two (row then column); per-line main-axis distribution and natural cross height use actual measured outer boxes. An oversized item remains alone on a line and visible. Auto-height row percentages resolve against the indefinite zero block axis; grid percentage gaps remain unsupported. Individual row-gap/column-gap longhands, align-content distribution in a definite-height wrapped container, and full intrinsic resolution are not implemented. Existing limitations (integer pixels, horizontal writing, no full CSS positioning/bidi) still apply.

Each container plans at most 1,024 direct children (4,096 live slots across nested flex containers); larger or more complex candidates use normal flow. Optional auto-width preflight is limited to 512 source bytes and a conservative font-count advance; host measurement remains under the existing global measured-byte budget. Every direct child, including ignored hidden/comment/whitespace nodes, is charged once against visit/depth limits on an accepted flex plan; fallback uses ordinary visit accounting. Children lay out exactly once, in source order; temporary paint metadata ranges are translated to final positions, so text/link hit-testing retains actual nodes and no duplicate display lists are created. Translation work is capped globally at 2,000,000 command moves and every moved rect is checked against the existing page extent. Exceeding hard output/geometry/work limits returns an error, never a partial paint list. Ordinary non-flex block flow remains unchanged.

Run the original actual-paint tests:

    cargo test --locked --offline --test flex_layout --test conformance -- --nocapture

## Run the native preview

```sh
cargo test --locked --all-targets
cargo run --locked --example paint_page -- fixtures/layout-pilot.html 640 360 0 > preview.svg
cargo run --locked --example paint_page -- fixtures/layout-pilot.html 640 360 220 > scrolled.svg
```

The example parses a bounded local file in streaming chunks, computes the actual author style table, then lays out the DOM. It prints independent parse/style/layout timings and logical style/retained display-list bytes/geometry to stderr; SVG is stdout. The fixture is original and deliberately includes text, an inert image placeholder, backgrounds, margins, borders, a hidden element and enough content to scroll. A debug fixture is a geometry/memory measurement, not a speed ranking against another browser. This foundation is serial and deterministic; parallel layout and a real compositor should be considered only after correctness and controlled profiles identify suitable independent work.

## Observed local fixture (2026-12-31)

Windows debug build, actual `paint_page` over `fixtures/layout-pilot.html` at 640x360; the machine had other development work running, so timings are examples only, not a controlled performance result:

| Scroll y | Page | DOM nodes / payload bytes | Style records / index / value payload bytes | Draw items / text bytes / retained output bytes | Parse / style / layout µs |
|---:|---|---|---|---|---|
| 0 | 640x615 | 51 / 1485 | 3080 / 204 / 174 | 34 / 555 / 3584 | 373 / 565 / 300 |
| 220 | 640x615 | 51 / 1485 | 3080 / 204 / 174 | 34 / 555 / 3584 | 429 / 572 / 335 |

Both SVGs parsed as valid XML: [viewport start](layout-preview.svg) and [scrolled viewport](layout-preview-scrolled.svg). The identical page geometry and display-list storage show scrolling changes the visible projection, not the underlying layout. These component byte counts are not interchangeable with peak process memory. No Strawberry Browser or full-browser speed comparison has been performed.

### Solid-color HTML canvas background

The native display list now paints a supported root solid background across the full viewport and scrollable page extent, or propagates the first HTML body background if the root is transparent. The propagated source does not repaint its background in its own box; other element backgrounds remain ordinary boxes, and a hidden root/body (display:none) does not supply canvas paint. This models the solid-color subset of [CSS Backgrounds Level 3 §2.11](https://www.w3.org/TR/css-backgrounds-3/#special-backgrounds), not background images, gradients, containment or full compositing semantics. A transparent canvas retains the host's default surface. It does not infer a dark theme or override author colors. Tests check actual display-list fill precedence, alpha composition, full scroll coverage, actual text/solid-background contrast and native Android paint packet colors.

### Explicit static grid columns

The native layout can place ordinary direct children in bounded row-major grid cells using at most 16 explicit columns (px, percentages, positive fr, fixed repeat(), minmax(0,fr)) and one/two-value nonpercentage gaps. The sparse auto-placement lane supports a positive integer column span using `grid-column:span N` or `grid-column:auto / span N` with the other line auto and N no greater than the explicit column count. Consecutive tracks and their internal gaps form the item's real containing width; a span that does not fit the remaining columns advances to the next row without backfilling. Natural-height rows grow to the tallest item, and auto-height item backgrounds/borders stretch to the row when supported. Existing normal-flow box layout supplies real content boxes and hit geometry; nested flex/grid use the same direct-child visit/depth/item limits and extent/draw budgets. Recognized unsupported explicit line positions, row spans, areas, dense/column-flow, implicit tracks, ordering, alignment, zero resolved tracks, percentage gaps, image/direct display-contents/positioned items, or oversized complex plans fall back before painting items. Automatic intrinsic track minimums, responsive auto-fit/fill, general line/span grammar, reordering, named areas, definite row-height distribution, full alignment and percentage-gap semantics are not implemented. See [CSS Grid Level 1](https://www.w3.org/TR/css-grid-1/).

The shared comparison-length subset (`min/max/clamp`) feeds actual box dimensions, edges, gaps and text using the same containing-axis/viewport basis and extent guards as ordinary lengths. It does not implement full CSS Values & Units math, dynamic viewport units, arbitrary expressions or fractional-pixel box layout. See [CSS notes](css.md#bounded-responsive-comparison-lengths).

### Preserved segment breaks with pre-line

The existing author white-space:pre-line value now uses normal space/tab collapse and wrapping while preserving LF/CRLF segment breaks in the actual display list. Both scalar fallback and host-measured text use the same allocation-free segment iterator and existing page, text, draw and measurement limits. A blank intervening line consumes the actual line height; a trailing break does not invent an extra painted line. Single-line bounded inline atoms and intrinsic widths remain eligible; real preserved breaks refuse that single-line shortcut. Full CSS Text Unicode segment-break processing, complex line breaking and cross-node shaping are still outside this subset.

### Bounded visual ASCII text casing

The author cascade supports inherited `text-transform: uppercase`,
`lowercase` and `none`. For example the company homepage author stylesheet
([site.css exact source](https://github.com/SpaceCorps/spacecorps.github.io/blob/f02d14cbed4acf8aa2d9d3f05473d0366d3eb466/src/styles/site.css),
reviewed blob `c1e4c397308a9e05793aec32fe4e8ff77f9332d1`) uses uppercase
for eyebrow, tag and footer labels. The same byte-preserving ASCII projection
feeds ordinary flow, host measurement, inline/flex intrinsic sizing and
display strings. Original document text, URLs, input/control contents and
the conservative contenteditable subtree are untouched. Non-ASCII bytes remain
unchanged; no Unicode or language-specific casing, capitalize, full-width or
other text-transform grammar is claimed. Text fragments above 4,096 bytes
keep their original text; the layout also bounds cumulative copy/case work
to 32 MiB and rejects exhausted work instead of measuring and painting
different text. This is a static text-display improvement, not a live-site
pixel-equivalence or performance claim.

### Narrow in-flow list marker types

The inherited `list-style-type` subset accepts `none`, `disc` and
`decimal`, also as a single-component `list-style` shorthand. Ordinary
ordered lists retain decimal defaults and unordered lists retain disc defaults.
Suppression skips the existing in-flow marker text, not the list item's
ordinal progression; it does not change author text, links or their actual
paint hit geometry. Nested list defaults and explicit supported child
overrides follow the ordinary cascade. The company homepage author stylesheet
([site.css exact source](https://github.com/SpaceCorps/spacecorps.github.io/blob/f02d14cbed4acf8aa2d9d3f05473d0366d3eb466/src/styles/site.css#L229))
uses `list-style:none` on directory grid cards and footer navigation lists.
No outside-marker positioning, custom counters, list images, compound shorthand,
non-li markers or disclosure behavior is added by this subset.
