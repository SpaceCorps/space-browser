# Parsed author CSS cache

An opt-in `css::AuthorSheetCache` reuses the actual indexed parsed author sheets and interned values (not generated CSS or a screenshot). The trusted caller supplies exact `CacheScope` origin, document base URL and parse/policy identity; the latter must distinguish the ordered external resource final URLs, CSP/SRI verification context and parser authorization. The cache itself is not a network, CSP or SRI validator. Original embedded text and external CSS strings are keyed by exact ordered bytes and source kind, with exact parser limits. No rewriting/minification, URL resolution, new permission or cross-origin reuse. Source strings are in-memory only, never persisted/logged.

The original uncached prepare/parse order is retained as the reference and miss path. On a hit, reuse only the parsed selector indexes and declaration intern pool; the actual current DOM scan, selector matching, inline styles, specificity, source order, inheritance and final value compaction run as before. Charge identical logical parse/source/token/rule/declaration/work counters so a cache hit cannot bypass resource limits. Disabled styles and scanning work are recomputed from each actual DOM. Cache stores only successful completed preparations; cancellation checks at source/token/work/selector/declaration and final style compaction boundaries. No mutation of raw source or reusable DOM/computed style state. `compute` remains uncached; `compute_cancellable` and `AuthorSheetCache::compute` are explicit host APIs. Native integration intentionally separate from the frozen release.

Bounded deterministic LRU defaults: at most four entries, 64 author sources per preparation, 512 KiB aggregate retained raw source bytes, eight MiB conservative retained-cost accounting (actual selector/string/vector capacities plus conservative map/Arc overhead, not process RSS). Oversize preparations bypass admission, old entries evict, explicit clear. Cache counters distinguish actual parsed/reused author bytes, hits/misses/bypasses/evictions. Original parser hard limits still enforced on every path. Scope or source changes miss, no global/shared persistent cache.

Run `cargo test --locked --test css_cache` for differential tests comparing every computed property/style ID and exact counters against the existing uncached engine: changed DOM/inline state, cascade ordering, scope/source/policy/limits separation, eviction/bypass and cancellation. Run `cargo run --locked --release --example css_cache_bench` for an original generated 1,800-rule CSS-heavy catalog fixture with four different DOMs and repeated navigation-style computing. It reports measured time and actual parse/cache counters only, not a whole-browser speedup.

## Measured local release-mode sample

Three sequential runs of the original fixture (32 baseline and 32 warm-cache computations per run, uncontrolled host load) yielded these measured elapsed times:

| Run | Reference | Warm cache |
| --- | ---: | ---: |
| 1 | 2,689.373 ms | 2,155.097 ms |
| 2 | 3,149.505 ms | 2,431.949 ms |
| 3 | 3,826.069 ms | 1,921.568 ms |

Every run used 238,867 author source bytes, 1,804 parsed rules/selectors, four documents with 365 styled elements each, one cache preparation and 32 hits (7,643,744 author bytes reused), with 2,597,672 bytes of retained-cost accounting. These are isolated CSS computation measurements, not controlled latency guarantees, full-browser performance, or measurements of an already integrated native window. Reproduce on the intended machine/workload with the command above.
