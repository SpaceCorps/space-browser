//! Small positive numeric aspect-ratio subset. No calc(), auto+ratio, or
//! degenerate ratios. Bounds keep derived CSS pixel extents representable.
pub(crate) fn parse(value: &str) -> Option<f64> {
    let parse_number = |s: &str| {
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|&n| n.is_finite() && n > 0.0 && n <= 1_000_000.0)
    };
    let mut parts = value.split('/');
    let horizontal = parse_number(parts.next()?)?;
    let vertical = match parts.next() {
        Some(s) => parse_number(s)?,
        None => 1.0,
    };
    if parts.next().is_some() {
        return None;
    }
    let ratio = horizontal / vertical;
    (0.001..=1000.0).contains(&ratio).then_some(ratio)
}
