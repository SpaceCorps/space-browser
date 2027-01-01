# Trusted native interactive fixture (Windows developer test only)

This separate executable is **not packaged in Space Browser releases**. It has no default activation, URL/address input, network path, arbitrary JavaScript or page loading. It uses only the broker's existing compiled-in Count/Increment fixture and its contained child process. The process boundary is not a hostile-site OS sandbox. Only run a locally built, reviewed sibling worker alongside this developer executable.

From the repository root in an isolated Windows developer environment:

```powershell
$env:CARGO_TARGET_DIR = "$PWD/native_shell/target"
cargo +1.101.0 build --locked --manifest-path renderer_process/Cargo.toml --bin space-browser-renderer-worker
cargo +1.101.0 build --locked --manifest-path native_fixture/Cargo.toml
& "$env:CARGO_TARGET_DIR/debug/space-browser-native-fixture.exe" --trusted-fixture
```

Click the painted Increment text twice. The fixture's real process-side JS changes the authoritative host's text-only DOM through validated receipts, and the next native software framebuffer shows Count 1 then Count 2. The fixed 640×480 physical-pixel client surface intentionally avoids unimplemented resize/zoom mapping. At startup only, a mismatched actual client size triggers one exact-size restore request and a three-second deadline; no paint or input is authorized until the current queried dimensions match. A real mismatch after successful presentation is fatal. The host captures the `PaintStamp` only after a successful window present, clears it until the next present after mutation, retains the actual press stamp through release, and invalidates pending input on focus/cursor/scale changes. A worker/receipt error closes the session without pretending a successful mutation. Click Fail test to exercise the bundled intentional callback error; no generic input or trusted default action is exposed.

`--trusted-fixture-smoke NEW_DIRECTORY` is an explicit developer smoke. It creates a new directory, presents three actual window frames and writes their exact presented CPU framebuffers as PPM (`count-0.ppm`, `count-1.ppm`, `count-2.ppm`), requires different hashes and actual painted Count labels, and injects synthetic input through the same press/release native hit and broker route. It then sends the initial actual paint stamp again and requires the precise stale-protocol result, terminated worker, unchanged revision and Count 2. This smoke is not an OS mouse-input automation test. Existing process tests additionally cover timeout teardown, failing callbacks, forged receipts and cancellation without permitting hostile-site execution. The ordinary native navigation workflow runs the Windows-only fixture gate using a separate lockfile; no release workflow or published artifact is changed.
