//! Explicit in-memory function preparation for trusted fixture programs only.
//! No replacement for general script evaluation, on-disk cache or bytecode deserialization.
use super::{CallbackId, DocumentKey, Error, Origin, Realm, ResultValue};
use rquickjs::Function;
use serde_json::Value;
use std::time::{Duration, Instant};

/// One bounded observation; engine heap usage is not process RSS or a CPU cycle count.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct TurnSample {
    pub wall: Duration,
    pub engine_heap_before: i64,
    pub engine_heap_after: i64,
}

/// A host-owned handle to the exact function object prepared in its original realm.
/// Preparation evaluates the exact source once. It may have observable side effects;
/// ordinary script evaluation is deliberately never replaced, cached or deduplicated.
/// The function retains its lexical state, as in ordinary JS. Drop the whole realm or
/// explicitly release the handle when no longer needed; the shared callback quota applies.
#[derive(Debug)]
pub struct FixtureFunction {
    key: DocumentKey,
    id: CallbackId,
    source: Box<str>,
    sample: TurnSample,
}
impl FixtureFunction {
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn preparation(&self) -> TurnSample {
        self.sample
    }
}
impl Realm {
    fn fixture_only(&self, key: &DocumentKey) -> Result<(), Error> {
        self.verify(key)?;
        if !matches!(key.origin(), Origin::Fixture(_)) {
            return Err(Error::Identity);
        }
        Ok(())
    }
    fn heap_bytes(&self) -> i64 {
        self.runtime.memory_usage().memory_used_size
    }

    /// Execute exact approved fixture script bytes and discard completion value, like a content
    /// script statement. Engine quotas/poisoning still apply; no dynamic host capability is added.
    pub fn evaluate_fixture_script(
        &mut self,
        key: &DocumentKey,
        source: &str,
    ) -> Result<(), Error> {
        self.fixture_only(key)?;
        if source.len() > self.limits.source_bytes {
            return Err(Error::SourceQuota);
        }
        self.run(key, |ctx| {
            ctx.eval::<(), _>(source)?;
            Ok(())
        })
    }
    /// Prepare exactly one function expression from a trusted fixture. This is not a cache of
    /// script results: repeated calls execute the same retained function, including side effects.
    /// A function-producing expression is intentionally evaluated once; its result must be a
    /// real JS function. The caller must not substitute this API for repeated arbitrary eval.
    pub fn prepare_fixture_function(
        &mut self,
        key: &DocumentKey,
        source: &str,
    ) -> Result<FixtureFunction, Error> {
        self.fixture_only(key)?;
        if source.is_empty() || source.len() > self.limits.source_bytes {
            return Err(Error::SourceQuota);
        }
        let before = self.heap_bytes();
        let start = Instant::now();
        let callbacks = self.callbacks.clone();
        let id = self.run(key, |ctx| {
            let function: Function = ctx.eval(source)?;
            callbacks.retain(&ctx, function)
        })?;
        let wall = start.elapsed();
        let after = self.heap_bytes();
        Ok(FixtureFunction {
            key: key.clone(),
            id,
            source: source.into(),
            sample: TurnSample {
                wall,
                engine_heap_before: before,
                engine_heap_after: after,
            },
        })
    }

    /// Invoke only within the exact originating fixture generation and runtime namespace.
    /// Existing callback argument/result caps, turn deadline and poisoning remain authoritative.
    pub fn invoke_fixture_function(
        &mut self,
        key: &DocumentKey,
        function: &FixtureFunction,
        input: &Value,
    ) -> Result<(ResultValue, TurnSample), Error> {
        self.fixture_only(key)?;
        if key != &function.key {
            return Err(Error::StaleDocument);
        }
        let before = self.heap_bytes();
        let start = Instant::now();
        let result = self.invoke_callback(key, function.id, input)?;
        let wall = start.elapsed();
        let after = self.heap_bytes();
        Ok((
            result,
            TurnSample {
                wall,
                engine_heap_before: before,
                engine_heap_after: after,
            },
        ))
    }

    /// Release the exact retained function; a stale/foreign handle cannot evict another object.
    pub fn release_fixture_function(
        &mut self,
        key: &DocumentKey,
        function: FixtureFunction,
    ) -> Result<bool, Error> {
        self.fixture_only(key)?;
        if key != &function.key {
            return Err(Error::StaleDocument);
        }
        self.remove_callback(key, function.id)
    }
}
