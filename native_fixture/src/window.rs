//! Explicit trusted bundled fixture, not a browsing or remote-JS surface.
use crate::{
    input::Pointer,
    viewport::{Decision, FixedViewport, STARTUP_GRACE},
};
use softbuffer::{Context, Surface};
use space_browser::layout::{DrawKind, Scroll, Viewport};
use space_browser_native_shell::{
    SurfaceSize,
    paint::{Canvas, Painter},
};
use space_browser_renderer_process::{
    Error as FixtureError, InteractiveRenderer, PaintStamp, Policy,
};
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 480;
const SIZE: SurfaceSize = SurfaceSize {
    width: WIDTH,
    height: HEIGHT,
};
const VIEW: Viewport = Viewport {
    width: WIDTH,
    height: HEIGHT,
};

struct Native {
    window: Rc<Window>,
    _context: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    fixture: Option<InteractiveRenderer>,
    canvas: Canvas,
    painter: Painter,
    presented: Option<PaintStamp>,
    pointer: Pointer<PaintStamp>,
    viewport: FixedViewport,
    startup: Instant,
}
impl Native {
    fn open(event_loop: &ActiveEventLoop, worker: &Path) -> Result<Self, String> {
        let window = Rc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("Space Browser - Trusted local interactive fixture")
                        .with_inner_size(PhysicalSize::new(WIDTH, HEIGHT))
                        .with_resizable(false),
                )
                .map_err(|e| e.to_string())?,
        );
        let context = Context::new(window.clone()).map_err(|e| e.to_string())?;
        let mut surface = Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        surface
            .resize(
                NonZeroU32::new(WIDTH).unwrap(),
                NonZeroU32::new(HEIGHT).unwrap(),
            )
            .map_err(|e| e.to_string())?;
        let painter = Painter::system().map_err(|e| e.to_string())?;
        let canvas = Canvas::new(SIZE).map_err(|e| e.to_string())?;
        let fixture = InteractiveRenderer::spawn(worker, 1, 1, Policy::TrustedLocalFixture, VIEW)
            .map_err(|e| e.to_string())?;
        window.request_redraw();
        Ok(Self {
            window,
            _context: context,
            surface,
            fixture: Some(fixture),
            canvas,
            painter,
            presented: None,
            pointer: Pointer::default(),
            viewport: FixedViewport::default(),
            startup: Instant::now(),
        })
    }
    fn viewport_ready(&mut self) -> Result<bool, String> {
        // Windows can queue a resize notification for an earlier startup size.
        // Only the current physical client dimensions authorize paint or input.
        let actual = self.window.inner_size();
        let exact = actual == PhysicalSize::new(WIDTH, HEIGHT);
        if !exact {
            self.pointer.invalidate();
            self.presented = None;
        }
        match self.viewport.observe(exact, self.startup.elapsed()) {
            Decision::Ready => Ok(true),
            Decision::RequestFixed => {
                println!(
                    "trusted fixture startup restoring fixed viewport from {}x{}",
                    actual.width, actual.height
                );
                let _ = self
                    .window
                    .request_inner_size(PhysicalSize::new(WIDTH, HEIGHT));
                self.window.request_redraw();
                Ok(false)
            }
            Decision::Wait => Ok(false),
            Decision::Fatal => Err(format!(
                "fixed fixture viewport failed: {}x{}, presented={}",
                actual.width,
                actual.height,
                self.viewport.has_presented()
            )),
        }
    }
    fn draw(&mut self) -> Result<u64, String> {
        if self.window.inner_size() != PhysicalSize::new(WIDTH, HEIGHT) {
            return Err("fixture viewport changed".into());
        }
        let fixture = self.fixture.as_ref().ok_or("fixture closed")?;
        self.painter
            .paint_trusted_fixture(fixture.display_list(), &mut self.canvas)
            .map_err(|e| e.to_string())?;
        let mut buffer = self.surface.buffer_mut().map_err(|e| e.to_string())?;
        if buffer.len() != self.canvas.pixels().len() {
            return Err("fixture buffer mismatch".into());
        }
        buffer.copy_from_slice(self.canvas.pixels());
        if self.window.inner_size() != PhysicalSize::new(WIDTH, HEIGHT) {
            return Err("fixture viewport changed immediately before present".into());
        }
        buffer.present().map_err(|e| e.to_string())?;
        // Capture only after successful native present. On mutation invalidate
        // until the new frame actually reaches the native surface.
        self.viewport.mark_presented();
        self.presented = Some(fixture.paint_stamp(Scroll::default()));
        Ok(self.canvas.digest())
    }
    fn press(&mut self, pos: (i32, i32)) -> Result<(), FixtureError> {
        if self.window.inner_size() != PhysicalSize::new(WIDTH, HEIGHT) {
            self.pointer.invalidate();
            self.presented = None;
            return Err(FixtureError::Protocol);
        }
        self.pointer.capture(self.presented, pos);
        Ok(())
    }
    fn release(&mut self, pos: (i32, i32)) -> Result<bool, FixtureError> {
        if self.window.inner_size() != PhysicalSize::new(WIDTH, HEIGHT) {
            self.pointer.invalidate();
            self.presented = None;
            return Err(FixtureError::Protocol);
        }
        let Some((stamp, press)) = self.pointer.take() else {
            return Ok(false);
        };
        let fixture = self.fixture.as_mut().ok_or(FixtureError::Closed)?;
        let changed = fixture.click(stamp, press, pos)?;
        if changed {
            self.presented = None;
            self.window.request_redraw();
        }
        Ok(changed)
    }
    fn point(&self, label: &str) -> Result<(i32, i32), String> {
        let list = self
            .fixture
            .as_ref()
            .ok_or("fixture closed")?
            .display_list();
        let command = list
            .commands()
            .iter()
            .find(
                |c| matches!(c.kind,DrawKind::Text{content,..} if list.text(content)==Some(label)),
            )
            .ok_or("fixture label missing from actual paint")?;
        Ok((
            command.rect.x + (command.rect.width / 2) as i32,
            command.rect.y + (command.rect.height / 2) as i32,
        ))
    }
    fn close(&mut self) -> Result<(), String> {
        self.presented = None;
        self.pointer.invalidate();
        if let Some(fixture) = self.fixture.take() {
            fixture.close().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
struct App {
    worker: PathBuf,
    smoke: Option<PathBuf>,
    native: Option<Native>,
    started: Instant,
    result: Option<Result<(), String>>,
    frames: usize,
    hashes: Vec<u64>,
    first_stamp: Option<PaintStamp>,
}
impl App {
    fn stop(&mut self, event_loop: &ActiveEventLoop, result: Result<(), String>) {
        let close = if let Some(mut native) = self.native.take() {
            native.close()
        } else {
            Ok(())
        };
        self.result = Some(result.and(close));
        event_loop.exit();
    }
    fn smoke_present(&mut self) -> Result<bool, String> {
        let native = self.native.as_mut().ok_or("fixture window missing")?;
        let fixture = native.fixture.as_ref().ok_or("fixture closed")?;
        let revision = fixture.revision();
        if revision != self.frames as u64 {
            return Err("unexpected fixture revision".into());
        }
        native.point(&format!("Count {revision}"))?;
        let digest = native.canvas.digest();
        if self.hashes.contains(&digest) {
            return Err("unchanged native framebuffer".into());
        }
        self.hashes.push(digest);
        let root = self.smoke.as_ref().ok_or("missing smoke directory")?;
        native
            .canvas
            .write_ppm(&root.join(format!("count-{revision}.ppm")))
            .map_err(|e| e.to_string())?;
        println!(
            "trusted native present Count {revision} framebuffer={digest:016x} worker_pid={:?}",
            fixture.pid()
        );
        self.frames += 1;
        if revision == 0 {
            self.first_stamp = native.presented;
        }
        if revision == 2 {
            // Inject an old actual presented stamp into the ordinary delivery
            // path; this is a trusted synthetic smoke, not an OS mouse event.
            let pos = native.point("Increment")?;
            native.pointer.capture(
                Some(self.first_stamp.ok_or("missing original presented stamp")?),
                pos,
            );
            if native.release(pos) != Err(FixtureError::Protocol) {
                return Err("stale painted input was not rejected".into());
            }
            let fixture = native.fixture.as_ref().ok_or("fixture closed")?;
            if fixture.pid().is_some() || fixture.revision() != 2 {
                return Err("failed worker/receipt retained".into());
            }
            native.point("Count 2")?;
            println!(
                "trusted native smoke PASS: Count 0/1/2, stale stamp terminated worker, no stale edit committed"
            );
            return Ok(true);
        }
        let pos = native.point("Increment")?;
        native.press(pos).map_err(|e| e.to_string())?;
        if !native.release(pos).map_err(|e| e.to_string())? {
            return Err("painted button failed actual hit".into());
        }
        Ok(false)
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.native.is_none() {
            match Native::open(event_loop, &self.worker) {
                Ok(n) => {
                    if self.smoke.is_none() {
                        event_loop
                            .set_control_flow(ControlFlow::WaitUntil(n.startup + STARTUP_GRACE));
                    }
                    self.native = Some(n);
                }
                Err(e) => self.stop(event_loop, Err(e)),
            }
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(native) = self.native.as_mut() else {
            return;
        };
        if id != native.window.id() {
            return;
        }
        if matches!(&event, WindowEvent::CloseRequested) {
            self.stop(
                event_loop,
                if self.smoke.is_some() {
                    Err("fixture closed before smoke finished".into())
                } else {
                    Ok(())
                },
            );
            return;
        }
        // Never feed pointer state or paint while a startup size is mismatched.
        match native.viewport_ready() {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                self.stop(event_loop, Err(e));
                return;
            }
        }
        let result = match event {
            WindowEvent::Resized(_) => {
                native.pointer.invalidate();
                native.presented = None;
                native.window.request_redraw();
                Ok(())
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                native.pointer.invalidate();
                native.presented = None;
                native.window.request_redraw();
                Ok(())
            }
            WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                native.pointer.invalidate();
                Ok(())
            }
            WindowEvent::CursorMoved { position, .. } => {
                native.pointer.moved(position.x, position.y, WIDTH, HEIGHT);
                Ok(())
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } if self.smoke.is_none() => match (state, native.pointer.cursor()) {
                (ElementState::Pressed, Some(pos)) => native.press(pos).map_err(|e| e.to_string()),
                (ElementState::Released, Some(pos)) => {
                    native.release(pos).map(|_| ()).map_err(|e| e.to_string())
                }
                _ => {
                    native.pointer.invalidate();
                    Ok(())
                }
            },
            WindowEvent::RedrawRequested => match native.draw() {
                Ok(_) => {
                    if self.smoke.is_none() {
                        event_loop.set_control_flow(ControlFlow::Wait);
                    }
                    if self.smoke.is_some() {
                        match self.smoke_present() {
                            Ok(true) => {
                                self.stop(event_loop, Ok(()));
                                return;
                            }
                            Ok(false) => Ok(()),
                            Err(e) => Err(e),
                        }
                    } else {
                        Ok(())
                    }
                }
                Err(e) => Err(e),
            },
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.stop(event_loop, Err(e));
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.smoke.is_some() && self.started.elapsed() > Duration::from_secs(20) {
            self.stop(event_loop, Err("native fixture smoke deadline".into()));
            return;
        }
        // Normal WaitUntil wakes even if the OS sends no resize event; smoke
        // Poll likewise cannot wait forever for a never-restored client size.
        if let Some(native) = self.native.as_mut()
            && !native.viewport.has_presented()
        {
            match native.viewport_ready() {
                Ok(true) => native.window.request_redraw(),
                Ok(false) => {}
                Err(e) => self.stop(event_loop, Err(e)),
            }
        }
    }
}
pub fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let smoke = match args.as_slice() {
        [flag] if flag == "--trusted-fixture" => None,
        [flag, dir] if flag == "--trusted-fixture-smoke" => {
            let path = PathBuf::from(dir);
            std::fs::create_dir(&path).map_err(|e| e.to_string())?;
            Some(path)
        }
        _ => {
            return Err(
                "explicit --trusted-fixture or --trusted-fixture-smoke NEW_DIRECTORY required"
                    .into(),
            );
        }
    };
    // Only the co-built developer worker next to this separate executable;
    // no user-provided executable, page, or script argument.
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("fixture executable has no directory")?;
    let worker = dir.join("space-browser-renderer-worker.exe");
    if worker.canonicalize().map_err(|e| e.to_string())? != worker {
        return Err("fixture worker must be the exact sibling".into());
    }
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(if smoke.is_some() {
        ControlFlow::Poll
    } else {
        ControlFlow::Wait
    });
    let mut app = App {
        worker,
        smoke,
        native: None,
        started: Instant::now(),
        result: None,
        frames: 0,
        hashes: Vec::new(),
        first_stamp: None,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.result
        .unwrap_or_else(|| Err("fixture event loop closed without lifecycle result".into()))
}
