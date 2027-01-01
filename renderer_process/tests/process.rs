use serde_json::json;
use space_browser_renderer_process::{
    Budgets, Error, Fixture, Policy, Renderer,
    protocol::{self, Answer, Command, MAX_FRAME, Output, Request, Response, Token, VERSION},
};
use std::{
    io::{Cursor, Write},
    path::Path,
    process::{Command as ProcessCommand, Stdio},
    time::{Duration, Instant},
};
fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_space-browser-renderer-worker"))
}
fn fixture(nav: u64) -> Fixture {
    Fixture{frame:1,navigation:nav,name:"local-test".into(),html:"<main id='summary'>Fixture <b>text</b></main><script>globalThis.autoExecuted=true</script>".into()}
}
fn spawn(nav: u64, b: Budgets) -> Renderer {
    Renderer::spawn(exe(), fixture(nav), Policy::TrustedLocalFixture, b).unwrap()
}
#[test]
fn actual_worker_offline_dom_and_persistent_context_fresh_navigation() {
    let mut first = spawn(1, Budgets::default());
    let diagnostics = first.diagnostic().unwrap();
    assert_eq!(Some(diagnostics.pid), first.pid());
    assert!(diagnostics.empty_cwd);
    assert!(!diagnostics.unexpected_environment);
    assert!(diagnostics.environment_keys <= 1);
    #[cfg(windows)]
    assert!(first.containment_applied());
    assert_eq!(first.evaluate("[document.getElementById('summary').textContent,typeof autoExecuted,typeof fetch,typeof require,typeof process,typeof std,typeof os]").unwrap(),Output::Json(json!(["Fixture text","undefined","undefined","undefined","undefined","undefined","undefined"])));
    assert_eq!(
        first.evaluate("let n=5; n+=2").unwrap(),
        Output::Json(json!(7))
    );
    assert_eq!(first.evaluate("n+1").unwrap(), Output::Json(json!(8)));
    first.close().unwrap();
    let mut second = spawn(2, Budgets::default());
    assert_eq!(
        second.evaluate("typeof n").unwrap(),
        Output::Json(json!("undefined"))
    );
    second.close().unwrap();
}
#[test]
fn hostile_site_request_fails_before_process_or_path_access() {
    assert!(matches!(
        Renderer::spawn(
            Path::new("nonexistent-worker"),
            fixture(1),
            Policy::HostileSite,
            Budgets::default()
        ),
        Err(Error::UnsupportedSandbox)
    ));
}
#[test]
fn broker_timeout_kills_exact_renderer_and_new_navigation_recovers() {
    let mut r = spawn(
        1,
        Budgets {
            request: Duration::from_millis(70),
            engine_turn: Duration::from_secs(2),
        },
    );
    let start = Instant::now();
    assert_eq!(r.evaluate("while(true) {}"), Err(Error::Timeout));
    assert!(start.elapsed() < Duration::from_secs(4));
    assert_eq!(r.pid(), None);
    assert_eq!(r.evaluate("2+2"), Err(Error::Closed));
    let mut recovered = spawn(2, Budgets::default());
    assert_eq!(recovered.evaluate("2+2").unwrap(), Output::Json(json!(4)));
    recovered.close().unwrap();
}
#[test]
fn engine_error_terminates_session_and_does_not_retry() {
    let mut r = spawn(1, Budgets::default());
    assert!(matches!(
        r.evaluate("throw new Error('do not expose this')"),
        Err(Error::Remote(_))
    ));
    assert_eq!(r.pid(), None);
    assert_eq!(r.evaluate("1"), Err(Error::Closed));
}
#[test]
fn broker_rejects_oversize_source_without_consuming_sequence() {
    let mut r = spawn(1, Budgets::default());
    assert_eq!(
        r.evaluate(&"a".repeat(protocol::MAX_SOURCE + 1)),
        Err(Error::SourceQuota)
    );
    assert_eq!(r.evaluate("1+2").unwrap(), Output::Json(json!(3)));
    r.close().unwrap();
}
#[test]
fn strict_bounded_frame_reader_and_writer() {
    let huge = (MAX_FRAME as u32 + 1).to_le_bytes();
    assert!(protocol::read_frame::<Request>(&mut Cursor::new(huge)).is_err());
    assert!(protocol::read_frame::<Request>(&mut Cursor::new([0, 0, 0, 0])).is_err());
    assert!(protocol::read_frame::<Request>(&mut Cursor::new([1, 0])).is_err());
    let malformed = b"not json";
    let mut wire = (malformed.len() as u32).to_le_bytes().to_vec();
    wire.extend_from_slice(malformed);
    assert!(protocol::read_frame::<Request>(&mut Cursor::new(wire)).is_err());
    assert!(protocol::frame(&"x".repeat(MAX_FRAME + 1)).is_err());
    let unknown=br#"{"version":1,"token":{"frame":1,"navigation":1,"fixture":"local","session":1},"seq":1,"command":{"kind":"stop","host_path":"forbidden"}}"#;
    let mut wire = (unknown.len() as u32).to_le_bytes().to_vec();
    wire.extend_from_slice(unknown);
    assert!(protocol::read_frame::<Request>(&mut Cursor::new(wire)).is_err());
}
#[test]
fn actual_worker_rejects_wrong_document_token_before_eval() {
    raw_worker_rejects(false, false);
}
#[test]
fn actual_bundled_mode_refuses_arbitrary_eval_and_replay() {
    raw_worker_rejects(true, false);
    raw_worker_rejects(true, true);
}
fn raw_worker_rejects(interactive: bool, replay: bool) {
    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir(&self.0);
        }
    }
    let dir = std::env::temp_dir().join(format!(
        "space-browser-worker-protocol-{}-{interactive}-{replay}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let dir = Dir(dir);
    struct Owned(std::process::Child);
    impl Drop for Owned {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut command = ProcessCommand::new(exe());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = Owned(
        command
            .arg("--trusted-fixture-worker")
            .env_clear()
            .current_dir(&dir.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let (mut wr, mut rd) = (
        child.0.stdin.take().unwrap(),
        child.0.stdout.take().unwrap(),
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for _ in 0..2 {
            let result = protocol::read_frame::<Response>(&mut rd);
            if tx.send(result).is_err() {
                break;
            }
        }
    });
    let token = Token {
        frame: 1,
        navigation: 1,
        fixture: if interactive {
            protocol::COUNTER_FIXTURE
        } else {
            "local"
        }
        .into(),
        session: 1,
    };
    protocol::write_frame(
        &mut wr,
        &Request {
            version: VERSION,
            token: token.clone(),
            seq: 1,
            command: if interactive {
                Command::InitInteractive {}
            } else {
                Command::Init {
                    html: "<p>test</p>".into(),
                    turn_ms: 500,
                }
            },
        },
    )
    .unwrap();
    let reply = rx
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap()
        .unwrap();
    if interactive {
        assert!(matches!(reply.answer, Answer::InteractiveReady { .. }));
    } else {
        assert!(matches!(reply.answer, Answer::Ready { .. }));
    }
    let mut stale = token;
    if !interactive {
        stale.navigation = 2;
    }
    protocol::write_frame(
        &mut wr,
        &Request {
            version: VERSION,
            token: stale,
            seq: if replay { 1 } else { 2 },
            command: if replay {
                Command::FixtureClick {
                    revision: 0,
                    node: 1,
                }
            } else {
                Command::Eval {
                    source: "2+2".into(),
                }
            },
        },
    )
    .unwrap();
    wr.flush().unwrap();
    drop(wr);
    assert!(
        rx.recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .is_none()
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(!status.success());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "worker failed to exit after refusing stale token"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    reader.join().unwrap();
}
#[cfg(windows)]
#[test]
fn actual_unexpected_worker_crash_is_reaped_then_fresh_worker_recovers() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
    };
    let mut r = spawn(1, Budgets::default());
    let pid = r.pid().unwrap();
    assert!(r.containment_applied());
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    assert!(!handle.is_null());
    assert_ne!(unsafe { TerminateProcess(handle, 31) }, 0);
    unsafe { CloseHandle(handle) };
    assert_eq!(r.evaluate("2+2"), Err(Error::WorkerExited));
    assert_eq!(r.pid(), None);
    let mut recovered = spawn(2, Budgets::default());
    assert_eq!(recovered.evaluate("3+3").unwrap(), Output::Json(json!(6)));
    recovered.close().unwrap();
}

#[cfg(windows)]
#[test]
fn host_close_reaps_worker_on_actual_windows_process_handle() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let r = spawn(1, Budgets::default());
    let pid = r.pid().unwrap();
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    assert!(!handle.is_null());
    r.close().unwrap();
    let mut code = 259u32;
    let success = unsafe { GetExitCodeProcess(handle, &mut code) };
    unsafe { CloseHandle(handle) };
    assert_ne!(success, 0);
    assert_ne!(code, 259, "worker still active after broker close");
}
#[test]
fn actual_worker_refuses_ambient_injected_environment() {
    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir(&self.0);
        }
    }
    let path =
        std::env::temp_dir().join(format!("space-browser-worker-env-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let dir = Dir(path);
    let mut command = ProcessCommand::new(exe());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .arg("--trusted-fixture-worker")
        .env_clear()
        .env("SPACE_BROWSER_PARITY_TEST_CANARY", "synthetic-only")
        .current_dir(&dir.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(
        status.is_some_and(|s| !s.success()),
        "worker accepted extra environment or hung"
    );
}
#[test]
fn actual_worker_rejects_oversize_engine_result_and_is_reaped() {
    let mut r = spawn(1, Budgets::default());
    assert_eq!(
        r.evaluate("'x'.repeat(70000)"),
        Err(Error::Remote(protocol::Fault::ResultQuota))
    );
    assert_eq!(r.pid(), None);
}

#[test]
fn navigation_cancel_kills_active_worker_without_affecting_new_navigation() {
    let mut r = spawn(
        1,
        Budgets {
            request: Duration::from_secs(3),
            engine_turn: Duration::from_secs(2),
        },
    );
    let flag = r.cancellation();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        flag.cancel()
    });
    let start = Instant::now();
    assert_eq!(r.evaluate("while(true) {}"), Err(Error::Cancelled));
    thread.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(4));
    assert_eq!(r.pid(), None);
    let mut fresh = spawn(2, Budgets::default());
    assert_eq!(fresh.evaluate("1+7").unwrap(), Output::Json(json!(8)));
    fresh.close().unwrap();
}

fn painted_text(
    renderer: &space_browser_renderer_process::InteractiveRenderer,
    label: &str,
) -> (i32, i32) {
    use space_browser::layout::DrawKind;
    let list = renderer.display_list();
    for command in list.commands() {
        if let DrawKind::Text { content, .. } = command.kind
            && list.text(content) == Some(label)
        {
            return (
                command.rect.x + (command.rect.width / 2) as i32,
                command.rect.y + (command.rect.height / 2) as i32,
            );
        }
    }
    panic!("expected actual painted fixture text {label}");
}
#[test]
fn actual_bundled_interactive_worker_updates_authoritative_native_paint() {
    use space_browser::layout::{Scroll, Viewport};
    use space_browser_renderer_process::InteractiveRenderer;
    let mut r = InteractiveRenderer::spawn(
        exe(),
        1,
        1,
        Policy::TrustedLocalFixture,
        Viewport {
            width: 640,
            height: 480,
        },
    )
    .unwrap();
    painted_text(&r, "Count 0");
    let press = painted_text(&r, "Increment");
    let first_stamp = r.paint_stamp(Scroll::default());
    assert!(!r.click(first_stamp, press, (-1, -1)).unwrap());
    assert_eq!(r.revision(), 0);
    assert!(r.click(first_stamp, press, press).unwrap());
    painted_text(&r, "Count 1");
    let press = painted_text(&r, "Increment");
    assert!(
        r.click(r.paint_stamp(Scroll::default()), press, press)
            .unwrap()
    );
    painted_text(&r, "Count 2");
    let fail = painted_text(&r, "Fail test");
    assert!(matches!(
        r.click(r.paint_stamp(Scroll::default()), fail, fail),
        Err(Error::Remote(_))
    ));
    assert_eq!(r.pid(), None);
    assert_eq!(r.revision(), 2);
    painted_text(&r, "Count 2");
    let mut fresh = InteractiveRenderer::spawn(
        exe(),
        1,
        2,
        Policy::TrustedLocalFixture,
        Viewport {
            width: 640,
            height: 480,
        },
    )
    .unwrap();
    painted_text(&fresh, "Count 0");
    assert_eq!(fresh.click(first_stamp, press, press), Err(Error::Protocol));
    assert_eq!(fresh.pid(), None);
    assert_eq!(fresh.revision(), 0);
    painted_text(&fresh, "Count 0");
    let mut same_navigation = InteractiveRenderer::spawn(
        exe(),
        1,
        1,
        Policy::TrustedLocalFixture,
        Viewport {
            width: 640,
            height: 480,
        },
    )
    .unwrap();
    let press = painted_text(&same_navigation, "Increment");
    assert_eq!(
        same_navigation.click(first_stamp, press, press),
        Err(Error::Protocol)
    );
    assert_eq!(same_navigation.pid(), None);
    assert_eq!(same_navigation.revision(), 0);
    painted_text(&same_navigation, "Count 0");
}
#[test]
fn bundled_interactive_same_session_stale_paint_stamp_rejected() {
    use space_browser::layout::{Scroll, Viewport};
    use space_browser_renderer_process::InteractiveRenderer;
    let mut r = InteractiveRenderer::spawn(
        exe(),
        1,
        1,
        Policy::TrustedLocalFixture,
        Viewport {
            width: 640,
            height: 480,
        },
    )
    .unwrap();
    let old_stamp = r.paint_stamp(Scroll::default());
    let press = painted_text(&r, "Increment");
    assert!(r.click(old_stamp, press, press).unwrap());
    assert_eq!(r.click(old_stamp, press, press), Err(Error::Protocol));
    assert_eq!(r.pid(), None);
    assert_eq!(r.revision(), 1);
    painted_text(&r, "Count 1");
}
#[test]
fn bundled_interactive_cancellation_and_hostile_refusal() {
    use space_browser::layout::{Scroll, Viewport};
    use space_browser_renderer_process::InteractiveRenderer;
    let vp = Viewport {
        width: 640,
        height: 480,
    };
    assert!(matches!(
        InteractiveRenderer::spawn(Path::new("nonexistent"), 1, 1, Policy::HostileSite, vp),
        Err(Error::UnsupportedSandbox)
    ));
    let mut r = InteractiveRenderer::spawn(exe(), 1, 1, Policy::TrustedLocalFixture, vp).unwrap();
    let press = painted_text(&r, "Increment");
    r.cancellation().cancel();
    assert_eq!(
        r.click(r.paint_stamp(Scroll::default()), press, press),
        Err(Error::Cancelled)
    );
    assert_eq!(r.pid(), None);
    painted_text(&r, "Count 0");
}

#[test]
fn bundled_event_cap_closes_worker_without_losing_paint() {
    use space_browser::layout::{Scroll, Viewport};
    use space_browser_renderer_process::InteractiveRenderer;
    let mut r = InteractiveRenderer::spawn(
        exe(),
        1,
        1,
        Policy::TrustedLocalFixture,
        Viewport {
            width: 640,
            height: 480,
        },
    )
    .unwrap();
    for _ in 0..protocol::INTERACTIVE_TURNS {
        let press = painted_text(&r, "Increment");
        assert!(
            r.click(r.paint_stamp(Scroll::default()), press, press)
                .unwrap()
        );
    }
    let press = painted_text(&r, "Increment");
    assert_eq!(
        r.click(r.paint_stamp(Scroll::default()), press, press),
        Err(Error::TurnQuota)
    );
    assert_eq!(r.pid(), None);
    painted_text(&r, "Count 32");
}
