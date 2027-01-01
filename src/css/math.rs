//! Bounded flat CSS comparison lengths. No calc(), recursion, URL, variables
//! inside expressions, or unsupported units. The host supplies actual bases.
const MAX_INPUT: usize = 256;
const MAX_ARGS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Px,
    Em,
    Rem,
    Vw,
    Vh,
    Vmin,
    Vmax,
    Percent,
}
#[derive(Clone, Copy)]
struct Length {
    value: f64,
    unit: Unit,
}
// CSS number token spelling, narrower than Rust float parsing: require
// digits after a decimal point and exponent, reject whitespace or special values.
fn css_number(raw: &str) -> Option<f64> {
    let b = raw.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let first = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - first;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return None;
        }
        digits += i - start;
    }
    if digits == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    raw.parse::<f64>().ok().filter(|v| v.is_finite())
}
impl Length {
    fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.len() > 32 || !s.is_ascii() {
            return None;
        }
        // Unitless zero is a number inside CSS math, not a length. Require
        // explicit units so unlike dimensions cannot accidentally combine.
        for (suffix, unit) in [
            ("vmin", Unit::Vmin),
            ("vmax", Unit::Vmax),
            ("rem", Unit::Rem),
            ("px", Unit::Px),
            ("em", Unit::Em),
            ("vw", Unit::Vw),
            ("vh", Unit::Vh),
            ("%", Unit::Percent),
        ] {
            if let Some(raw) = s.strip_suffix(suffix) {
                let value = css_number(raw)?;
                return (value.is_finite() && (0.0..=1e9).contains(&value))
                    .then_some(Self { value, unit });
            }
        }
        None
    }
    fn viewport(self) -> bool {
        matches!(self.unit, Unit::Vw | Unit::Vh | Unit::Vmin | Unit::Vmax)
    }
    fn resolve(self, basis: f64, font: f64, viewport: Option<(u32, u32)>) -> Option<f64> {
        let factor = match self.unit {
            Unit::Px => 1.,
            Unit::Em => font,
            Unit::Rem => 16.,
            Unit::Percent => basis / 100.,
            Unit::Vw => f64::from(viewport?.0) / 100.,
            Unit::Vh => f64::from(viewport?.1) / 100.,
            Unit::Vmin => {
                let (w, h) = viewport?;
                f64::from(w.min(h)) / 100.
            }
            Unit::Vmax => {
                let (w, h) = viewport?;
                f64::from(w.max(h)) / 100.
            }
        };
        let value = self.value * factor;
        (value.is_finite() && value >= 0.).then_some(value)
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Min,
    Max,
    Clamp,
}
#[derive(Clone, Copy)]
pub(crate) struct Math {
    kind: Kind,
    args: [Length; MAX_ARGS],
    len: usize,
}
pub(crate) fn is_math(s: &str) -> bool {
    s.starts_with("min(") || s.starts_with("max(") || s.starts_with("clamp(")
}
pub(crate) fn parse(s: &str) -> Option<Math> {
    if s.len() > MAX_INPUT || !s.is_ascii() {
        return None;
    }
    let (kind, inner) = if let Some(v) = s.strip_prefix("min(") {
        (Kind::Min, v)
    } else if let Some(v) = s.strip_prefix("max(") {
        (Kind::Max, v)
    } else {
        (Kind::Clamp, s.strip_prefix("clamp(")?)
    };
    let inner = inner.strip_suffix(')')?;
    let mut args = [Length {
        value: 0.,
        unit: Unit::Px,
    }; MAX_ARGS];
    let mut len = 0;
    for arg in inner.split(',') {
        *args.get_mut(len)? = Length::parse(arg)?;
        len += 1;
    }
    if len == 0 || matches!(kind, Kind::Clamp) && len != 3 {
        return None;
    }
    Some(Math { kind, args, len })
}
impl Math {
    pub(crate) fn has_percent(self) -> bool {
        self.args[..self.len]
            .iter()
            .any(|a| a.unit == Unit::Percent)
    }
    pub(crate) fn needs_viewport(self) -> bool {
        self.args[..self.len].iter().any(|a| a.viewport())
    }
    pub(crate) fn resolve(
        self,
        basis: f64,
        font: f64,
        viewport: Option<(u32, u32)>,
    ) -> Option<f64> {
        let mut values = self.args[..self.len]
            .iter()
            .map(|a| a.resolve(basis, font, viewport));
        let first = values.next()??;
        match self.kind {
            Kind::Min => values.try_fold(first, |a, b| Some(a.min(b?))),
            Kind::Max => values.try_fold(first, |a, b| Some(a.max(b?))),
            // CSS clamp(min, preferred, max) is max(min, min(preferred,max));
            // the minimum wins even with inverted bounds (no f64::clamp panic).
            Kind::Clamp => Some(first.max(values.next()??.min(values.next()??))),
        }
    }
}
pub(crate) fn has_percent(s: &str) -> bool {
    s.ends_with('%') || parse(s).is_some_and(Math::has_percent)
}
/// Top-level whitespace-separated bounded components, preserving whitespace
/// inside one flat function. Used only for modeled length shorthands/gap.
pub(crate) fn parts<const N: usize>(s: &str) -> Option<([&str; N], usize)> {
    if s.len() > N.saturating_mul(MAX_INPUT + 1) || !s.is_ascii() {
        return None;
    }
    let mut result = [""; N];
    let mut count = 0;
    let mut start = None;
    let mut depth = 0u8;
    for (i, c) in s.bytes().enumerate() {
        if c.is_ascii_whitespace() && depth == 0 {
            if let Some(begin) = start.take() {
                *result.get_mut(count)? = &s[begin..i];
                count += 1;
            }
            continue;
        }
        start.get_or_insert(i);
        match c {
            b'(' => {
                depth = depth.checked_add(1)?;
                if depth > 1 {
                    return None;
                }
            }
            b')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    if let Some(begin) = start {
        *result.get_mut(count)? = &s[begin..];
        count += 1;
    }
    (count > 0).then_some((result, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_bases_and_inverted_clamp() {
        let resolve = |s| {
            parse(s)
                .unwrap()
                .resolve(200., 20., Some((411, 587)))
                .unwrap()
        };
        assert_eq!(resolve("min(100%, 300px)"), 200.);
        assert_eq!(resolve("max(1em, 1rem)"), 20.);
        assert_eq!(resolve("clamp(30px, 1vw, 10px)"), 30.);
        assert_eq!(resolve("clamp(16px,4vw,32px)"), 16.44);
        assert_eq!(resolve("max(10vmin,5vh)"), 41.1);
        assert!(parse("min(5%,1px)").unwrap().has_percent());
        assert!(parse("max(1vw,2px)").unwrap().needs_viewport());
        assert!(
            parse("max(1vw,2px)")
                .unwrap()
                .resolve(200., 16., None)
                .is_none()
        );
    }
    #[test]
    fn malformed_or_outside_flat_subset_rejected() {
        for s in [
            "clamp(1px,2px)",
            "clamp(1px,2px,3px,4px)",
            "min()",
            "min(1px,)",
            "max(1px,,2px)",
            "min(calc(1px + 2px),3px)",
            "min(1svh,2px)",
            "min(0,1px)",
            "min(-1px,2px)",
            "min(NaNpx,2px)",
            "min(1.px,2px)",
            "min(1e+px,2px)",
            "min(1e999px,2px)",
            "min(1000000001px,2px)",
            "min(1px) extra",
            "min(1px,2px,3px,4px,5px,6px,7px,8px,9px)",
        ] {
            assert!(parse(s).is_none(), "{s}");
        }
        assert!(parse(&format!("min({}1px)", " ".repeat(256))).is_none());
        assert_eq!(
            parts::<2>("clamp(1px, 2vw, 3px) 4px").unwrap(),
            (["clamp(1px, 2vw, 3px)", "4px"], 2)
        );
        assert!(parts::<2>("1px 2px 3px").is_none());
        assert!(parts::<2>("min(max(1px,2px),3px)").is_none());
    }
}
