//! Shared bounded track parser for the deliberately small static CSS grid path.
pub(crate) const MAX_COLUMNS: usize = 16;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Track {
    Px(f64),
    Percent(f64),
    Fraction(f64),
}
fn numeric(s: &str) -> Option<f64> {
    if s.is_empty() || s.len() > 32 {
        return None;
    }
    let v = s.parse::<f64>().ok()?;
    (v.is_finite() && (0.0..=16_000_000.0).contains(&v)).then_some(v)
}
fn simple(s: &str) -> Option<Track> {
    if s == "0" {
        return Some(Track::Px(0.0));
    }
    if let Some(v) = s.strip_suffix("px") {
        return Some(Track::Px(numeric(v)?));
    }
    if let Some(v) = s.strip_suffix('%') {
        return Some(Track::Percent(numeric(v)?));
    }
    if let Some(v) = s.strip_suffix("fr") {
        let v = numeric(v)?;
        return (v > 0.0 && v <= 10_000.0).then_some(Track::Fraction(v));
    }
    None
}
// Split top-level whitespace, preserving bounded function arguments.
fn parts(s: &str) -> Option<Vec<&str>> {
    let mut result = Vec::new();
    let mut depth = 0u8;
    let mut start = None;
    for (i, c) in s.char_indices() {
        match c {
            '(' => {
                depth = depth.checked_add(1)?;
                if depth > 2 {
                    return None;
                }
            }
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
        if c.is_ascii_whitespace() && depth == 0 {
            if let Some(a) = start.take() {
                result.push(&s[a..i]);
                if result.len() > MAX_COLUMNS {
                    return None;
                }
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if depth != 0 {
        return None;
    }
    if let Some(a) = start {
        result.push(&s[a..]);
    }
    (result.len() <= MAX_COLUMNS).then_some(result)
}
fn pair(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0u8;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth = depth.checked_add(1)?,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => return Some((s[..i].trim(), s[i + 1..].trim())),
            _ => {}
        }
    }
    None
}
fn one(s: &str) -> Option<Track> {
    if let Some(t) = simple(s) {
        return Some(t);
    }
    // The common explicit zero-minimum fractional track; not general minmax.
    let inner = s.strip_prefix("minmax(")?.strip_suffix(')')?;
    let (a, b) = pair(inner)?;
    if !matches!(a, "0" | "0px") {
        return None;
    }
    match simple(b)? {
        t @ Track::Fraction(_) => Some(t),
        _ => None,
    }
}
pub(crate) fn parse_columns(s: &str) -> Option<Vec<Track>> {
    if s.is_empty() || s.len() > 512 {
        return None;
    }
    let mut out = Vec::new();
    for p in parts(s)? {
        if let Some(rep) = p.strip_prefix("repeat(").and_then(|v| v.strip_suffix(')')) {
            let (n, body) = pair(rep)?;
            if n.is_empty() || n.len() > 2 || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let n = n.parse::<usize>().ok()?;
            if !(1..=MAX_COLUMNS).contains(&n) {
                return None;
            }
            let template = parts(body)?
                .into_iter()
                .map(one)
                .collect::<Option<Vec<_>>>()?;
            if template.is_empty()
                || out.len().checked_add(n.checked_mul(template.len())?)? > MAX_COLUMNS
            {
                return None;
            }
            for _ in 0..n {
                out.extend(&template);
            }
        } else {
            if out.len() >= MAX_COLUMNS {
                return None;
            }
            out.push(one(p)?);
        }
    }
    (!out.is_empty()).then_some(out)
}

// Recognize common valid-but-unsupported track expressions for the layout
// fallback decision; malformed declarations still do not replace old winners.
fn length_hint(s: &str) -> bool {
    if s == "0" {
        return true;
    }
    for unit in [
        "vmin", "vmax", "rem", "px", "em", "vw", "vh", "ch", "ex", "%",
    ] {
        if let Some(v) = s.strip_suffix(unit) {
            return numeric(v).is_some();
        }
    }
    false
}
fn breadth(s: &str, flex: bool) -> bool {
    matches!(s, "auto" | "min-content" | "max-content")
        || length_hint(s)
        || (flex && s.strip_suffix("fr").and_then(numeric).is_some())
}
fn track_hint(s: &str) -> bool {
    if breadth(s, true) {
        return true;
    }
    if let Some(inner) = s.strip_prefix("minmax(").and_then(|v| v.strip_suffix(')')) {
        return pair(inner).is_some_and(|(a, b)| breadth(a, false) && breadth(b, true));
    }
    if let Some(inner) = s
        .strip_prefix("fit-content(")
        .and_then(|v| v.strip_suffix(')'))
    {
        return length_hint(inner.trim());
    }
    false
}
pub(crate) fn recognized_track_list(s: &str) -> bool {
    if s.is_empty() || s.len() > 512 {
        return false;
    }
    let Some(parts) = parts(s) else {
        return false;
    };
    !parts.is_empty()
        && parts.iter().all(|p| {
            if let Some(inner) = p.strip_prefix("repeat(").and_then(|v| v.strip_suffix(')')) {
                let Some((n, body)) = pair(inner) else {
                    return false;
                };
                let count = matches!(n, "auto-fit" | "auto-fill")
                    || (!n.is_empty()
                        && n.len() <= 16
                        && n.bytes().all(|b| b.is_ascii_digit())
                        && n.bytes().any(|b| b != b'0'));
                count
                    && self::parts(body).is_some_and(|items| {
                        !items.is_empty() && items.iter().all(|t| track_hint(t))
                    })
            } else {
                track_hint(p)
            }
        })
}

// Sparse row-major auto-placement only: no explicit line positions, names,
// row spanning, dense placement or implicit track creation. The cascade
// already recognizes a wider grid-line grammar; unsupported winners stay
// visible to this preflight rather than being silently reinterpreted.
pub(crate) fn auto_column_span(
    start: Option<&str>,
    end: Option<&str>,
    columns: usize,
) -> Option<usize> {
    if !(1..=MAX_COLUMNS).contains(&columns) {
        return None;
    }
    let value = match (start.unwrap_or("auto"), end.unwrap_or("auto")) {
        ("auto", "auto") => return Some(1),
        (value, "auto") | ("auto", value) => value,
        _ => return None,
    };
    if value.len() > 32 {
        return None;
    }
    let mut parts = value.split_ascii_whitespace();
    if parts.next()? != "span" {
        return None;
    }
    let digits = parts.next()?;
    if parts.next().is_some()
        || digits.is_empty()
        || digits.len() > 2
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let count = digits.parse::<usize>().ok()?;
    (1..=columns).contains(&count).then_some(count)
}

#[cfg(test)]
mod column_span_tests {
    use super::*;

    #[test]
    fn only_bounded_auto_column_spans_are_admitted() {
        assert_eq!(auto_column_span(None, None, 12), Some(1));
        assert_eq!(auto_column_span(Some("span 7"), Some("auto"), 12), Some(7));
        assert_eq!(auto_column_span(Some("auto"), Some("span 12"), 12), Some(12));
        assert_eq!(auto_column_span(Some("span 16"), None, 16), Some(16));
        for value in [
            "span 0",
            "span -1",
            "span 17",
            "span 999999999",
            "span 12 named",
            "span named",
            "7",
            "1 span",
            "named",
        ] {
            assert_eq!(auto_column_span(Some(value), None, 16), None, "{value}");
        }
        assert_eq!(auto_column_span(Some("span 2"), None, 1), None);
        assert_eq!(auto_column_span(Some("span 2"), Some("span 3"), 12), None);
        assert_eq!(auto_column_span(None, None, 0), None);
        assert_eq!(auto_column_span(None, None, 17), None);
    }
}
