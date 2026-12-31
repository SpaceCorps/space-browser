# Explicit-font Unicode shaping foundation

This standalone Rust crate calls the actual maintained [HarfRust](https://github.com/harfbuzz/harfrust) HarfBuzz port, not synthetic per-character widths. The host supplies an approved **owned font byte vector** and face index to `Shaper::new(bytes, face_index, Limits::default())`, then calls `shape(paragraph, Options { size_64: 16 * 64, ..Default::default() })`. No filesystem or OS font discovery, system font paths, proprietary or bundled font bytes, network access, glyph rasterization, document/script execution or persistent text storage. The selected face is owned once by HarfRust Blob (no second full font copy).

The returned `ShapedParagraph` includes actual font glyph IDs, global UTF-8 byte clusters at character boundaries, visual-order bidi/script runs with input/glyph ranges, direction and level, signed x/y advances and offsets in font design units and deterministic integer 1/64 CSS-pixel units, total signed advances, selected face's actual hhea ascent/descent/line gap, UPEM and glyph count. Missing glyph ID 0 is explicitly counted, not substituted with a fake advance. The renderer must use the exact same face for glyph outlines and invert the y-up baseline convention for its y-down canvas as appropriate. Advance is not an ink bounding box or CSS line-height policy.

## Scope and bounds

The checked SFNT front end accepts TrueType/OpenType SFNT or a bounded collection, validates selected face index, required horizontal metrics/cmap/maxp tables, table directory length, duplicate tags and bounds before constructing the engine. WOFF/WOFF2, arbitrary standalone Type 1/CFF, font discovery and malformed table recovery are not implemented. Default/hard policy respectively: font bytes 8/16 MiB (retained Vec capacity checked), UTF-8 text 4/16 KiB, scalars 2048/8192, scalars per shaping run 512/1024, output glyphs 4096/8192, runs 128/256, charged output 256 KiB/1 MiB, wrapper cache 32/128 entries and 1/4 MiB. Font tables/faces are bounded; invalid UPEM or selected face rejected. Text over run limit is rejected rather than split arbitrarily through a joining sequence. Output caps checked across every completed run and actual retained array capacities; engine allocation failure/partial result rejected. HarfRust has its own internal work/expansion and lazy layout preprocessing budgets; wrapper caps do not claim a hard process allocator/CPU limit or complete malicious-font validation. Upstream lazy lookup exhaustion may discard lookups and depend on access order; future untrusted web fonts require process sandbox/watchdog and policy.

Unicode Bidi Algorithm visual runs use `unicode-bidi`, with explicit LTR/RTL or first-strong Auto. Within each bidi run, grapheme-aligned strong scripts are segmented with `unicode-script` and `unicode-segmentation`; Common/Inherited adopt surrounding strong script by a simple previous/leading heuristic. HarfRust receives actual pre/post text context, paragraph edge flags, direction, script and optional bounded language tag. This is horizontal **single-paragraph** shaping, no line-break/wrap/justification, vertical writing, full Script_Extensions/CSS bidi integration, variable font selection, font fallback, emoji sequence coverage guarantees or complex-script completeness. The actual engine's default font features are used. Renderer/fallback/layout remains separate.

Per-face deterministic LRU stores only bounded charged result/key arrays, uses exact text/options keys and `Arc` result reuse, never mixes font faces. Cache byte charge includes actual vector/string capacities and fixed record overhead, not a process RSS claim; caller-held evicted Arcs and font engine internal caches are separate. A zero cache budget disables the wrapper cache; `clear_cache` clears document text/result entries. Do not share a text cache across unrelated trust contexts. No text/profile content is logged or persisted. Same fitting font/input/options yield repeatable measured results in covered test cases, not a universal hostile-font or cross-version determinism guarantee.

## Dependencies and real licensed test font

Locked direct maintained crates: HarfRust 0.15.0 (MIT), Unicode Bidi 0.3.18, Unicode Script 0.5.9 and Unicode Segmentation 1.14.0 (each MIT OR Apache-2.0); HarfRust's `read-fonts` 0.46.0 (MIT OR Apache-2.0) is part of the exact locked graph. No native shaper, proprietary font, private font path or third-party font asset is shipped. Future distribution must regenerate notices from the exact final runtime graph, including nested upstream/Unicode notice obligations. This crate does not change the first native preview/release graph.

The targeted standard Ubuntu CI supplies **DejaVu Sans** from the official Ubuntu `fonts-dejavu-core` package, checks package ownership and its installed copyright/license (Bitstream Vera / DejaVu terms), logs package version and SHA-256, and explicitly passes `SHAPING_TEST_FONT`. The font is only a development test dependency on that CI machine, never included in the repository or release. Local equivalent tests require an explicitly approved open-licensed font, e.g. on Ubuntu:

```sh
SHAPING_TEST_FONT=/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf cargo test --manifest-path text_shaping/Cargo.toml --locked -j 2
```

Missing font is a test failure, not a silent skip. The actual test fixture verifies Latin ligature/combining placement, Arabic/Hebrew bidi, mixed-script clusters, actual glyph/advance scaling, missing glyph, cache hits/eviction and strict font/text/run/glyph/byte limits. This proves selected cases with the exact tested open font, not coverage of every script or a performance comparison.

## Layout and raster integration

The root dependency-free layout engine exposes opt-in `layout_with_measurer`.
`raster_face::RasterFace` implements its text measure and paints real HarfRust
glyph IDs with ab_glyph 0.2.33 from the exact same host-supplied font bytes
(face zero). Layout measures whole line fragments rather than approximating
a codepoint width; the native host can paint with the same bounded LRU. The
additional font-data copy is bounded. Positions are actual 1/64 CSS px,
scaled once to device pixels; vertical offsets use the y-up to y-down
conversion. Coverage work is bounded by caller budgets and a per-glyph cap.

This opt-in path preserves existing font-independent layout. A fragment
covers one text node on one line; full paragraph bidi across different DOM
nodes, font fallback, CSS font selection, contextual line breaking and exact
tab stops are not yet implemented. Long unbreakable tokens overflow normally
rather than splitting a grapheme; very large fragments or total measure
work fail with explicit layout limits. No untrusted web font loading.
ab_glyph and its transitive dependencies are locked; see their upstream
license declarations (Apache-2.0/MIT for ab_glyph). Future release graph
integration requires its own normal third-party notice audit.
