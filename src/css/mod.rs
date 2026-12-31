//! A bounded author CSS subset over the existing compact HTML arena. No renderer or resource fetch.
mod cascade;
mod selectors;
mod syntax;

pub use cascade::{Property, StyleTable, compute};
pub use selectors::Specificity;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_source_bytes: usize,
    pub max_tokens: usize,
    pub max_token_bytes: usize,
    pub max_rules: usize,
    pub max_selectors: usize,
    pub max_declarations: usize,
    pub max_selector_parts: usize,
    pub max_simple_selectors: usize,
    pub max_match_work: usize,
    pub max_value_bytes: usize,
    pub max_styles: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_source_bytes: 4 * 1024 * 1024,
            max_tokens: 300_000,
            max_token_bytes: 64 * 1024,
            max_rules: 20_000,
            max_selectors: 40_000,
            max_declarations: 120_000,
            max_selector_parts: 32,
            max_simple_selectors: 64,
            max_match_work: 80_000_000,
            max_value_bytes: 4 * 1024 * 1024,
            max_styles: 100_000,
        }
    }
}
impl Limits {
    fn validate(self) -> Result<Self, Error> {
        if self.max_source_bytes == 0
            || self.max_tokens == 0
            || self.max_token_bytes == 0
            || self.max_rules == 0
            || self.max_selectors == 0
            || self.max_declarations == 0
            || !(1..=64).contains(&self.max_selector_parts)
            || self.max_simple_selectors == 0
            || self.max_match_work == 0
            || self.max_value_bytes == 0
            || self.max_styles == 0
            || self.max_styles >= u32::MAX as usize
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
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLimits => write!(f, "invalid CSS limits"),
            Self::Limit(s) => write!(f, "CSS resource limit: {s}"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub source_bytes: usize,
    pub tokens: usize,
    pub rules: usize,
    pub selectors: usize,
    pub indexed_selectors: usize,
    pub candidate_checks: usize,
    pub matched_selectors: usize,
    pub declarations: usize,
    pub ignored_rules: usize,
    pub ignored_declarations: usize,
    pub skipped_at_rules: usize,
    pub skipped_style_elements: usize,
    pub syntax_recoveries: usize,
    pub inline_styles: usize,
    pub match_work: usize,
    pub styled_elements: usize,
    pub unique_styles: usize,
    pub unique_values: usize,
}
struct Budget {
    limits: Limits,
    stats: Stats,
}
impl Budget {
    fn new(limits: Limits) -> Result<Self, Error> {
        Ok(Self {
            limits: limits.validate()?,
            stats: Stats::default(),
        })
    }
    fn charge(
        counter: &mut usize,
        n: usize,
        limit: usize,
        kind: &'static str,
    ) -> Result<(), Error> {
        *counter = counter
            .checked_add(n)
            .filter(|v| *v <= limit)
            .ok_or(Error::Limit(kind))?;
        Ok(())
    }
    fn source(&mut self, n: usize) -> Result<(), Error> {
        Self::charge(
            &mut self.stats.source_bytes,
            n,
            self.limits.max_source_bytes,
            "source bytes",
        )
    }
    fn token(&mut self) -> Result<(), Error> {
        Self::charge(&mut self.stats.tokens, 1, self.limits.max_tokens, "tokens")
    }
    fn rule(&mut self) -> Result<(), Error> {
        Self::charge(&mut self.stats.rules, 1, self.limits.max_rules, "rules")
    }
    fn selector(&mut self, n: usize) -> Result<(), Error> {
        Self::charge(
            &mut self.stats.selectors,
            n,
            self.limits.max_selectors,
            "selectors",
        )
    }
    fn declaration(&mut self, n: usize) -> Result<(), Error> {
        Self::charge(
            &mut self.stats.declarations,
            n,
            self.limits.max_declarations,
            "declarations",
        )
    }
    fn work(&mut self, n: usize) -> Result<(), Error> {
        Self::charge(
            &mut self.stats.match_work,
            n,
            self.limits.max_match_work,
            "selector/cascade work",
        )
    }
}
