//! Bounded, versioned fixture-only protocol. No host paths, secrets, URLs or browser permissions.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use space_browser_js::{DocumentKey, Origin};
use std::io::{self, Read, Write};

pub const VERSION: u16 = 1;
pub const MAX_FRAME: usize = 512 * 1024;
pub const MAX_HTML: usize = 64 * 1024;
pub const MAX_SOURCE: usize = 64 * 1024;
pub const MAX_TURNS: u64 = 128;
pub const INTERACTIVE_TURNS: u64 = 32;
pub const MAX_RECEIPT: usize = 128 * 1024;
/// The only interactive document accepted by both compiled host and worker.
pub const COUNTER_FIXTURE: &str = "bundled-counter-v1";
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextEdit {
    pub node: u32,
    pub expected: String,
    pub replacement: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Token {
    pub frame: u64,
    pub navigation: u64,
    pub fixture: String,
    pub session: u64,
}
impl Token {
    pub fn key(&self) -> Option<DocumentKey> {
        if self.session == 0 {
            return None;
        };
        DocumentKey::new(
            self.frame,
            self.navigation,
            Origin::fixture(&self.fixture).ok()?,
        )
        .ok()
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u16,
    pub token: Token,
    pub seq: u64,
    pub command: Command,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Init { html: String, turn_ms: u64 },
    Eval { source: String },
    InitInteractive {},
    FixtureClick { revision: u64, node: u32 },
    Stop {},
}
#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    Identity,
    Limits,
    SourceQuota,
    ResultQuota,
    DomQuota,
    Script,
    UnsupportedValue,
    PendingJobs,
    Deadline,
    Cancelled,
    Poisoned,
    Engine,
}
impl From<space_browser_js::Error> for Fault {
    fn from(e: space_browser_js::Error) -> Self {
        use space_browser_js::Error as E;
        match e {
            E::Identity | E::StaleDocument => Self::Identity,
            E::InvalidLimits => Self::Limits,
            E::SourceQuota => Self::SourceQuota,
            E::ResultQuota => Self::ResultQuota,
            E::DomQuota => Self::DomQuota,
            E::Script => Self::Script,
            E::UnsupportedValue => Self::UnsupportedValue,
            E::PendingJobs => Self::PendingJobs,
            E::Deadline => Self::Deadline,
            E::Cancelled => Self::Cancelled,
            E::Poisoned => Self::Poisoned,
            E::Engine | E::CallbackQuota | E::UnknownCallback => Self::Engine,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Output {
    Undefined {},
    Json(Value),
}
impl From<space_browser_js::ResultValue> for Output {
    fn from(v: space_browser_js::ResultValue) -> Self {
        match v {
            space_browser_js::ResultValue::Undefined => Self::Undefined {},
            space_browser_js::ResultValue::Json(v) => Self::Json(v),
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    pub pid: u32,
    pub environment_keys: usize,
    pub unexpected_environment: bool,
    pub empty_cwd: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u16,
    pub token: Token,
    pub seq: u64,
    pub answer: Answer,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Ready { diagnostics: Ready },
    Value { output: Output },
    InteractiveReady { diagnostics: Ready },
    TextReceipt { revision: u64, edits: Vec<TextEdit> },
    Failed { fault: Fault },
    Closed {},
}

/// Refuse the length prefix before allocation and cap serialized bytes on write as well.
pub fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<Option<T>> {
    let mut header = [0u8; 4];
    match reader.read(&mut header[..1])? {
        0 => return Ok(None),
        1 => {}
        _ => unreachable!(),
    };
    reader.read_exact(&mut header[1..])?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(io::Error::other("invalid frame size"));
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| io::Error::other("invalid frame data"))
}
pub fn frame<T: Serialize>(message: &T) -> io::Result<Vec<u8>> {
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self
                .0
                .len()
                .checked_add(buf.len())
                .is_none_or(|n| n > MAX_FRAME + 4)
            {
                return Err(io::Error::other("frame size limit"));
            }
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut data = Bounded(vec![0; 4]);
    serde_json::to_writer(&mut data, message)
        .map_err(|_| io::Error::other("frame size or serialization"))?;
    let len = (data.0.len() - 4) as u32;
    data.0[..4].copy_from_slice(&len.to_le_bytes());
    Ok(data.0)
}
pub fn write_frame<T: Serialize>(writer: &mut impl Write, message: &T) -> io::Result<()> {
    let bytes = frame(message)?;
    writer.write_all(&bytes)?;
    writer.flush()
}
