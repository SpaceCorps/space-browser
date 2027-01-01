//! Bounded fixed-size startup recovery. The caller must pass the current
//! queried client size, never the dimensions of a queued resize event.
use std::time::Duration;

pub(crate) const STARTUP_GRACE: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Ready,
    RequestFixed,
    Wait,
    Fatal,
}

#[derive(Default)]
pub(crate) struct FixedViewport {
    requested: bool,
    presented: bool,
}
impl FixedViewport {
    pub(crate) fn observe(&mut self, exact: bool, elapsed: Duration) -> Decision {
        if self.presented {
            return if exact {
                Decision::Ready
            } else {
                Decision::Fatal
            };
        }
        if elapsed >= STARTUP_GRACE {
            return Decision::Fatal;
        }
        if exact {
            return Decision::Ready;
        }
        if self.requested {
            return Decision::Wait;
        }
        self.requested = true;
        Decision::RequestFixed
    }
    pub(crate) fn mark_presented(&mut self) {
        self.presented = true;
    }
    pub(crate) fn has_presented(&self) -> bool {
        self.presented
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_requests_exact_size_once_and_waits_without_authorizing_paint() {
        let mut v = FixedViewport::default();
        assert_eq!(v.observe(false, Duration::ZERO), Decision::RequestFixed);
        assert_eq!(v.observe(false, Duration::from_secs(1)), Decision::Wait);
        assert_eq!(v.observe(true, Duration::from_secs(2)), Decision::Ready);
        v.mark_presented();
        assert!(v.has_presented());
        assert_eq!(v.observe(true, Duration::from_secs(4)), Decision::Ready);
        assert_eq!(v.observe(false, Duration::from_secs(4)), Decision::Fatal);
    }
    #[test]
    fn startup_deadline_is_fatal_even_if_size_arrives_late() {
        let mut v = FixedViewport::default();
        assert_eq!(v.observe(false, Duration::ZERO), Decision::RequestFixed);
        assert_eq!(v.observe(false, STARTUP_GRACE), Decision::Fatal);
        assert_eq!(v.observe(true, STARTUP_GRACE), Decision::Fatal);
    }
    #[test]
    fn exact_current_size_needs_no_request_and_later_mismatch_is_fatal() {
        let mut v = FixedViewport::default();
        assert_eq!(v.observe(true, Duration::ZERO), Decision::Ready);
        v.mark_presented();
        assert_eq!(v.observe(false, Duration::from_millis(1)), Decision::Fatal);
    }
}
