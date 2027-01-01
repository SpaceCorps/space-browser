//! Broker for a disposable trusted local fixture worker. Never enable hostile sites here.
use crate::{
    containment::Job,
    protocol::{self, Answer, Command, Fault, Output, Ready, Request, Response, Token, VERSION},
};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command as ProcessCommand, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Policy {
    TrustedLocalFixture,
    HostileSite,
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Budgets {
    pub request: Duration,
    pub engine_turn: Duration,
}
impl Default for Budgets {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(3),
            engine_turn: Duration::from_millis(500),
        }
    }
}
impl Budgets {
    fn valid(self) -> bool {
        !self.request.is_zero()
            && self.request <= Duration::from_secs(5)
            && self.engine_turn >= Duration::from_millis(1)
            && self.engine_turn <= Duration::from_secs(2)
    }
}
#[derive(Clone, Eq, PartialEq)]
pub struct Fixture {
    pub frame: u64,
    pub navigation: u64,
    pub name: String,
    pub html: String,
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedSandbox,
    InvalidFixture,
    InvalidExecutable,
    InvalidBudget,
    Spawn,
    Containment,
    Protocol,
    WorkerExited,
    Timeout,
    Cancelled,
    Closed,
    SourceQuota,
    TurnQuota,
    Remote(Fault),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "renderer broker: {self:?}")
    }
}
impl std::error::Error for Error {}
static NEXT: AtomicU64 = AtomicU64::new(1);
fn next() -> Result<u64, Error> {
    loop {
        let n = NEXT.load(Ordering::Acquire);
        let Some(inc) = n.checked_add(1) else {
            return Err(Error::Spawn);
        };
        if NEXT
            .compare_exchange_weak(n, inc, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            return Ok(n);
        }
    }
}
struct WorkDir(PathBuf);
impl WorkDir {
    fn new() -> Result<Self, Error> {
        let root = std::env::temp_dir();
        for _ in 0..16 {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Error::Spawn)?
                .as_nanos();
            let path = root.join(format!(
                "space-browser-fixture-{}-{}-{stamp}",
                std::process::id(),
                next()?
            ));
            let b = fs::DirBuilder::new();
            #[cfg(unix)]
            let b = {
                let mut b = b;
                use std::os::unix::fs::DirBuilderExt;
                b.mode(0o700);
                b
            };
            match b.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(Error::Spawn),
            }
        }
        Err(Error::Spawn)
    }
}
impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}
enum Event {
    Response(Response),
    Protocol,
    Exited,
}
/// Exactly one worker per fixture document generation. Owning the process is not permission to run
/// downloaded web scripts. No raw process handle, inherited environment or arbitrary launch args.
#[derive(Clone)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release)
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
pub struct Renderer {
    token: Token,
    seq: u64,
    budgets: Budgets,
    child: Option<Child>,
    job: Option<Job>,
    workdir: Option<WorkDir>,
    tx: Option<SyncSender<Vec<u8>>>,
    rx: Option<Receiver<Event>>,
    threads: Vec<JoinHandle<()>>,
    ready: Option<Ready>,
    constrained: bool,
    cancel: Cancellation,
}
impl Renderer {
    /// `worker_path` is a trusted installed binary path from the host, never from document content.
    /// HostileSite always fails before spawning, including on Windows Job Objects (not AppContainer).
    pub fn spawn(
        worker_path: &Path,
        fixture: Fixture,
        policy: Policy,
        budgets: Budgets,
    ) -> Result<Self, Error> {
        let init = Command::Init {
            html: fixture.html,
            turn_ms: budgets.engine_turn.as_millis() as u64,
        };
        Self::spawn_inner(
            worker_path,
            fixture.frame,
            fixture.navigation,
            fixture.name,
            policy,
            budgets,
            init,
        )
    }
    pub(crate) fn spawn_interactive(
        worker_path: &Path,
        frame: u64,
        navigation: u64,
        policy: Policy,
    ) -> Result<Self, Error> {
        Self::spawn_inner(
            worker_path,
            frame,
            navigation,
            protocol::COUNTER_FIXTURE.into(),
            policy,
            Budgets {
                request: Duration::from_secs(1),
                engine_turn: Duration::from_millis(100),
            },
            Command::InitInteractive {},
        )
    }
    fn spawn_inner(
        worker_path: &Path,
        frame: u64,
        navigation: u64,
        name: String,
        policy: Policy,
        budgets: Budgets,
        init: Command,
    ) -> Result<Self, Error> {
        let interactive = matches!(&init, Command::InitInteractive {});
        if policy != Policy::TrustedLocalFixture {
            return Err(Error::UnsupportedSandbox);
        }
        if !budgets.valid() {
            return Err(Error::InvalidBudget);
        }
        let token = Token {
            frame,
            navigation,
            fixture: name,
            session: next()?,
        };
        if token.key().is_none()
            || matches!(&init, Command::Init { html, .. } if html.len() > protocol::MAX_HTML)
        {
            return Err(Error::InvalidFixture);
        }
        let exe = worker_path
            .canonicalize()
            .map_err(|_| Error::InvalidExecutable)?;
        let expected = if cfg!(windows) {
            "space-browser-renderer-worker.exe"
        } else {
            "space-browser-renderer-worker"
        };
        if !exe.is_file() || exe.file_name().and_then(|n| n.to_str()) != Some(expected) {
            return Err(Error::InvalidExecutable);
        }
        let workdir = WorkDir::new()?;
        let mut command = ProcessCommand::new(exe);
        command
            .arg("--trusted-fixture-worker")
            .env_clear()
            .current_dir(&workdir.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|_| Error::Spawn)?;
        let job = match Job::attach(&child) {
            Ok(j) => j,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Containment);
            }
        };
        let constrained = job.constrained();
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            job.terminate();
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Spawn);
        };
        let (tx, requests) = mpsc::sync_channel::<Vec<u8>>(1);
        let (events, rx) = mpsc::sync_channel::<Event>(2);
        let wr_events = events.clone();
        let writer = thread::Builder::new()
            .name("fixture-renderer-write".into())
            .spawn(move || write_loop(stdin, requests, wr_events));
        let mut r = Self {
            token,
            seq: 0,
            budgets,
            child: Some(child),
            job: Some(job),
            workdir: Some(workdir),
            tx: Some(tx),
            rx: Some(rx),
            threads: Vec::new(),
            ready: None,
            constrained,
            cancel: Cancellation(Arc::new(AtomicBool::new(false))),
        };
        let writer = writer.map_err(|_| Error::Spawn)?;
        r.threads.push(writer);
        let reader = thread::Builder::new()
            .name("fixture-renderer-read".into())
            .spawn(move || read_loop(stdout, events))
            .map_err(|_| Error::Spawn)?;
        r.threads.push(reader);
        // Startup parse/engine creation gets a fixed bounded maximum, separate from each evaluation.
        let answer = r.exchange(init, Duration::from_secs(5))?;
        let diagnostics = match answer {
            Answer::Ready { diagnostics } if !interactive => diagnostics,
            Answer::InteractiveReady { diagnostics } if interactive => diagnostics,
            Answer::Failed { fault } => return Err(Error::Remote(fault)),
            _ => return Err(Error::Protocol),
        };
        match diagnostics {
            diagnostics
                if diagnostics.pid == r.pid().ok_or(Error::Protocol)?
                    && !diagnostics.unexpected_environment
                    && diagnostics.empty_cwd
                    && diagnostics.environment_keys <= 1 =>
            {
                r.ready = Some(diagnostics);
                Ok(r)
            }
            _ => Err(Error::Protocol),
        }
    }
    pub(crate) fn paint_identity(&self) -> (u64, u64, u64) {
        (self.token.frame, self.token.navigation, self.token.session)
    }
    pub fn cancellation(&self) -> Cancellation {
        self.cancel.clone()
    }
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
    pub fn containment_applied(&self) -> bool {
        self.constrained
    }
    pub fn diagnostic(&self) -> Option<&Ready> {
        self.ready.as_ref()
    }
    /// Explicit trusted fixture execution only. No implicit retry, even after a crash/timeout.
    pub fn evaluate(&mut self, source: &str) -> Result<Output, Error> {
        if self.child.is_none() {
            return Err(Error::Closed);
        }
        if source.len() > protocol::MAX_SOURCE {
            return Err(Error::SourceQuota);
        }
        if self.seq > protocol::MAX_TURNS {
            return Err(Error::TurnQuota);
        }
        match self.exchange(
            Command::Eval {
                source: source.into(),
            },
            self.budgets.request,
        ) {
            Ok(Answer::Value { output }) => {
                // The worker is an IPC peer, not the authority for output sizing.
                if let Output::Json(value) = &output
                    && serde_json::to_vec(value).map_or(true, |bytes| bytes.len() > 64 * 1024)
                {
                    self.terminate();
                    return Err(Error::Protocol);
                }
                Ok(output)
            }
            Ok(Answer::Failed { fault }) => {
                self.terminate();
                Err(Error::Remote(fault))
            }
            Ok(_) => {
                self.terminate();
                Err(Error::Protocol)
            }
            Err(e) => Err(e),
        }
    }
    pub(crate) fn exchange(
        &mut self,
        command: Command,
        timeout: Duration,
    ) -> Result<Answer, Error> {
        if self.cancel.cancelled() {
            self.terminate();
            return Err(Error::Cancelled);
        }
        let start = Instant::now();
        let seq = self.seq.checked_add(1).ok_or(Error::TurnQuota)?;
        let req = Request {
            version: VERSION,
            token: self.token.clone(),
            seq,
            command,
        };
        let bytes = protocol::frame(&req).map_err(|_| Error::Protocol)?;
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => {
                    self.terminate();
                    return Err(Error::WorkerExited);
                }
                Ok(None) => {}
            }
        } else {
            return Err(Error::Closed);
        }
        if self
            .tx
            .as_ref()
            .ok_or(Error::Closed)?
            .try_send(bytes)
            .is_err()
        {
            self.terminate();
            return Err(Error::WorkerExited);
        }
        self.seq = seq;
        let reply = loop {
            if self.cancel.cancelled() {
                self.terminate();
                return Err(Error::Cancelled);
            }
            let Some(remaining) = timeout.checked_sub(start.elapsed()) else {
                self.terminate();
                return Err(Error::Timeout);
            };
            if remaining.is_zero() {
                self.terminate();
                return Err(Error::Timeout);
            }
            match self
                .rx
                .as_ref()
                .ok_or(Error::Closed)?
                .recv_timeout(remaining.min(Duration::from_millis(20)))
            {
                Err(RecvTimeoutError::Timeout) => continue,
                reply => break reply,
            }
        };
        if self.cancel.cancelled() {
            self.terminate();
            return Err(Error::Cancelled);
        }
        if start.elapsed() > timeout {
            self.terminate();
            return Err(Error::Timeout);
        }
        match reply {
            Ok(Event::Response(r))
                if r.version == VERSION && r.token == self.token && r.seq == seq =>
            {
                Ok(r.answer)
            }
            Ok(Event::Response(_)) | Ok(Event::Protocol) => {
                self.terminate();
                Err(Error::Protocol)
            }
            Ok(Event::Exited) | Err(RecvTimeoutError::Disconnected) => {
                self.terminate();
                Err(Error::WorkerExited)
            }
            Err(RecvTimeoutError::Timeout) => {
                self.terminate();
                Err(Error::Timeout)
            }
        }
    }
    /// Drop/close always owns and reaps this exact worker. No silently reusing failed sessions.
    pub fn close(mut self) -> Result<(), Error> {
        if self.child.is_none() {
            return Ok(());
        }
        let result = self.exchange(Command::Stop {}, self.budgets.request);
        self.terminate();
        match result {
            Ok(Answer::Closed {}) => Ok(()),
            Ok(_) => Err(Error::Protocol),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn terminate(&mut self) {
        // Drop channels first so even a worker flooding stdout cannot leave a join blocked on send.
        self.tx.take();
        self.rx.take();
        if let Some(job) = self.job.take() {
            job.terminate();
            // The owned handle leaves scope here before direct-child cleanup.
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        self.workdir.take();
    }
}
impl Drop for Renderer {
    fn drop(&mut self) {
        self.terminate()
    }
}
fn write_loop(mut pipe: impl Write, requests: Receiver<Vec<u8>>, events: SyncSender<Event>) {
    while let Ok(bytes) = requests.recv() {
        if pipe.write_all(&bytes).and_then(|_| pipe.flush()).is_err() {
            let _ = events.send(Event::Exited);
            break;
        }
    }
}
fn read_loop(mut pipe: impl Read, events: SyncSender<Event>) {
    loop {
        let event = match protocol::read_frame::<Response>(&mut pipe) {
            Ok(Some(r)) => Event::Response(r),
            Ok(None) => {
                let _ = events.send(Event::Exited);
                break;
            }
            Err(_) => {
                let _ = events.send(Event::Protocol);
                break;
            }
        };
        if events.send(event).is_err() {
            break;
        }
    }
}
