# Space Browser

**Status: private research prototype, not yet a usable web browser.**

A Rust-first web browser project focused on low latency, memory efficiency, and modern CPUs while retaining web compatibility and security. No speed or memory advantage is claimed until it has been measured.

## First milestones

1. A small desktop shell with navigation, tabs and a reproducible engine-independent test harness. Evaluate [Servo](https://servo.org/) first as a Rust rendering engine; its [embedding API](https://doc.servo.org/servo/) offers a realistic starting point. Decide based on standards support, crash isolation, platform support, license and baseline performance, rather than rewriting the entire web platform at once.
2. Keep renderer/JavaScript execution separate from privileged networking, cookies, downloads, password storage and host UI. Define a narrow IPC boundary, sandbox untrusted web content, enforce TLS and same-origin/CSP rules. Do not trade away these properties for a benchmark score.
3. Build and profile hot paths (parsing, image decoding, text handling, layout, scheduling). Use runtime SIMD feature detection for optimized paths: AVX2 on supported x86/x86_64, separately evaluated AVX-512 paths where justified, ARM64/NEON where available, and portable implementations everywhere. Never require a modern instruction set on old CPUs. Use bounded task queues and worker pools; ensure cancellation and backpressure. Profile individual stages before optimizing.
4. Implement a measured memory budget: per-tab accounting, background throttling, tab suspension/discard, bounded caches, and content eviction under memory pressure. Avoid duplicated parser/DOM/renderer buffers; use shared immutable data and bounded pooling where profiling supports it.
5. Produce a benchmark report against the current stable Strawberry Browser and a mainstream baseline on identical machines, settings, pages, and feature levels. See [benchmark plan](docs/benchmarks.md).

## Initial Rust code

The dependency-free workspace contains an experimental, runtime-dispatched AVX2 scanner with a portable scalar fallback, as a small example of the optimization pattern intended for web parsing. This is not a full tokenizer or rendering engine. Run portable correctness tests with:

```sh
cargo test --locked
cargo run --locked -- --capabilities
```

The capability command reports CPU SIMD support, with no network access and no GUI. Real browser work starts with engine integration and compatibility tests.

## Project guardrails

- The engine and the UI are separate components; record whether a test is measuring the engine, shell or complete browser.
- No unsupported performance claims. No disabling security, dropping features, or measuring a selectively faster configuration without disclosing it.
- Reproducible benchmarks, portable builds, minimized dependencies, and regression tests before tuning.

