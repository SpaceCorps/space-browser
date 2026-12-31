# Performance and memory benchmark plan

The first target is a browser that is **measurably** responsive and memory efficient without lowering security or compatibility.

## Baselines

- [Strawberry Browser](https://docs.strawberrybrowser.com/introduction/what-is-strawberry): full browser with AI companions and browser features. Its [1.1 Photon release](https://strawberrybrowser.com/blog/strawberry-1-1-photon) describes a newer browser runtime, not simply the old Electron-based release; use the current installed stable version rather than assuming old performance figures. Vendor speed claims are not independently measured results for our browser.
- Current stable Chromium/Chrome as a general browser control; Firefox as an optional second baseline.
- [Servo](https://servo.org/) and its embedding [API](https://doc.servo.org/servo/) as a Rust engine candidate; evaluate feature and compatibility gaps before claiming equivalence.

## Reproducible test matrix

| Category | Test | Metric |
| --- | --- | --- |
| UI responsiveness | [Speedometer](https://browserbench.org/) current stable version | score, median |
| JavaScript/Wasm | JetStream current stable version | score, median |
| Graphics | MotionMark current stable version | score, median |
| Cold/warm startup | Empty profile to ready window and to first useful paint | elapsed p50/p95 |
| Navigation | Identical cached/uncached local corpus: static, SPA, long document, media | navigation, LCP, long tasks; p50/p95 |
| Tab memory | 1, 5, 10, 25 tabs; active, background and idle/suspended | process-tree RSS/USS where meaningful; private working set on Windows, peak and steady |
| Responsiveness while busy | Scroll and switch tabs under constrained CPU and RAM | frame time p50/p95, input latency |
| Resource utilization | Record per-process metrics and total tree, not just shell process | CPU time, memory, IO, energy if measurable |
| Capabilities | [Web Platform Tests](https://web-platform-tests.org/) and selected common real sites | pass/skip/fail; record missing features |

On the same machine and OS, pin browser and benchmark versions, CPU power mode and hardware acceleration. Use the same layout/scale, profile type, websites, cache policy, extension list, permissions, and foreground/background state. Run clean and warm scenarios separately; randomize order and collect at least 5 repetitions, documenting hardware/OS, variance and failed runs. Start with a controlled loopback HTTP corpus and a clean data profile; no private data or credentials in fixtures. Record browser-process-tree memory with identical OS counters and account for shared pages where supported. For Strawberry, compare browser-only idle and active browsing first, then an explicitly matched AI workflow when our browser supports one; do not compare a bare shell to a fully active AI agent.

## Results and release gate

Store the raw measurements and scripts beside any results. For every comparison show version, feature parity, hardware, median, dispersion, and limitations; no fabricated numbers or speed-up claims. Report percentages only when the workload is equivalent. Treat failures or missing APIs as failures/skips, not faster scores. Define release budgets from the first valid baseline and alert on regressions.


## 2026-12-31 parser-only engineering sample

A release build of the new dependency-free local parser was exercised on an AMD Ryzen 9 7950X3D 16-core processor, Windows NT 10.0.26300, rustc 1.101.0 (4fe83d837). The session exposed 24 logical processors and AVX2/AVX512F support; this implementation uses AVX2, not AVX-512. Other development/build processes were active, power mode was not controlled, and individual iterations show large scheduling outliers. This is an engineering sample, **not** a controlled product speed comparison.

Command:

```sh
cargo run --release --locked -- --benchmark --iterations 9 --sections 2000 --chunk 16384
```

Actual fixture: 642,186 UTF-8 bytes, 28,011 arena nodes, 38,016 tokens, 496,113 decoded payload bytes. The auto and scalar outputs were structurally identical. The initial (pre-compaction) run allocated 112 bytes of initialized node-record storage per node (3,137,232 bytes for this node count). The final arena uses 64 bytes per node (1,792,704 bytes), a structural record reduction of 42.86%. This excludes backing-vector spare capacity, heap allocations for strings/attributes/rare doctype, allocator overhead and all other memory. It is not a measurement of browser RSS.

Final sample median: automatic 11.100 ms (55.18 MiB/s), scalar 12.632 ms (48.48 MiB/s). Individual sample measurements and the exact fixture/configuration are recorded in [raw CLI output](parser-benchmark-sample-2026-12-31.txt). A prior run on this busy machine had the opposite auto/scalar ordering, so no stable speedup is established. Use controlled exclusive runs, dispersion and a conforming feature-equivalent reference for future optimization decisions. **No Strawberry Browser or full browser comparison has been attempted.**

## 2026-12-31 CSS cascade-only engineering sample

Same AMD Ryzen 9 7950X3D / Windows NT 10.0.26300 / Rust 1.101.0 development environment as the parser sample above, with concurrent development jobs and no controlled CPU/power mode. Command:

```sh
cargo run --release --locked -- --style-benchmark --iterations 9 --sections 2000 --irrelevant 1000
```

Actual prebuilt DOM: 642,186 input bytes, 28,011 nodes, 14,006 styled elements. The CSS fixture contains 1,007 indexed selectors (1,000 deliberately irrelevant). Rightmost-key indexing actually attempted 16,000 candidates and matched all 16,000. Hypothetically testing all element/selector pairs would enumerate 14,104,042 pairs; this is a structural count, **not** a timed unindexed baseline.

The 55 supported properties occupy one 220-byte array per unique style. Eight unique shared records occupied 1,760 initialized bytes; materializing a separate 220-byte array per styled element would occupy 3,081,320 bytes. The actual table also stores 112,044 bytes of node-to-style indices and 140 bytes of referenced string payload (plus vector/Arc/allocator metadata). This is not a measurement of process RSS or total allocated memory.

The final run's median was 12.723 ms (range 7.655–25.191 ms) for CSS lexing, parsing, indexed matching, cascade and interned records over the prebuilt DOM; all repeated results were equal. [Raw CLI output](css-benchmark-sample-2026-12-31.txt) contains all measurements. Earlier concurrent-load runs showed much larger scheduling outliers, so this is not a controlled performance claim. No layout, rendering, JavaScript, networking or Strawberry Browser comparison was included.
