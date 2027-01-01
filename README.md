# Space Browser

**Status: public experimental developer preview / pre-alpha. Not a general-purpose secure web browser.**

A Rust-first web browser project focused on low latency, memory efficiency, and modern CPUs while retaining web compatibility and security. No speed or memory advantage is claimed until it has been measured.

## First milestones

1. A small desktop shell with navigation, tabs and a reproducible engine-independent test harness. Evaluate [Servo](https://servo.org/) first as a Rust rendering engine; its [embedding API](https://doc.servo.org/servo/) offers a realistic starting point. Decide based on standards support, crash isolation, platform support, license and baseline performance, rather than rewriting the entire web platform at once.
2. Keep renderer/JavaScript execution separate from privileged networking, cookies, downloads, password storage and host UI. Define a narrow IPC boundary, sandbox untrusted web content, enforce TLS and same-origin/CSP rules. Do not trade away these properties for a benchmark score.
3. Build and profile hot paths (parsing, image decoding, text handling, layout, scheduling). Use runtime SIMD feature detection for optimized paths: AVX2 on supported x86/x86_64, separately evaluated AVX-512 paths where justified, ARM64/NEON where available, and portable implementations everywhere. Never require a modern instruction set on old CPUs. Use bounded task queues and worker pools; ensure cancellation and backpressure. Profile individual stages before optimizing.
4. Implement a measured memory budget: per-tab accounting, background throttling, tab suspension/discard, bounded caches, and content eviction under memory pressure. Avoid duplicated parser/DOM/renderer buffers; use shared immutable data and bounded pooling where profiling supports it.
5. Produce a benchmark report against the current stable Strawberry Browser and a mainstream baseline on identical machines, settings, pages, and feature levels. See [benchmark plan](docs/benchmarks.md).

## Native parsing foundation

The dependency-free workspace now includes a streaming UTF-8 HTML tokenizer and compact arena DOM, with runtime-dispatched AVX2/scalar scanning in actual parsing. It supports character references from all 2,231 official WHATWG names, markup/attributes, ordinary raw-text and RCDATA, malformed recovery, explicit memory/depth limits, and implied document structure in a conservative subset of HTML tree construction. See [parser design and compatibility limits](docs/parser.md).

Run the actual native CLI:

```sh
cargo test --locked
cargo run --locked -- --capabilities
cargo run --release --locked -- --parse fixtures/parser-pilot.html --chunk 7 --tree
cargo run --release --locked -- --benchmark --iterations 9 --sections 2000
```

This is a local parser vertical, not a complete standards-conforming browser engine. Script source is inert; this parser does not execute JavaScript, navigate or access the network. The CPU layout preview below is a separate stage, not a full renderer. Parser-only timings must not be represented as Strawberry Browser or complete-browser comparisons.

## Native CSS author cascade

The compact DOM now supports a bounded author CSS subset with indexed type/class/ID/attribute selectors, descendant and child combinators, specificity/source order/important/inline cascade, inheritance and shared style records. The inspector exposes resolved property strings for the next layout/paint stage. It does not fetch external CSS resources; optional stylesheet files must be provided locally. See [CSS design and compatibility limits](docs/css.md).

```sh
cargo run --release --locked -- --style fixtures/css-pilot.html --css fixtures/css-pilot.css
cargo run --release --locked -- --style-benchmark --iterations 9 --sections 2000 --irrelevant 1000
```

## Native layout and local paint preview

The actual DOM and CSS cascade now feed bounded normal-flow layout (block margins/padding/borders, approximate text wrapping, inert image placeholders) into a compact display list with viewport clipping, scrolling and paint-geometry hit testing. The original fixture can be rendered as an SVG locally. No network, script runtime, real font shaping, image decoding, desktop window or GPU renderer is implied. See [layout design, limits and measurement](docs/layout.md).

```sh
cargo run --locked --example paint_page -- fixtures/layout-pilot.html 640 360 0 > preview.svg
cargo run --locked --example paint_page -- fixtures/layout-pilot.html 640 360 220 > scrolled.svg
```

## AI-first browser foundations

The project includes separate, testable [local MCP agent-control](agent_control/README.md), [native WebMCP registry](webmcp/README.md), [trusted fixture JavaScript runtime](js_runtime/) and [renderer process foundation](renderer_process/). These are building blocks, not a fully standards-compliant or sandboxed general browser. The agent transport is bounded stdio over explicitly approved local documents, not a live Chrome DevTools endpoint. It can inspect real DOM/style/paint output and perform only implemented, opt-in operations. Native WebMCP requests use a trusted host approval boundary; the agent cannot grant itself access or approve its own action.

## Project guardrails

- The engine and the UI are separate components; record whether a test is measuring the engine, shell or complete browser.
- No unsupported performance claims. No disabling security, dropping features, or measuring a selectively faster configuration without disclosing it.
- Reproducible benchmarks, portable builds, minimized dependencies, and regression tests before tuning.


## Developer preview: Windows desktop distribution

**[Official product page](https://spacecorps.tech/space-browser/)** · **[GitHub releases](https://github.com/SpaceCorps/space-browser/releases)**

Space Browser 0.1.1 is an experimental, native Rust Windows desktop preview. It renders trusted local documents and explicitly typed public HTTP(S) HTML/text using bounded parsing, CSS, layout, and CPU painting with validated same-origin static CSS and supported image resources. Remote JavaScript, form submission, cookies, logins, downloads, general extension compatibility and an untrusted-site OS sandbox are not available. Do not use the preview for personal logins, passwords, financial accounts or untrusted websites. Code signing and a child process do not establish origin, credential or operating-system sandbox isolation.

### Download Windows x64 (Windows 10 version 2004 or newer / Windows 11)

- **[Download signed Setup.exe](https://github.com/SpaceCorps/space-browser/releases/download/v0.1.1/space-browser-v0.1.1-windows-x64-setup.exe)** — recommended per-user NSIS installer; remove through Windows Settings > Apps.
- [Download signed portable ZIP](https://github.com/SpaceCorps/space-browser/releases/download/v0.1.1/space-browser-v0.1.1-windows-x64.zip) — extract and run `space-browser.exe` without installing.
- [Release notes and verification files](https://github.com/SpaceCorps/space-browser/releases/tag/v0.1.1) — `SHA256SUMS`, its Sigstore bundle and release provenance. Verify matching checksums and the trusted Windows publisher SpaceCorps Technology AB before installation or running. Do not bypass an invalid signature or missing checksum.

Version 0.1.1 is the first updater-enabled release. Existing 0.1.0 users need to run the new signed Setup.exe once. Installed previews check the official release repository in a bounded background worker; Ctrl+Shift+U lets users approve a staged update for a clean exit and restart, postpone, skip, or disable checking. The updater validates official checksums, exact signed installer product/version and native Windows Authenticode publisher/timestamp; it does not implement a local Sigstore verifier. Portable copies never install automatically. Stable builds do not opt into previews. The actual signed 0.1.0 to 0.1.1 upgrade, profile preservation, native GUI launch, signed uninstaller and removal passed [disposable hosted Windows verification](https://github.com/SpaceCorps/space-browser/actions/runs/53059975090). A real automatic transition from 0.1.1 requires a future eligible signed release.

[Release engineering and verification instructions](docs/RELEASING.md) describe the exact build, signature and draft-only gates. Linux/macOS distribution remains deferred until the actual native app and platform signing/notarization lanes are independently verified. There is no claimed license for the project's first-party source; third-party notices and data attribution remain with distributed artifacts. The agent transport remains explicit local stdio, read-only by default and separate from any network browsing profile. No public HTTP control endpoint is exposed.
