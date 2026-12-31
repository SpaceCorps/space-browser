//! Native winit + softbuffer window for the static developer preview.
mod static_fetch;
mod update;
use softbuffer::{Context, Surface};
use space_browser_native_shell::{
    BrowserShell, CursorHint, Dpi, Error as ShellError, PageId, SurfaceSize,
    paint::{Canvas, Painter},
};
use space_browser_native_shell::{remote_links::RemoteLink, static_page::is_typed_web_address};
use static_fetch::{FetchResult, Worker};
use std::{
    num::NonZeroU32,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{CursorIcon, Window, WindowId},
};
const INITIAL: SurfaceSize = SurfaceSize {
    width: 1180,
    height: 760,
};
const TITLE: &str = "Space Browser - Static Developer Preview";
fn version_for(commit: Option<&str>) -> String {
    let revision = commit
        .filter(|s| s.len() >= 12 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|s| &s[..12])
        .unwrap_or("local");
    format!("space-browser {} ({revision})", env!("CARGO_PKG_VERSION"))
}
fn version() -> String {
    version_for(option_env!("SPACE_BROWSER_BUILD_COMMIT"))
}
fn headless(path: &Path, tabs: bool) -> Result<(), String> {
    let painter = Painter::system().map_err(|e| e.to_string())?;
    let mut shell = BrowserShell::with_font(INITIAL, Dpi::from_scale(1.), painter.page_font())
        .map_err(|e| e.to_string())?;
    if tabs {
        shell.open_tab(PageId::Layout).map_err(|e| e.to_string())?;
        shell.open_tab(PageId::Guide).map_err(|e| e.to_string())?;
        shell.select_tab(0).map_err(|e| e.to_string())?;
    }
    let mut canvas = Canvas::new(INITIAL).map_err(|e| e.to_string())?;
    let stats = painter
        .paint(&shell, &mut canvas)
        .map_err(|e| e.to_string())?;
    canvas.write_ppm(path).map_err(|e| e.to_string())?;
    println!(
        "rendered real display list {}x{}, commands={}, glyphs={}, framebuffer={:016x}",
        INITIAL.width,
        INITIAL.height,
        stats.commands,
        stats.glyphs,
        canvas.digest()
    );
    Ok(())
}
struct NativeWindow {
    window: Rc<Window>,
    _context: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    shell: BrowserShell,
    canvas: Canvas,
    painter: Painter,
    cursor: (i32, i32),
    modifiers: ModifiersState,
    worker: Worker,
    remote_pressed: Option<RemoteLink>,
}
impl NativeWindow {
    fn create(loop_: &ActiveEventLoop, proxy: EventLoopProxy<FetchResult>) -> Result<Self, String> {
        let attrs = Window::default_attributes()
            .with_title(TITLE)
            .with_inner_size(LogicalSize::new(1180.0, 760.0))
            .with_min_inner_size(LogicalSize::new(480.0, 320.0));
        let window = Rc::new(
            loop_
                .create_window(attrs)
                .map_err(|e| format!("native window creation: {e}"))?,
        );
        let inner = window.inner_size();
        let size = SurfaceSize {
            width: inner.width,
            height: inner.height,
        };
        let dpi = Dpi::from_scale(window.scale_factor());
        let painter = Painter::system().map_err(|e| e.to_string())?;
        let shell = BrowserShell::with_font(size, dpi, painter.page_font())
            .map_err(|e| format!("initial viewport: {e} ({size:?})"))?;
        let canvas = Canvas::new(size).map_err(|e| e.to_string())?;
        let context =
            Context::new(window.clone()).map_err(|e| format!("native display context: {e}"))?;
        let mut surface = Surface::new(&context, window.clone())
            .map_err(|e| format!("native pixel surface: {e}"))?;
        surface
            .resize(
                NonZeroU32::new(size.width).unwrap(),
                NonZeroU32::new(size.height).unwrap(),
            )
            .map_err(|e| format!("surface size: {e}"))?;
        window.request_redraw();
        Ok(Self {
            window,
            _context: context,
            surface,
            shell,
            canvas,
            painter,
            cursor: (0, 0),
            modifiers: ModifiersState::empty(),
            worker: Worker::spawn(proxy)?,
            remote_pressed: None,
        })
    }
    fn resize(&mut self, inner: PhysicalSize<u32>) -> Result<(), String> {
        if inner.width == 0 || inner.height == 0 {
            return Ok(());
        }
        let requested = SurfaceSize {
            width: inner.width,
            height: inner.height,
        };
        let dpi = Dpi::from_scale(self.window.scale_factor());
        let min_w = dpi.px(400).max(400) as u32;
        let min_h = dpi.px(210).max(200) as u32;
        if !requested.valid() || inner.width < min_w || inner.height < min_h {
            let corrected = SurfaceSize {
                width: requested.width.max(min_w),
                height: requested.height.max(min_h),
            }
            .bounded();
            let _ = self
                .window
                .request_inner_size(PhysicalSize::new(corrected.width, corrected.height));
            return Ok(());
        }
        self.shell
            .resize(requested, dpi)
            .map_err(|e| format!("layout resize: {e}"))?;
        if requested != self.canvas.size() {
            let canvas = Canvas::new(requested).map_err(|e| e.to_string())?;
            self.surface
                .resize(
                    NonZeroU32::new(requested.width).unwrap(),
                    NonZeroU32::new(requested.height).unwrap(),
                )
                .map_err(|e| format!("surface resize: {e}"))?;
            self.canvas = canvas;
        }
        self.window.request_redraw();
        Ok(())
    }
    fn draw(&mut self, hash: bool) -> Result<(usize, u64), String> {
        let inner = self.window.inner_size();
        let size = self.canvas.size();
        // Minimized/temporarily oversized window is never painted with stale geometry.
        if inner.width != size.width || inner.height != size.height {
            return Err("native surface size differs from committed viewport".into());
        }
        let stats = self
            .painter
            .paint(&self.shell, &mut self.canvas)
            .map_err(|e| e.to_string())?;
        let mut buffer = self
            .surface
            .buffer_mut()
            .map_err(|e| format!("native frame buffer: {e}"))?;
        if buffer.len() != self.canvas.pixels().len() {
            return Err("native buffer length mismatch".into());
        }
        buffer.copy_from_slice(self.canvas.pixels());
        buffer
            .present()
            .map_err(|e| format!("native present: {e}"))?;
        Ok((stats.commands, if hash { self.canvas.digest() } else { 0 }))
    }
    fn status_error(&mut self, e: ShellError) {
        if e != ShellError::UnknownAddress {
            self.shell.status = format!("Navigation/layout failed: {e}")
        }
    }
    fn cancel_navigation(&mut self) {
        if self.worker.cancel() {
            self.shell.escape_address();
            self.shell.status = "Static navigation cancelled".into();
        }
    }
    fn start_web_navigation(&mut self, address: String) {
        match self.worker.start(address.clone()) {
            Ok(()) => {
                self.shell.clear_keyboard_focus();
                self.shell.address.draft = address;
                self.shell.address.cursor = self.shell.address.draft.len();
                self.shell.status =
                    "Loading static public page / cancel with any key or click".into();
            }
            Err(e) => {
                self.shell.escape_address();
                self.shell.status = e;
            }
        }
    }
    fn submit_typed_address(&mut self) {
        let address = self.shell.address.draft.clone();
        if is_typed_web_address(&address) {
            if address.contains('#') {
                self.shell.clear_keyboard_focus();
                if let Err(e) = self.shell.activate_typed_fragment(&address) {
                    self.shell.escape_address();
                    self.shell.status = e.to_string();
                }
            } else {
                self.start_web_navigation(address);
            }
        } else if let Err(e) = self.shell.submit_address() {
            self.status_error(e);
        }
    }
    fn pointer_release(&mut self) {
        let pressed = self.remote_pressed.take();
        self.cancel_navigation();
        match self.shell.remote_link_at(self.cursor.0, self.cursor.1) {
            Some(Ok(link)) if pressed.as_ref() == Some(&link) => {
                self.shell.clear_keyboard_focus();
                match self
                    .shell
                    .activate_remote_link(self.cursor.0, self.cursor.1)
                {
                    Ok(Some(address)) => self.start_web_navigation(address),
                    Ok(None) => {}
                    Err(e) => self.shell.status = e.to_string(),
                }
            }
            Some(Ok(_)) => {
                self.shell.status =
                    "Static link not activated: press and release the same painted link".into();
            }
            Some(Err(e)) => {
                self.shell.clear_keyboard_focus();
                self.shell.escape_address();
                self.shell.status = e.to_string();
            }
            None => {
                if let Err(e) = self.shell.click(self.cursor.0, self.cursor.1) {
                    self.status_error(e)
                }
            }
        }
    }
    fn key(&mut self, key: &Key, text: Option<&str>) {
        // Any actual new interaction supersedes the global pending navigation.
        // This includes tab changes, history, editing and Escape. Scroll/resize
        // do not navigate and can continue while loading.
        self.remote_pressed = None;
        self.cancel_navigation();
        let shortcut = self.modifiers.control_key() || self.modifiers.super_key();
        if shortcut {
            let action = match key {
                Key::Character(s) if s.eq_ignore_ascii_case("t") => {
                    Some(self.shell.new_tab().map(|_| ()))
                }
                Key::Character(s) if s.eq_ignore_ascii_case("w") => {
                    Some(self.shell.close_active().map(|_| ()))
                }
                Key::Named(NamedKey::Tab) => {
                    Some(self.shell.cycle_tab(self.modifiers.shift_key()).map(|_| ()))
                }
                Key::Named(NamedKey::PageUp) => Some(self.shell.cycle_tab(true).map(|_| ())),
                Key::Named(NamedKey::PageDown) => Some(self.shell.cycle_tab(false).map(|_| ())),
                Key::Character(s) if s == "+" || s == "=" => Some(self.shell.zoom_step(true)),
                Key::Character(s) if s == "-" => Some(self.shell.zoom_step(false)),
                Key::Character(s) if s == "0" => Some(self.shell.set_zoom(100)),
                _ => None,
            };
            if let Some(result) = action {
                if let Err(e) = result {
                    self.status_error(e)
                }
                return;
            }
        }

        if shortcut && matches!(key,Key::Character(s) if s.eq_ignore_ascii_case("l")) {
            self.shell.focus_address();
            return;
        }
        if shortcut && matches!(key,Key::Character(s) if s.eq_ignore_ascii_case("r")) {
            if let Err(e) = self.shell.reload() {
                self.status_error(e)
            }
            return;
        }
        if self.modifiers.alt_key() {
            match key {
                Key::Named(NamedKey::ArrowLeft) => {
                    if let Err(e) = self.shell.back() {
                        self.status_error(e)
                    }
                    return;
                }
                Key::Named(NamedKey::ArrowRight) => {
                    if let Err(e) = self.shell.forward() {
                        self.status_error(e)
                    }
                    return;
                }
                _ => {}
            }
        }
        if !shortcut && !self.modifiers.alt_key() && matches!(key, Key::Named(NamedKey::Tab)) {
            self.shell.focus_next(self.modifiers.shift_key());
            return;
        }
        if !self.shell.address.focused
            && matches!(key, Key::Named(NamedKey::Enter) | Key::Character(_))
        {
            let activate = matches!(key, Key::Named(NamedKey::Enter))
                || matches!(key,Key::Character(x)if x==" ");
            if activate {
                match self.shell.activate_focus() {
                    Ok(true) => return,
                    Err(e) => {
                        self.status_error(e);
                        return;
                    }
                    _ => {}
                }
            }
        }
        if !self.shell.address.focused && matches!(key, Key::Named(NamedKey::Escape)) {
            self.shell.clear_keyboard_focus();
            return;
        }
        if self.shell.address.focused {
            match key {
                Key::Named(NamedKey::Enter) => {
                    self.submit_typed_address();
                }
                Key::Named(NamedKey::Escape) => self.shell.escape_address(),
                Key::Named(NamedKey::Backspace) => self.shell.address.backspace(),
                Key::Named(NamedKey::Delete) => self.shell.address.delete(),
                Key::Named(NamedKey::ArrowLeft) => self.shell.address.left(),
                Key::Named(NamedKey::ArrowRight) => self.shell.address.right(),
                Key::Named(NamedKey::Home) => self.shell.address.home(),
                Key::Named(NamedKey::End) => self.shell.address.end(),
                Key::Character(s) if shortcut && s.eq_ignore_ascii_case("a") => {
                    self.shell.address.focus(true)
                }
                _ => {
                    if !shortcut
                        && !self.modifiers.alt_key()
                        && let Some(s) = text
                    {
                        self.shell.address.insert(s)
                    }
                }
            }
            return;
        }
        let h = self.shell.geometry().viewport.height as i32;
        match key {
            Key::Named(NamedKey::ArrowUp) => self.shell.scroll_by(0, -40),
            Key::Named(NamedKey::ArrowDown) => self.shell.scroll_by(0, 40),
            Key::Named(NamedKey::ArrowLeft) => self.shell.scroll_by(-40, 0),
            Key::Named(NamedKey::ArrowRight) => self.shell.scroll_by(40, 0),
            Key::Named(NamedKey::PageUp) => self.shell.scroll_by(0, -h.saturating_sub(40)),
            Key::Named(NamedKey::PageDown) => self.shell.scroll_by(0, h.saturating_sub(40)),
            Key::Named(NamedKey::Home) => self.shell.scroll_by(0, i32::MIN),
            Key::Named(NamedKey::End) => self.shell.scroll_by(0, i32::MAX),
            Key::Named(NamedKey::F5) => {
                if let Err(e) = self.shell.reload() {
                    self.status_error(e)
                }
            }
            _ => {}
        }
    }
}
struct App {
    native: Option<NativeWindow>,
    error: Option<String>,
    smoke: bool,
    frames: u32,
    started: Instant,
    smoke_scroll: u32,
    proxy: EventLoopProxy<FetchResult>,
    updater: update::UpdateController,
    clean_close: bool,
}
impl App {
    fn new(smoke: bool, proxy: EventLoopProxy<FetchResult>) -> Self {
        Self {
            native: None,
            error: None,
            smoke,
            frames: 0,
            started: Instant::now(),
            smoke_scroll: 0,
            proxy,
            updater: update::UpdateController::start(smoke),
            clean_close: false,
        }
    }
    fn fail(&mut self, event_loop: &ActiveEventLoop, e: String) {
        self.error = Some(e);
        event_loop.exit()
    }
}
impl ApplicationHandler<FetchResult> for App {
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: FetchResult) {
        let Some(n) = self.native.as_mut() else {
            return;
        };
        if !n.worker.accept(event.id) {
            return;
        }
        n.remote_pressed = None;
        match event.result {
            Ok(snapshot) => {
                if let Err(e) = n.shell.commit_static(snapshot) {
                    n.shell.escape_address();
                    n.status_error(e)
                }
            }
            Err(e) => {
                n.shell.escape_address();
                n.shell.status = e;
            }
        }
        n.window.request_redraw();
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.native.is_none() {
            match NativeWindow::create(event_loop, self.proxy.clone()) {
                Ok(n) => self.native = Some(n),
                Err(e) => self.fail(event_loop, e),
            }
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(n) = self.native.as_mut() else {
            return;
        };
        if n.window.id() != id {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                self.updater.close();
                self.clean_close = true;
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                n.remote_pressed = None;
                if let Err(e) = n.resize(size) {
                    self.fail(event_loop, e)
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                n.remote_pressed = None;
                let size = n.window.inner_size();
                if let Err(e) = n.resize(size) {
                    self.fail(event_loop, e)
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                n.cursor = (position.x.floor() as i32, position.y.floor() as i32);
                let (changed, hint) = n.shell.pointer_move(n.cursor.0, n.cursor.1);
                n.window.set_cursor(match hint {
                    CursorHint::Default => CursorIcon::Default,
                    CursorHint::Pointer => CursorIcon::Pointer,
                    CursorHint::Text => CursorIcon::Text,
                });
                if changed {
                    n.window.request_redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                n.remote_pressed = None;
                let (changed, _) = n.shell.pointer_move(-1, -1);
                n.window.set_cursor(CursorIcon::Default);
                if changed {
                    n.window.request_redraw();
                }
            }
            WindowEvent::ModifiersChanged(mods) => {
                n.remote_pressed = None;
                n.modifiers = mods.state();
            }
            WindowEvent::Focused(false) => {
                n.remote_pressed = None;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                n.remote_pressed = if n.modifiers.is_empty() {
                    n.shell
                        .remote_link_at(n.cursor.0, n.cursor.1)
                        .and_then(|r| r.ok())
                } else {
                    None
                };
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                n.pointer_release();
                n.window.request_redraw()
            }
            WindowEvent::MouseWheel { delta, .. } => {
                n.remote_pressed = None;
                if n.modifiers.control_key() || n.modifiers.super_key() {
                    let dy = match delta {
                        MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                        MouseScrollDelta::PixelDelta(p) => p.y,
                    };
                    if dy != 0.
                        && let Err(e) = n.shell.zoom_step(dy > 0.)
                    {
                        n.status_error(e)
                    }
                } else {
                    let (dx, dy) = match delta {
                        MouseScrollDelta::LineDelta(x, y) => {
                            ((-x * 48.).round() as i32, (-y * 48.).round() as i32)
                        }
                        MouseScrollDelta::PixelDelta(p) => (
                            n.shell.geometry().content_dpi.css(-p.x.round() as i32),
                            n.shell.geometry().content_dpi.css(-p.y.round() as i32),
                        ),
                    };
                    n.shell.scroll_by(dx, dy);
                }
                n.window.request_redraw()
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if n.modifiers.control_key()
                    && n.modifiers.shift_key()
                    && matches!(&event.logical_key, Key::Character(s) if s.eq_ignore_ascii_case("u"))
                {
                    if let Some(message) = self.updater.settings() {
                        n.shell.status = message;
                        n.window.set_title(TITLE);
                    }
                } else {
                    n.key(&event.logical_key, event.text.as_deref());
                }
                n.window.request_redraw()
            }
            WindowEvent::RedrawRequested => {
                let inner = n.window.inner_size();
                if inner.width == 0 || inner.height == 0 {
                    return;
                }
                if inner.width != n.canvas.size().width || inner.height != n.canvas.size().height {
                    if let Err(e) = n.resize(inner) {
                        self.fail(event_loop, e)
                    }
                    return;
                }
                let (commands, digest) = match n.draw(self.smoke) {
                    Ok(v) => v,
                    Err(e) => {
                        self.fail(event_loop, e);
                        return;
                    }
                };
                if self.smoke {
                    self.frames += 1;
                    let geom = n.shell.geometry();
                    println!(
                        "native-present frame={} page={} scroll={} visible_commands={} framebuffer={digest:016x} width={} height={} css_width={} css_height={} scale={:.3} tabs={} active_tab={} zoom={}",
                        self.frames,
                        n.shell.committed_address(),
                        n.shell.scroll().y,
                        commands,
                        geom.size.width,
                        geom.size.height,
                        geom.viewport.width,
                        geom.viewport.height,
                        geom.dpi.scale(),
                        n.shell.tab_count(),
                        n.shell.active_index(),
                        geom.zoom_percent
                    );
                    let next: Result<(), ShellError> = match self.frames {
                        1 => (|| {
                            n.shell.open_tab(PageId::Guide)?;
                            n.shell.set_zoom(125)?;
                            n.shell.scroll_by(0, 320);
                            self.smoke_scroll = n.shell.scroll().y;
                            Ok(())
                        })(),
                        2 => (|| {
                            n.shell.back()?;
                            n.shell.forward()?;
                            if n.shell.scroll().y != self.smoke_scroll {
                                return Err(ShellError::Layout);
                            }
                            n.shell.select_tab(0)?;
                            Ok(())
                        })(),
                        3 => n.shell.select_tab(1).map(|_| ()),
                        _ => {
                            if n.shell.page_id() != Some(PageId::Guide)
                                || self.smoke_scroll == 0
                                || n.shell.scroll().y != self.smoke_scroll
                                || n.shell.tab_count() != 2
                                || n.shell.active_index() != 1
                                || n.shell.geometry().zoom_percent != 125
                                || commands == 0
                            {
                                self.fail(event_loop,"native history/tabs/zoom/scroll smoke did not restore actual state".into());
                                return;
                            }
                            if n.shell.close_active().is_err()
                                || n.shell.tab_count() != 1
                                || n.shell.page_id() != Some(PageId::Home)
                                || n.shell.geometry().zoom_percent != 100
                            {
                                self.fail(
                                    event_loop,
                                    "native tab close/independent zoom failed".into(),
                                );
                                return;
                            }
                            println!(
                                "native-smoke passed: 4 real window presents, local navigation and scroll restoration; actual tab and zoom isolation"
                            );
                            event_loop.exit();
                            return;
                        }
                    };
                    if let Err(e) = next {
                        self.fail(event_loop, format!("native navigation smoke: {e}"));
                        return;
                    }
                    n.window.request_redraw();
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(message) = self.updater.tick() {
            if let Some(n) = &mut self.native {
                n.window.set_title(&format!("Space Browser - {message}"));
                n.shell.status = message;
                n.window.request_redraw();
            }
        }
        if !self.smoke {
            event_loop.set_control_flow(if self.updater.active() {
                ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(1))
            } else {
                ControlFlow::Wait
            });
        }
        if self.smoke {
            if self.started.elapsed() > Duration::from_secs(30) {
                self.fail(
                    event_loop,
                    "native smoke timed out before actual presentation".into(),
                );
                return;
            }
            if let Some(n) = &self.native {
                n.window.request_redraw()
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(32),
            ));
        }
    }
}
fn run_native(smoke: bool) -> Result<(), String> {
    #[cfg(windows)]
    let _running_lock = if smoke {
        None
    } else {
        space_browser_updater::windows::running_lock().map_err(|_| {
            "The installed browser is being updated; reopen after setup completes.".to_string()
        })?
    };
    let event_loop = EventLoop::<FetchResult>::with_user_event()
        .build()
        .map_err(|e| format!("native event loop: {e}"))?;
    event_loop.set_control_flow(if smoke {
        ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(32))
    } else {
        ControlFlow::Wait
    });
    let mut app = App::new(smoke, event_loop.create_proxy());
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("native event loop: {e}"))?;
    if let Some(e) = app.error {
        return Err(e);
    }
    if smoke && app.frames < 4 {
        return Err("native smoke closed before four real presents".into());
    }
    if !smoke && app.clean_close {
        app.updater.finish();
    }
    Ok(())
}
fn run() -> Result<(), String> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [] => run_native(false),
        [x] if x == "--update-channel" => {
            println!("{}", update::channel_name());
            Ok(())
        }
        [x] if x == "--update-health" => {
            // Installer probe exercises actual native renderer initialization without network or updater.
            let painter = Painter::system().map_err(|e| e.to_string())?;
            let shell = BrowserShell::with_font(INITIAL, Dpi::from_scale(1.), painter.page_font())
                .map_err(|e| e.to_string())?;
            let mut canvas = Canvas::new(INITIAL).map_err(|e| e.to_string())?;
            painter
                .paint(&shell, &mut canvas)
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        [x] if x == "--version" => {
            println!("{}", version());
            Ok(())
        }
        [x] if x == "--smoke" => run_native(true),
        [x, path] if x == "--render-ppm" => headless(Path::new(path), false),
        [x, path] if x == "--render-tabs-ppm" => headless(Path::new(path), true),
        [x] if x == "--help" => {
            println!(
                "Space Browser static developer preview (no remote script execution)\n  space-browser [--version | --smoke | --render-ppm PATH | --render-tabs-ppm PATH]\n  Ctrl+Shift+U update settings, Ctrl+L address, Ctrl+T new tab, Ctrl+W close, Ctrl+Tab switch, Ctrl+plus/minus/0 zoom, Alt+Left/Right history, wheel/page scroll.\n  Addresses: approved local fixtures or explicitly typed HTTP(S) public URLs. Limited same-origin CSS and raster images; no personal logins, scripts, external embeds or download handling."
            );
            Ok(())
        }
        _ => Err("invalid options; use --help".into()),
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("space-browser: {e}");
        std::process::exit(1)
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;
    #[test]
    fn exact_source_version_contract() {
        assert_eq!(version_for(None), "space-browser 0.1.1 (local)");
        assert_eq!(
            version_for(Some("0123456789abcdef0123456789abcdef01234567")),
            "space-browser 0.1.1 (0123456789ab)"
        );
        assert_eq!(version_for(Some("bad")), "space-browser 0.1.1 (local)");
    }
}
