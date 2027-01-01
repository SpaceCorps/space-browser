//! Trusted bundled fixture worker. Only bounded stdin/stdout IPC; no file/URL requests or native calls.
use crate::protocol::*;
use space_browser::html::{self, ScanMode};
use space_browser_js::{Limits, Realm};
use std::{
    io::{self, Read, Write},
    time::Duration,
};

fn diagnostics() -> Ready {
    let env = std::env::vars_os().map(|(key, _)| key).collect::<Vec<_>>();
    // Some supported Windows launches may supply the system directory variable; never pass other
    // parent environment variables, and never expose any value or variable names in IPC output.
    let unexpected = env
        .iter()
        .any(|key| !cfg!(windows) || key.to_string_lossy().to_ascii_lowercase() != "systemroot");
    let empty_cwd = std::fs::read_dir(".")
        .map(|mut d| d.next().is_none())
        .unwrap_or(false);
    Ready {
        pid: std::process::id(),
        environment_keys: env.len(),
        unexpected_environment: unexpected,
        empty_cwd,
    }
}
/// Host-only trusted fixture startup. Unexpected frames terminate worker instead of resynchronizing.
pub fn serve(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    let diagnostic = diagnostics();
    if diagnostic.unexpected_environment || !diagnostic.empty_cwd {
        return Err(io::Error::other("worker ambient environment refused"));
    }
    let first =
        read_frame::<Request>(&mut input)?.ok_or_else(|| io::Error::other("missing init"))?;
    let Request {
        version,
        token,
        seq,
        command,
    } = first;
    if version != VERSION || seq != 1 {
        return Err(io::Error::other("invalid init sequence"));
    }
    let key = token
        .key()
        .ok_or_else(|| io::Error::other("invalid document identity"))?;
    if matches!(&command, Command::InitInteractive {}) {
        if token.fixture != COUNTER_FIXTURE {
            return Err(io::Error::other("unknown bundled fixture"));
        }
        return crate::interactive::serve_interactive(input, output, token, key, diagnostic);
    }
    let Command::Init { html, turn_ms } = command else {
        return Err(io::Error::other("init required"));
    };
    if html.len() > MAX_HTML || !(1..=2000).contains(&turn_ms) {
        return Err(io::Error::other("init bounds"));
    }
    let doc = html::parse(
        html.as_bytes(),
        html::Limits {
            max_input_bytes: MAX_HTML,
            max_token_bytes: 16 * 1024,
            max_nodes: 4096,
            max_depth: 64,
            max_dom_bytes: 256 * 1024,
            ..Default::default()
        },
        ScanMode::Auto,
    )
    .map_err(|_| io::Error::other("fixture parse refused"))?;
    let limits = Limits {
        source_bytes: MAX_SOURCE,
        turn: Duration::from_millis(turn_ms),
        ..Default::default()
    };
    let mut realm = match Realm::new_fixture(key.clone(), &doc, limits) {
        Ok(r) => r,
        Err(e) => {
            write_frame(
                &mut output,
                &Response {
                    version: VERSION,
                    token,
                    seq,
                    answer: Answer::Failed { fault: e.into() },
                },
            )?;
            return Ok(());
        }
    };
    let mut expected = 2u64;
    write_frame(
        &mut output,
        &Response {
            version: VERSION,
            token: token.clone(),
            seq: 1,
            answer: Answer::Ready {
                diagnostics: diagnostic,
            },
        },
    )?;
    while let Some(req) = read_frame::<Request>(&mut input)? {
        if req.version != VERSION
            || req.token != token
            || req.seq != expected
            || req.seq > MAX_TURNS + 2
        {
            return Err(io::Error::other("stale/invalid request"));
        }
        expected += 1;
        let (answer, exit) = match req.command {
            Command::Eval { source } => {
                if source.len() > MAX_SOURCE {
                    return Err(io::Error::other("source bounds"));
                }
                match realm.evaluate(&key, &source) {
                    Ok(v) => (Answer::Value { output: v.into() }, false),
                    Err(e) => (Answer::Failed { fault: e.into() }, true),
                }
            }
            Command::Stop {} => (Answer::Closed {}, true),
            Command::Init { .. } | Command::InitInteractive {} | Command::FixtureClick { .. } => {
                return Err(io::Error::other("command not allowed in immutable mode"));
            }
        };
        write_frame(
            &mut output,
            &Response {
                version: VERSION,
                token: token.clone(),
                seq: req.seq,
                answer,
            },
        )?;
        if exit {
            break;
        }
    }
    Ok(())
}
