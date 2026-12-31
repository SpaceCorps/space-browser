# Isolated extension content-script worlds (trusted fixtures only)

This crate uses the real Manifest V3 package registry and the actual QuickJS runtime. A browser page fixture and each admitted extension/document generation get **separate runtimes and contexts**. Only approved immutable package-declared JavaScript files execute in manifest order. The page and extension worlds receive a bounded read-only projection of the same original document; mutable live DOM is not implemented. No real network request occurs. The logical `chrome-extension://<id>` is identity metadata only, not a handled scheme.

## Authority and lifecycle

- Create `Worlds::new(&registry)` for exactly one opaque registry identity. Other registry instances cannot inject, authorize or remove its worlds, even when they have valid package IDs.
- `navigate(..., Policy::TrustedLocalFixture)` accepts bounded own fixture bytes for a completed **top-level** document and canonical hypothetical HTTP(S) URL only. `RemotePageOrThirdParty` and child frames fail closed. An accepted new generation drops old page and extension realms even if parsing fails; stale or foreign host handles cannot reuse them.
- Trusted host code makes a separate `approve_fixture_execution(..., FixtureSource::OriginalLocalFixture)` decision for an explicitly local original fixture. It binds exact registry identity, extension generation and immutable package digest to this exact document. `DownloadedOrThirdParty` is denied. Install approval alone never executes a package. This host-only fixture path must not be surfaced to the product UI or third-party extension loader.
- `inject` consumes that approval, rechecks all identities, uses `Registry::content_scripts_for` actual host grant, declaration matches/exclusions, and `Package::file` actual immutable bytes. Initial support is `document_idle` JS only; CSS, other run phases, main-world injection, service workers, extension pages, network, messaging, mutable DOM and arbitrary script sources are not implemented here.
- Every world has a private runtime namespace, actual exact `ExtensionKey`, and bounded host resources (8 documents, 16 total realms, 8 JS files/256 KiB per injection, existing JS turn/heap/stack/result/interrupt limits). Repeated injection is denied. A failing script never leaves an admitted world. Closing/navigating destroys worlds; `synchronize_registry` reaps revoked/updated worlds and capability checks also reject every stale generation immediately.
- `authorize` only checks actual live world and current native registry permission; This authorization check alone grants no storage, network or API capability; the optional typed fixture runtime below verifies the current world context, registry identity and installation epoch on each request/event and owns its own quotas. No generic raw runtime/context is exported.

The local extension fixture has no `fetch`, `require`, native loader, `os` or `std`. The ordinary Worlds constructor has no `chrome` object; the optional original-fixture bridge below supplies only its bounded callback API subset. In both cases it removes direct `eval` and obvious Function constructor paths as defense in depth. This is not a complete MV3 CSP, browser DOM, or OS sandbox. Promise job execution remains fail-closed in the underlying runtime. The Windows AppContainer network qualification is still inconclusive; **do not run downloaded/untrusted extension programs or claim Chrome extension compatibility**. A real Chromium-compatible extension system requires tested OS isolation, origin/document trust, permission-mediated broker APIs, a proper mutable DOM shared safely through proxies, service-worker lifecycle, CSP, signed package verification and full API conformance. See [Chrome content-script isolated worlds](https://developer.chrome.com/docs/extensions/develop/concepts/content-scripts) and [extension permissions](https://developer.chrome.com/docs/extensions/develop/concepts/declare-permissions).

## Test

```powershell
cargo test --locked --manifest-path extension_worlds/Cargo.toml
cargo clippy --locked --manifest-path extension_worlds/Cargo.toml --all-targets -- -D warnings
```

Tests create only original synthetic local package fixtures, approve exact registry snapshots and execute manifest files in separate real engines. They exercise same-extension multi-file state, page/other-extension global separation, immutable DOM, absent capabilities, revoked and foreign registry/document handles, excluded/unmatched URLs, third-party/remote policy, invalid phase, and failed script non-admission. No remote endpoint or user data is used.

## Optional actual fixture runtime bridge

`Worlds::with_runtime` binds the exact registry and shared
`space-browser-extension-api` host. Normal `approve_fixture_execution`
and `inject` still require an original, local, immutable manifest fixture
and exact document/package identity; the optional bridge is installed
inside that isolated world **before** its declared script executes.
The ordinary `Worlds::new` remains unchanged and installs no API.
The page realm never receives Chrome objects.

`pump_runtime` uses caller-owned monotonic time and bounded request/event
counts, a capped turn deadline, deterministic round-robin event delivery,
and explicit failure/retirement receipts. Real callback-mode storage and
runtime local-message requests use one authoritative runtime. A live
content script without storage permission has no storage namespace;
without an admitted worker/page recipient, local sendMessage reports
no receiver. Close/navigation/revoke/failed injection or poisoned callback
retires its context and cancels unprocessed requests, even when the host
is temporarily borrowed. No generic realm access, third-party extension
execution, Promise jobs, service worker scheduler, native browser
integration, Chromium parity, or OS sandbox is provided.
