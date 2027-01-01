//! Deliberately small, typed linear-gradient syntax for a future paint lane.
//! No URLs, external resources, implicit stops or arbitrary CSS functions.
//! Standalone parsing is not a claim that layout or a host paints gradients.

pub const MAX_STOPS: usize = 8;
const MAX_INPUT: usize = 512;
const TURN_MDEG: i64 = 360_000;
pub const STOP_END: u32 = 100_000; // thousandths of one percent, 100% = 100_000

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stop {
    pub offset: u32,
    pub rgba: [u8; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinearGradient {
    /// CSS clockwise angle from upward, normalized to [0,360000).
    angle_mdeg: u32,
    stops: [Stop; MAX_STOPS],
    count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientLine {
    pub start: [f64; 2],
    pub end: [f64; 2],
}
impl GradientLine {
    /// Project a point into the gradient ramp. Clamp only when sampling.
    pub fn fraction(&self, x: f64, y: f64) -> Option<f64> {
        let dx = self.end[0] - self.start[0];
        let dy = self.end[1] - self.start[1];
        let square = dx * dx + dy * dy;
        let f = ((x - self.start[0]) * dx + (y - self.start[1]) * dy) / square;
        (square > 0.0 && square.is_finite() && f.is_finite()).then_some(f)
    }
}
impl LinearGradient {
    pub fn angle_mdeg(&self) -> u32 {
        self.angle_mdeg
    }
    pub fn stops(&self) -> &[Stop] {
        &self.stops[..usize::from(self.count)]
    }

    /// CSS clockwise direction from up; line crosses the actual provided box
    /// center and reaches the supporting corners (not each text fragment).
    /// The caller must provide a proven single-span paint box.
    pub fn line(&self, x: f64, y: f64, w: f64, h: f64) -> Option<GradientLine> {
        const MAX_EXTENT: f64 = 16_000_000.0;
        if ![x, y, w, h]
            .iter()
            .all(|n| n.is_finite() && n.abs() <= MAX_EXTENT)
            || w < 1.0
            || h < 1.0
        {
            return None;
        }
        let theta = (f64::from(self.angle_mdeg) / 1000.0).to_radians();
        let direction = [theta.sin(), -theta.cos()];
        let length = w * direction[0].abs() + h * direction[1].abs();
        let center = [x + w / 2.0, y + h / 2.0];
        let line = GradientLine {
            start: [
                center[0] - direction[0] * length / 2.0,
                center[1] - direction[1] * length / 2.0,
            ],
            end: [
                center[0] + direction[0] * length / 2.0,
                center[1] + direction[1] * length / 2.0,
            ],
        };
        // Require an actually usable ramp; this also defends future hosts
        // from degenerate floating-point geometry before shader creation.
        line.fraction(center[0], center[1]).map(|_| line)
    }

    /// Reference sample in the scoped legacy premultiplied sRGB lane.
    /// No claim about unsupported CSS color interpolation spaces.
    pub fn sample(&self, fraction: f64) -> Option<[u8; 4]> {
        if !fraction.is_finite() {
            return None;
        }
        let p = fraction.clamp(0.0, 1.0) * f64::from(STOP_END);
        let stops = self.stops();
        let upper = stops.partition_point(|stop| f64::from(stop.offset) <= p);
        if upper == 0 {
            return Some(stops[0].rgba);
        }
        if upper >= stops.len() {
            return Some(stops[stops.len() - 1].rgba);
        }
        let a = stops[upper - 1];
        let b = stops[upper];
        let mix = (p - f64::from(a.offset)) / f64::from(b.offset - a.offset);
        let lerp = |x: f64, y: f64| x + (y - x) * mix;
        let aa = f64::from(a.rgba[3]) / 255.0;
        let ab = f64::from(b.rgba[3]) / 255.0;
        let alpha = lerp(aa, ab);
        let mut out = [0, 0, 0, (alpha * 255.0).round() as u8];
        if alpha > 0.0 {
            for (index, dst) in out[..3].iter_mut().enumerate() {
                *dst = (lerp(f64::from(a.rgba[index]) * aa, f64::from(b.rgba[index]) * ab) / alpha)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        Some(out)
    }
}

/// Parse the scoped syntax: linear-gradient(<signed decimal>deg,
/// <hex-color> <unsigned decimal>%, ...). Colors and angle unit are ASCII
/// case-insensitive, decimals have at most 3 fractional digits. Stops must
/// be explicitly nondecreasing. Equal positions preserve hard-stop order.
pub fn parse(input: &str) -> Option<LinearGradient> {
    if input.len() > MAX_INPUT
        || !input.is_ascii()
        || input
            .bytes()
            .any(|b| b == 0x7f || (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c)))
    {
        return None;
    }
    let input = input.trim();
    let (name, rest) = input.split_once('(')?;
    if !name.eq_ignore_ascii_case("linear-gradient") {
        return None;
    }
    let inner = rest.strip_suffix(')')?;
    if inner.contains(['(', ')']) {
        return None;
    }
    let mut args = inner.split(',');
    let angle = args.next()?.trim();
    let (number, unit) = angle.split_at_checked(angle.len().checked_sub(3)?)?;
    if !unit.eq_ignore_ascii_case("deg") {
        return None;
    }
    let angle = fixed_decimal(number, true)?;
    // Small magnitude bound avoids pathological decimal work/precision while
    // accepting ordinary multiple turns and negative angles.
    if angle.abs() > TURN_MDEG * 100 {
        return None;
    }
    let mut result = LinearGradient {
        angle_mdeg: angle.rem_euclid(TURN_MDEG) as u32,
        stops: [Stop::default(); MAX_STOPS],
        count: 0,
    };
    for arg in args {
        let i = usize::from(result.count);
        if i >= MAX_STOPS {
            return None;
        }
        let mut words = arg.split_ascii_whitespace();
        let rgba = hex_color(words.next()?)?;
        let offset = fixed_decimal(words.next()?.strip_suffix('%')?, false)?;
        if words.next().is_some() || !(0..=i64::from(STOP_END)).contains(&offset) {
            return None;
        }
        let offset = offset as u32;
        if i > 0 && result.stops[i - 1].offset > offset {
            return None;
        }
        result.stops[i] = Stop { offset, rgba };
        result.count += 1;
    }
    (result.count >= 2).then_some(result)
}

/// Signed decimal fixed to thousandths, no exponents or internal whitespace.
/// A CSS-valid but unsupported spelling is rejected rather than approximated.
fn fixed_decimal(input: &str, signed: bool) -> Option<i64> {
    if input.is_empty() || input.len() > 14 {
        return None;
    }
    let (negative, body) = if let Some(s) = input.strip_prefix('-') {
        if !signed {
            return None;
        }
        (true, s)
    } else if let Some(s) = input.strip_prefix('+') {
        (false, s)
    } else {
        (false, input)
    };
    let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
    // CSS numeric tokens admit .5 but not a bare "." or a trailing decimal
    // point lacking fractional digits.
    if (whole.is_empty() && fraction.is_empty())
        || (body.contains('.') && fraction.is_empty())
        || fraction.len() > 3
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || !fraction.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let n: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let f: i64 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().ok()?
    };
    let magnitude = n
        .checked_mul(1000)?
        .checked_add(f.checked_mul(10_i64.pow(3 - fraction.len() as u32))?)?;
    if negative {
        magnitude.checked_neg()
    } else {
        Some(magnitude)
    }
}

fn hex_color(input: &str) -> Option<[u8; 4]> {
    let digits = input.strip_prefix('#')?.as_bytes();
    let mut color = [0, 0, 0, 255];
    let nibble = |b: u8| (b as char).to_digit(16).map(|v| v as u8);
    match digits.len() {
        3 | 4 => {
            for (dst, &digit) in color.iter_mut().zip(digits) {
                *dst = nibble(digit)? * 17;
            }
        }
        6 | 8 => {
            for (dst, pair) in color.iter_mut().zip(digits.as_chunks::<2>().0) {
                *dst = nibble(pair[0])? * 16 + nibble(pair[1])?;
            }
        }
        _ => return None,
    }
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_typed_angle_stops_and_hex_alpha() {
        let g = parse("linear-gradient(100deg,#123456 0%,#57d6a0 45%,#daeeff 100%)").unwrap();
        assert_eq!(g.angle_mdeg(), 100_000);
        assert_eq!(
            g.stops(),
            &[
                Stop {
                    offset: 0,
                    rgba: [0x12, 0x34, 0x56, 255]
                },
                Stop {
                    offset: 45_000,
                    rgba: [0x57, 0xd6, 0xa0, 255]
                },
                Stop {
                    offset: 100_000,
                    rgba: [0xda, 0xee, 0xff, 255]
                },
            ]
        );
        let g = parse(" LINEAR-GRADIENT(-.5DEG, #AbC 0%, #1234 10.25%, #00000080 100%) ").unwrap();
        assert_eq!(g.angle_mdeg(), 359_500);
        assert_eq!(g.stops()[0].rgba, [170, 187, 204, 255]);
        assert_eq!(
            g.stops()[1],
            Stop {
                offset: 10_250,
                rgba: [17, 34, 51, 68]
            }
        );
        assert_eq!(g.stops()[2].rgba, [0, 0, 0, 128]);
    }

    #[test]
    fn accepts_fixed_stop_bound_and_ordered_hard_stops() {
        let g = parse("linear-gradient(+720deg,#000 0%,#001 20%,#002 20%,#003 40%,#004 50%,#005 60%,#006 80%,#007 100%)").unwrap();
        assert_eq!(g.angle_mdeg(), 0);
        assert_eq!(g.stops().len(), MAX_STOPS);
        assert_eq!(g.stops()[1].offset, g.stops()[2].offset);
        assert_ne!(g.stops()[1].rgba, g.stops()[2].rgba);
    }

    #[test]
    fn geometric_reference_direction_projection_and_color_samples() {
        let g = parse("linear-gradient(90deg,#000 0%,#fff 100%)").unwrap();
        let line = g.line(10.0, 20.0, 80.0, 40.0).unwrap();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-8;
        assert!(near(line.start[0], 10.0) && near(line.start[1], 40.0));
        assert!(near(line.end[0], 90.0) && near(line.end[1], 40.0));
        assert!(near(line.fraction(50.0, 40.0).unwrap(), 0.5));
        assert_eq!(g.sample(0.0), Some([0, 0, 0, 255]));
        assert_eq!(g.sample(0.5), Some([128, 128, 128, 255]));
        assert_eq!(g.sample(1.0), Some([255, 255, 255, 255]));
        let up = parse("linear-gradient(0deg,#000 0%,#fff 100%)")
            .unwrap()
            .line(10.0, 20.0, 80.0, 40.0)
            .unwrap();
        assert_eq!(up.start, [50.0, 60.0]);
        assert_eq!(up.end, [50.0, 20.0]);
        let angled = parse("linear-gradient(100deg,#123456 0%,#57d6a0 45%,#daeeff 100%)")
            .unwrap()
            .line(10.0, 20.0, 80.0, 40.0)
            .unwrap();
        let fractions = [[10.0, 20.0], [90.0, 20.0], [10.0, 60.0], [90.0, 60.0]]
            .map(|[x, y]| angled.fraction(x, y).unwrap());
        assert!(near(
            fractions.iter().copied().fold(f64::INFINITY, f64::min),
            0.0
        ));
        assert!(near(
            fractions.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            1.0
        ));
        assert!(g.line(0.0, 0.0, 0.0, 1.0).is_none());
        assert!(g.line(f64::NAN, 0.0, 1.0, 1.0).is_none());
        assert!(
            g.line(
                16_000_000.0,
                16_000_000.0,
                f64::MIN_POSITIVE,
                f64::MIN_POSITIVE
            )
            .is_none()
        );
        assert!(g.sample(f64::NAN).is_none());
        let hard = parse("linear-gradient(90deg,#000 0%,#000 50%,#fff 50%,#fff 100%)").unwrap();
        assert_eq!(hard.sample(0.499), Some([0, 0, 0, 255]));
        assert_eq!(hard.sample(0.5), Some([255, 255, 255, 255]));
        let alpha = parse("linear-gradient(90deg,#ff000000 0%,#0000ff 100%)").unwrap();
        assert_eq!(alpha.sample(0.5), Some([0, 0, 255, 128]));
    }

    #[test]
    fn bounded_fixed_storage_and_deterministic_hostile_ascii() {
        assert!(std::mem::size_of::<LinearGradient>() <= 128);
        let mut state = 0x9e37_79b9_u64;
        for i in 0..4096 {
            let count = i % (MAX_INPUT + 2);
            let mut raw = Vec::with_capacity(count);
            for _ in 0..count {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                raw.push(((state >> 32) & 127) as u8);
            }
            let text = std::str::from_utf8(&raw).unwrap();
            if let Some(g) = parse(text) {
                assert!((2..=MAX_STOPS).contains(&g.stops().len()));
                assert!(g.angle_mdeg() < 360_000);
                assert!(
                    g.stops()
                        .windows(2)
                        .all(|pair| pair[0].offset <= pair[1].offset)
                );
                assert!(g.stops().iter().all(|s| s.offset <= STOP_END));
                assert!(g.sample(0.5).is_some());
            }
        }
        // Every integer angle, including all near-axis directions, reaches
        // the two extremal corners on a finite nonsquare box.
        for angle in 0..360 {
            let text = format!("linear-gradient({angle}deg,#000 0%,#fff 100%)");
            let g = parse(&text).unwrap();
            let line = g.line(-150.0, -90.0, 720.0, 310.0).unwrap();
            let fractions = [
                [-150.0, -90.0],
                [570.0, -90.0],
                [-150.0, 220.0],
                [570.0, 220.0],
            ]
            .map(|[x, y]| line.fraction(x, y).unwrap());
            let min = fractions.iter().copied().fold(f64::INFINITY, f64::min);
            let max = fractions.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            assert!(
                min.abs() < 1e-8 && (max - 1.0).abs() < 1e-8,
                "angle={angle}"
            );
            assert!((line.fraction(210.0, 65.0).unwrap() - 0.5).abs() < 1e-8);
        }
    }

    #[test]
    fn rejects_unsupported_ambiguous_or_malformed_syntax() {
        for input in [
            "linear-gradient(0deg,#000 0%)",
            "linear-gradient(0deg,#000 0%,#001 1%,#002 2%,#003 3%,#004 4%,#005 5%,#006 6%,#007 7%,#008 100%)",
            "linear-gradient(0deg,#000 51%,#abc 50%)",
            "linear-gradient(0deg,#000 -1%,#fff 100%)",
            "linear-gradient(0deg,#000 0%,#fff 100.001%)",
            "linear-gradient(0deg,#000 0%,#fff 0.0001%)",
            "linear-gradient(1e2deg,#000 0%,#fff 100%)",
            "linear-gradient(NaNdeg,#000 0%,#fff 100%)",
            "linear-gradient(99999999999999999999999deg,#000 0%,#fff 100%)",
            "linear-gradient(0turn,#000 0%,#fff 100%)",
            "linear-gradient(0deg,red 0%,blue 100%)",
            "linear-gradient(0deg,#000, #fff 100%)",
            "linear-gradient(0deg,#0g0 0%,#fff 100%)",
            "linear-gradient (0deg,#000 0%,#fff 100%)",
            "radial-gradient(0deg,#000 0%,#fff 100%)",
            "linear-gradient(0deg,url(x) 0%,#fff 100%)",
            "linear-gradient(0deg,#000 0%,#fff 100%),url(x)",
            "linear-gradient(0deg,#000 0%,#fff 100%,)",
            "linear-gradient(0deg,#000 0%,#fff 100%) junk",
            "linear-gradient(0.deg,#000 0%,#fff 100%)",
            "linear-gradient(0deg,#000 0%,#fff 100%\n)\u{00a0}",
            "linear-gradient(0deg,#000\x0b0%,#fff 100%)",
            "linear-gradient(0deg,#000 0%,#fff 100%)\x7f",
        ] {
            assert_eq!(parse(input), None, "accepted {input}");
        }
        assert!(parse(&"x".repeat(MAX_INPUT + 1)).is_none());
    }
}
