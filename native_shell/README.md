# Space Browser native desktop shell

**Developer preview / trusted local documents only.** This is a real native Windows desktop window, not a screenshot mock or Electron/WebView wrapper. It paints the existing Space Browser HTML parser, computed CSS cascade and normal-flow display list into a CPU framebuffer and presents it through winit + softbuffer. The only approved documents are the three bundled synthetic local fixtures. There is no remote browsing, login, browser credential access, JS execution, external image/font fetching, file-address navigation or public automation listener in this shell. Do not use it as your daily browser or enter personal information. The experimental network, renderer process and WebMCP foundations are separate and are not enabled here.

## Windows x64 build and smoke

From repository root, with the Rust MSVC toolchain and normal Windows build tools:

    cargo build --locked --release --manifest-path native_shell/Cargo.toml --bin space-browser
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser -- --smoke
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser -- --render-ppm preview.ppm
    cargo run --locked --manifest-path native_shell/Cargo.toml --bin space-browser -- --version
    cargo test --locked --manifest-path native_shell/Cargo.toml

The Windows package executable is space-browser.exe. --version does not create a window or load fonts, and prints space-browser 0.1.0 (<12-char build commit or local>); the release pipeline sets SPACE_BROWSER_BUILD_COMMIT at compilation to the exact source SHA. --render-ppm is an offscreen P6 frame from the real pixel painter and existing display list, not a screen mock. --smoke creates a real native window, performs four successful presents with actual local navigation and scroll restoration, and exits nonzero if it cannot complete. It requires a working interactive desktop/display.

The selected lightweight backend is cross-platform, but **the initial release target is Windows x86_64-pc-windows-msvc only**. Native macOS is not verified; Linux window-system features are deferred in this first manifest (the X11/Wayland dependency graph was not available offline). Do not advertise builds for platforms not separately validated. No GPU runtime is needed.

## Controls

- Toolbar: Back, Forward, Home, Layout and Guide. At compact widths secondary shortcuts hide; all approved pages remain accessible in the address bar. Type local:home, local:layout or local:guide. All external, file/path, script and unapproved local addresses are blocked without resolving or fetching anything.
- Ctrl+L (Cmd+L on macOS code path): focus/select address; ordinary typing/editing, Enter navigates, Escape restores committed address. Ctrl+R/F5 reload the local document; Alt+Left/Right navigate history.
- Mouse wheel, arrow keys, PageUp/PageDown, Home/End when the address is not focused: actual viewport scroll. Back/Forward restore a page's prior scroll (bounded history).
- Content click: the exact painted anchor with an approved local target navigates on explicit user click. Remote, download, target/new-tab, event-handler, malformed and unapproved local links cannot navigate. Other paint hits report/highlight the actual DOM node. This is display-geometry hit testing, not general HTML event dispatch.

## Rendering and boundaries

The shell owns one current Document + StyleTable + DisplayList, reusing the computed style on resize; it rebuilds only on navigation/reload or layout viewport change. Scrolling and hit testing use the same clamped scroll state. Fixed-point device-pixel scaling is shared by the toolbar, page clips and hit transform. CPU painting uses actual Fill, Text (source range, font size, color) and ImagePlaceholder commands in order, never regenerates layout on scrolling and redraws only when the window needs it. The fixed toolbar and status are not page DOM.

Single bounded reusable CPU framebuffer (at most 8,388,608 pixels / 32 MiB), device dimensions <=4096, visible-command clipping, bounded glyph drawing and line clipping. Text uses anti-aliased glyphs from an installed system font, with natural glyph advances (shrink only when needed to fit display-list geometry); complete CSS font selection, bidi and shaping are not implemented. Fonts are not copied into or redistributed by this repo/installer. On Windows the painter uses installed Segoe UI, Arial or Tahoma. If necessary the trusted operator may set SPACE_BROWSER_FONT to a local TTF/OTF. Site content cannot select this path. No URL font loading.

Agent-control, renderer-process, network and WebMCP integration must later share the same authoritative live native document/navigation state and explicit permission boundary. This preview does not create an alternate live session speaking those protocols. No separate untrusted script execution or browser profile exists here.

Focused tests cover strict local allowlist, actual history/scroll, DPI-scaled display-list hit testing, native chrome navigation, real raster colors/text/scroll changes and framebuffer clipping/blending/size limits.
