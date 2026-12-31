# Explicit prepared fixture functions and JS performance

This experimental Rust/QuickJS-NG API retains the actual evaluated function object in its original runtime and context. `prepare_fixture_function` takes exact trusted local fixture source, evaluates it once, checks that the result is a real function, and charges the existing realm callback quota. `invoke_fixture_function` calls that exact retained object with bounded JSON input/output and the same interrupt, heap, stack, deadline and cancellation limits as current callbacks. `release_fixture_function` releases only the exact realm-bound object. Navigating/dropping the realm destroys all retained functions; stale or foreign runtime handles cannot invoke them. Source is bounded by the existing per-turn byte limit; at most 64 total retained callbacks/functions exist per realm. No serialized bytecode, disk cache, module loader or network input is accepted.

This is not a cache of arbitrary scripts or script results. Preparing an expression twice evaluates it twice, so closure initialization and other side effects remain observable. Retained function calls preserve actual lexical state and each invocation's effects. There is deliberately no source rewriting, whitespace minification, CSP/SRI bypass, speculative memoization or general web execution. Existing page/remote policy remains disabled. The host-only `evaluate_fixture_script` executes exact fixture script statements and discards completion value (as an isolated content script would) while retaining the same resource/identity restrictions. It is not a new untrusted execution route.

## Measurement

Run the actual deterministic local benchmark against the exact locked engine:

```powershell
cargo run --offline --locked --manifest-path js_runtime/Cargo.toml --example repeated_fixture_function
```

It checks every result of 1,000 repeated calls (`603`) using the same function source, input, immutable DOM and engine limits. The cold lane prepares, calls and releases for each iteration; the retained lane prepares once and invokes the same function for each iteration. It reports wall time, Windows current-thread kernel+user CPU time (or unavailable on unsupported platform), and maximum observed engine heap after each call. The heap statistic is sampled engine accounting, not system RSS or peak memory. Debug/release mode and hardware, system load and timer resolution affect the numbers. No comparative browser score or guaranteed speedup is implied.

An initial Windows debug run measured 144.481 ms cold and 80.622 ms retained (1.79x wall-time ratio). On a heavily loaded host, the instrumented run hit the original 100 ms turn deadline, so only the benchmark uses an equal one-second per-call cap in each lane. The successful instrumented run measured 353.452 ms cold and 106.612 ms retained elapsed, 93.750 ms cold and 78.125 ms retained thread CPU time, and equal sampled heap accounting at 101,908 bytes. The scheduling-sensitive wall ratios are not general speedup claims; the CPU clock is quantized. Production resource limits are unchanged. Re-run on the target machine; the benchmark does not include network, layout, browser rendering or OS sandbox overhead.

The current Rust engine is pinned to rquickjs 0.15.0. There is no cross-version/cross-realm native object reuse. An opaque `FixtureFunction` cannot be reconstructed from downloaded bytes. Hostile web pages and third-party extension execution remain disabled pending genuine OS isolation and full audited permission lifecycle.
