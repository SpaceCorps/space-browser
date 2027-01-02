//! A bounded author CSS subset over the existing compact HTML arena. No renderer or resource fetch.
pub(crate) mod aspect;
mod cascade;
pub mod gradient;
pub(crate) mod grid;
pub(crate) mod math;
mod selectors;
mod syntax;

pub use cascade::{
    AuthorSheetCache, CacheLimits, CacheOptions, CacheScope, CacheStats, LinkedStylesheet,
    MediaViewport, Property, StyleTable, compute, compute_cancellable, compute_linked,
    compute_linked_with_viewport, compute_with_viewport,
};
pub use selectors::Specificity;

/// Conservative attribute policy for an already authorized, credential-free same-origin
/// stylesheet transport. This does not authorize requests or relax host CSP/SRI checks.
/// Unknown values are rejected rather than relying on HTML's invalid-value default.
pub fn anonymous_stylesheet_attribute(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.is_empty() || v.eq_ignore_ascii_case("anonymous"))
}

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
    InvalidCacheScope,
    InvalidLinkedSheet,
    Cancelled,
    Limit(&'static str),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLimits => write!(f, "invalid CSS limits"),
            Self::InvalidCacheScope => write!(f, "invalid CSS cache scope"),
            Self::InvalidLinkedSheet => write!(f, "invalid linked stylesheet identity"),
            Self::Cancelled => write!(f, "CSS computation cancelled"),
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
/// Cooperative cancellation for an explicitly scoped style computation.
#[derive(Clone, Default)]
pub struct CancelToken(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Release)
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}
struct Budget {
    limits: Limits,
    stats: Stats,
    cancel: Option<CancelToken>,
    viewport: Option<MediaViewport>,
}
impl Budget {
    fn new(limits: Limits) -> Result<Self, Error> {
        Self::with_cancel(limits, None)
    }
    fn with_cancel(limits: Limits, cancel: Option<&CancelToken>) -> Result<Self, Error> {
        let budget = Self {
            limits: limits.validate()?,
            stats: Stats::default(),
            cancel: cancel.cloned(),
            viewport: None,
        };
        budget.check_cancel()?;
        Ok(budget)
    }
    fn check_cancel(&self) -> Result<(), Error> {
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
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
        self.check_cancel()?;
        Self::charge(
            &mut self.stats.source_bytes,
            n,
            self.limits.max_source_bytes,
            "source bytes",
        )
    }
    fn token(&mut self) -> Result<(), Error> {
        self.check_cancel()?;
        Self::charge(&mut self.stats.tokens, 1, self.limits.max_tokens, "tokens")
    }
    fn rule(&mut self) -> Result<(), Error> {
        self.check_cancel()?;
        Self::charge(&mut self.stats.rules, 1, self.limits.max_rules, "rules")
    }
    fn selector(&mut self, n: usize) -> Result<(), Error> {
        self.check_cancel()?;
        Self::charge(
            &mut self.stats.selectors,
            n,
            self.limits.max_selectors,
            "selectors",
        )
    }
    fn declaration(&mut self, n: usize) -> Result<(), Error> {
        self.check_cancel()?;
        Self::charge(
            &mut self.stats.declarations,
            n,
            self.limits.max_declarations,
            "declarations",
        )
    }
    fn work(&mut self, n: usize) -> Result<(), Error> {
        self.check_cancel()?;
        Self::charge(
            &mut self.stats.match_work,
            n,
            self.limits.max_match_work,
            "selector/cascade work",
        )
    }
}

/// Query the actual cascade selector engine with explicit bounded traversal and no attributes,
/// pseudos or escapes. Returned IDs follow arena/document construction order.
pub fn query_basic(
    doc: &crate::html::Document,
    selector: &str,
    max_results: usize,
) -> Result<Option<Vec<crate::html::NodeId>>, Error> {
    if selector.is_empty()
        || selector.len() > 256
        || max_results == 0
        || max_results > 256
        || !selector.bytes().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, b' ' | b'-' | b'_' | b'.' | b'#' | b'*' | b'>' | b',')
        })
    {
        return Ok(None);
    }
    let mut budget = Budget::new(Limits {
        max_source_bytes: 256,
        max_tokens: 256,
        max_selectors: 16,
        max_selector_parts: 8,
        max_simple_selectors: 32,
        max_match_work: 4_000_000,
        ..Limits::default()
    })?;
    let tokens = syntax::lex(selector, &mut budget)?;
    let Some(list) = selectors::parse_list(&tokens, &mut budget)? else {
        return Ok(None);
    };
    // Keep the existing restricted trusted query API unchanged: its input
    // allowlist excludes sibling combinators/structural pseudo-classes.
    let ctx = selectors::MatchContext {
        doc,
        siblings: None,
        class_attributes: None,
    };
    let mut result = Vec::new();
    for (index, node) in doc.nodes().iter().enumerate() {
        if !matches!(node.kind, crate::html::NodeKind::Element { .. }) {
            continue;
        }
        let id = crate::html::NodeId::from_index(index as u32).expect("bounded DOM index");
        for selector in &list {
            if selector.matches(&ctx, id, &mut budget)? {
                result.push(id);
                break;
            }
        }
        if result.len() == max_results {
            break;
        }
    }
    Ok(Some(result))
}

#[cfg(test)]
mod cache_cancellation_tests {
    use super::*;
    #[test]
    fn cooperative_cancel_is_observed_after_actual_budget_progress() {
        let token = CancelToken::new();
        let mut budget = Budget::with_cancel(Limits::default(), Some(&token)).unwrap();
        budget.work(5).unwrap();
        budget.token().unwrap();
        token.cancel();
        assert_eq!(budget.work(1), Err(Error::Cancelled));
        assert_eq!(budget.token(), Err(Error::Cancelled));
        assert_eq!(budget.stats.match_work, 5);
        assert_eq!(budget.stats.tokens, 1);
    }
}
