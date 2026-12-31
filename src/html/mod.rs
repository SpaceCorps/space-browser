//! Streaming HTML tokenizer and compact DOM foundation (deliberately not a conforming full browser parser).
pub mod dom;
mod entities;
pub mod tokenizer;

pub use dom::{Document, Node, NodeId, NodeKind, Parser, parse};
pub use tokenizer::{Attribute, Doctype, ScanMode, Stats, Token, Tokenizer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_token_bytes: usize,
    pub max_attributes: usize,
    pub text_chunk_bytes: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_dom_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 32 * 1024 * 1024,
            max_token_bytes: 256 * 1024,
            max_attributes: 256,
            text_chunk_bytes: 16 * 1024,
            max_nodes: 500_000,
            max_depth: 512,
            max_dom_bytes: 64 * 1024 * 1024,
        }
    }
}
impl Limits {
    pub fn validate(self) -> Result<Self, Error> {
        if self.max_input_bytes == 0
            || self.max_token_bytes == 0
            || self.max_attributes == 0
            || self.text_chunk_bytes < 4
            || self.max_nodes < 4
            || self.max_nodes > u32::MAX as usize
            || self.max_depth == 0
            || self.max_dom_bytes == 0
        {
            return Err(Error::InvalidLimits);
        }
        Ok(self)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidLimits,
    Limit(&'static str),
    Finished,
    Poisoned,
    Io(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLimits => write!(f, "invalid parser limits"),
            Self::Limit(kind) => write!(f, "HTML parser resource limit: {kind}"),
            Self::Finished => write!(f, "HTML stream already finished"),
            Self::Poisoned => write!(f, "HTML stream aborted after fatal error"),
            Self::Io(reason) => write!(f, "input error: {reason}"),
        }
    }
}
impl std::error::Error for Error {}
