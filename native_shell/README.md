# Space Browser native desktop shell

**Developer preview / trusted local documents only.** This is a real native Windows desktop window, not a screenshot mock or Electron/WebView wrapper. It paints the existing Space Browser HTML parser, computed CSS cascade and normal-flow display list into a CPU framebuffer and presents it through winit + softbuffer. The only approved documents are the three bundled synthetic local fixtures. There is no remote browsing, login, browser credential access, JS execution, external image/font fetching, file-address navigation or public automation listener in this shell. Do not use it as your daily browser or enter personal information. The experimental network, renderer process and WebMCP foundations are separate and are not enabled here.

## Windows x64 build and smoke

From repository root, with the Rust MSVC toolchain and normal Windows build tools:

    cargo build --locked --release --manifest-path native_shell/Cargo.toml --bin space-browser
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser -- --smoke
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser -- --render-ppm preview.ppm
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser -- --render-tabs-ppm tabs-preview.ppm
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser -- --version
    cargo test --locked --manifest-path native_shell/Cargo.toml

The Windows package executable is space-browser.exe. --version does not create a window or load fonts, and prints space-browser 0.1.0 (<12-char build commit or local>); the release pipeline sets SPACE_BROWSER_BUILD_COMMIT at compilation to the exact source SHA. --render-ppm is an offscreen P6 frame from the real pixel painter and existing display list, not a screen mock. --smoke creates a real native window, performs four successful presents with actual local tab opening/switching/closing, independent page zoom, history and scroll restoration, and exits nonzero if it cannot complete. It requires a working interactive desktop/display.

The selected lightweight backend is cross-platform, but **the initial release target is Windows x86_64-pc-windows-msvc only**. Native macOS is not verified; Linux window-system features are deferred in this first manifest (the X11/Wayland dependency graph was not available offline). Do not advertise builds for platforms not separately validated. No GPU runtime is needed.

## Compact modern native browser chrome

The tab strip is 28 logical CSS pixels and the navigation row 32, for **60 total** (plus an 18-pixel status strip). At the 1180×760 reference size, the page gets 682 vertical CSS pixels at 100% zoom, 90% of the client area. All primary pointer targets remain 24–30 logical pixels tall, and their geometry uses the same fixed-point DPI transform as painting and hit testing.

- The neutral layered tab strip has **actual independent tabs** (up to eight). Click a tab, its close glyph, or the plus control; Ctrl+T creates a tab and selects its real address field, Ctrl+W closes the active tab (closing the last resets to a local new tab), Ctrl+Tab / Ctrl+Shift+Tab or Ctrl+PageDown / PageUp switches tabs. Compact widths retain reachable tab icons; Ctrl+W still closes a tab if its close glyph is hidden. Each tab independently retains committed page, history, scroll, draft address and zoom. Invisible tabs are not painted; a resized inactive tab relayouts when activated.
- Actual back, forward, reload and home icon buttons have correct disabled and hover states. Ctrl+L (Cmd+L on macOS code path): focus/select address; ordinary typing/editing, Enter navigates, Escape restores committed address. Ctrl+R/F5 reload the local document; Alt+Left/Right navigate history.
- Tab / Shift+Tab traverse real keyboard-focus controls; Enter/Space activate a focused non-address control. The address shows its real focus/selection/caret, and approved painted links and actual enabled controls show pointer feedback. The tab strip and toolbar are native chrome, not fake page links.
- Ctrl+plus/minus (or Ctrl+wheel) adjusts actual per-tab page zoom 80–200%, Ctrl+0 resets. Browser chrome retains device DPI; page viewport, glyphs and hit testing use the independent scaled transform. Mouse wheel, arrows, PageUp/PageDown, Home/End when the address is not focused: actual viewport scroll.
- Content click: explicit approved painted local anchor navigates. Remote, download, target/new-tab, event-handler, malformed and unapproved local links cannot navigate. Other paint hits report/highlight the actual DOM node. No arbitrary HTML event dispatch.
- Addresses are restricted to local:home, local:layout and local:guide. All external, file/path, script and unapproved local addresses are blocked without resolving or fetching anything. The document icon is merely a local page indicator, not a misleading security/TLS lock.
- The --render-tabs-ppm command opens two additional real fixture tabs, switches to the first, and paints their actual multi-tab browser state offscreen. It does not mock or fabricate tabs. The ordinary --render-ppm remains the default one-tab state.

## Rendering and boundaries

Each bounded tab owns its current Document + StyleTable + DisplayList, reusing the computed style on resize; it rebuilds only on navigation/reload or layout viewport change. Scrolling and hit testing use the same clamped scroll state. Fixed-point device-pixel DPI is used by chrome; independent fixed-point page zoom multiplies only content transform and viewport. Paint rectangle boundaries and hit-test inverse agree exactly even at fractional scale. CPU painting uses actual Fill, Text (source range, font size, color) and ImagePlaceholder commands in order, never regenerates layout on scrolling and redraws only when the window needs it. The fixed toolbar and status are not page DOM.

Single bounded reusable CPU framebuffer (at most 8,388,608 pixels / 32 MiB), device dimensions <=4096, visible-command clipping, bounded glyph drawing and line clipping. Text uses anti-aliased glyphs from an installed system font, with natural glyph advances (shrink only when needed to fit display-list geometry); complete CSS font selection, bidi and shaping are not implemented. Fonts are not copied into or redistributed by this repo/installer. On Windows the painter uses installed Segoe UI, Arial or Tahoma. If necessary the trusted operator may set SPACE_BROWSER_FONT to a local TTF/OTF. Site content cannot select this path. No URL font loading.

Agent-control, renderer-process, network and WebMCP integration must later share the same authoritative live native document/navigation state and explicit permission boundary. This preview does not create an alternate live session speaking those protocols. No separate untrusted script execution or browser profile exists here.

Focused tests cover real bounded tabs, history/scroll/zoom isolation, narrow tab/chrome geometry, keyboard focus activation, hover, local allowlist, exact fractional-scale display-list hit testing, real raster contrast and framebuffer clipping/blending/size limits.
