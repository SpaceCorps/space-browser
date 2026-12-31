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

