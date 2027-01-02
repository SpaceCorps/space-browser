//! Pure bounded rounded-rectangle geometry, not yet a draw/hit-test command.
//! No resource visibility or activation authority is derived here.

const SUBPIXELS: u64 = 256;
const MAX_AXIS: u32 = 1_000_000;
const DECIMALS: u64 = 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Radius {
    #[default]
    Zero,
    Px(u32),
    Percent(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Radii([Radius; 4]);

fn decimal(text: &str) -> Option<u64> {
    if text.is_empty() || text.len() > 12 || !text.is_ascii() {
        return None;
    }
    let (a, b) = if let Some((a, b)) = text.split_once('.') {
        if b.is_empty() || b.len() > 3 {
            return None;
        }
        (a, b)
    } else {
        (text, "")
    };
    if !a.bytes().all(|c| c.is_ascii_digit()) || !b.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let a = if a.is_empty() {
        0
    } else {
        a.parse::<u64>().ok()?
    };
    let b = if b.is_empty() {
        0
    } else {
        b.parse::<u64>()
            .ok()?
            .checked_mul(10_u64.pow(3 - b.len() as u32))?
    };
    a.checked_mul(DECIMALS)?.checked_add(b)
}

fn parse_radius(text: &str) -> Option<Radius> {
    // CSS numeric tokens admit a leading plus, unitless zero, and
    // case-insensitive ASCII units. Negative or exponent notation is outside
    // this deliberately flat bounded subset.
    let text = text.strip_prefix('+').unwrap_or(text);
    if decimal(text) == Some(0) {
        return Some(Radius::Zero);
    }
    let unit_start = text.len().saturating_sub(2);
    if text
        .get(unit_start..)
        .is_some_and(|unit| unit.eq_ignore_ascii_case("px"))
    {
        let raw = text.get(..unit_start)?;
        let n = decimal(raw)?;
        if n > u64::from(MAX_AXIS) * DECIMALS {
            return None;
        }
        return Some(Radius::Px(u32::try_from(n * SUBPIXELS / DECIMALS).ok()?));
    }
    let n = decimal(text.strip_suffix('%')?)?;
    // Deliberate first subset: percentages up to 1000%, not arbitrary values.
    (n <= 1000 * DECIMALS).then_some(Radius::Percent(n as u32))
}

impl Radii {
    /// Flat 1--4-value px/percentage shorthand, no slash, functions or negatives.
    /// TL/TR/BR/BL. Percentages resolve against each corresponding box axis.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > 64 || !text.is_ascii() {
            return None;
        }
        let mut values = [Radius::Zero; 4];
        let mut count = 0;
        for word in text.split_ascii_whitespace() {
            if count == 4 {
                return None;
            }
            values[count] = parse_radius(word)?;
            count += 1;
        }
        let [a, b, c, d] = values;
        Some(Self(match count {
            1 => [a, a, a, a],
            2 => [a, b, a, b],
            3 => [a, b, c, b],
            4 => [a, b, c, d],
            _ => return None,
        }))
    }

    /// All authored axes are zero at the supported reference precision.
    pub fn is_zero(self) -> bool {
        self.0
            .iter()
            .all(|radius| matches!(radius, Radius::Zero | Radius::Px(0) | Radius::Percent(0)))
    }

    /// Normalize all corner axes by one common rational factor, rounding
    /// down into 1/256 CSS pixels. No box growth or overlapping edge radii.
    pub fn resolve(self, width: u32, height: u32) -> Option<RoundedRect> {
        if width == 0 || height == 0 || width > MAX_AXIS || height > MAX_AXIS {
            return None;
        }
        let (w, h) = (u64::from(width) * SUBPIXELS, u64::from(height) * SUBPIXELS);
        let mut radii = [[0u64; 2]; 4];
        for (pair, radius) in radii.iter_mut().zip(self.0) {
            for (axis, extent) in [w, h].into_iter().enumerate() {
                pair[axis] = match radius {
                    Radius::Zero => 0,
                    Radius::Px(n) => u64::from(n),
                    Radius::Percent(n) => extent * u64::from(n) / (100 * DECIMALS),
                };
            }
            if pair[0] == 0 || pair[1] == 0 {
                *pair = [0, 0];
            }
        }
        // CSS Backgrounds & Borders 3, section 4.5: global ratio is the
        // minimum of the four adjacent-axis sums against their side lengths.
        let mut ratio = (1u64, 1u64);
        for (extent, sum) in [
            (w, radii[0][0] + radii[1][0]),
            (h, radii[1][1] + radii[2][1]),
            (w, radii[2][0] + radii[3][0]),
            (h, radii[3][1] + radii[0][1]),
        ] {
            if sum != 0
                && u128::from(extent) * u128::from(ratio.1) < u128::from(sum) * u128::from(ratio.0)
            {
                ratio = (extent, sum);
            }
        }
        let mut resolved = [[0u32; 2]; 4];
        for (out, pair) in resolved.iter_mut().zip(radii) {
            for axis in 0..2 {
                out[axis] = u32::try_from(
                    u128::from(pair[axis]) * u128::from(ratio.0) / u128::from(ratio.1),
                )
                .ok()?;
            }
            if out[0] == 0 || out[1] == 0 {
                *out = [0, 0];
            }
        }
        Some(RoundedRect {
            width,
            height,
            radii: resolved,
        })
    }
}

/// All values are finite integer subpixels. Private fields enforce normalization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoundedRect {
    width: u32,
    height: u32,
    radii: [[u32; 2]; 4],
}

impl RoundedRect {
    pub fn radii_subpixels(self) -> [[u32; 2]; 4] {
        self.radii
    }

    /// Analytic local-coordinate membership in the half-open border box.
    /// Evaluate only quarter-ellipse corner regions, intersecting every
    /// applicable constraint; no floating point or allocation.
    pub fn contains_subpixel(self, x: u32, y: u32) -> bool {
        let (w, h) = (
            u64::from(self.width) * SUBPIXELS,
            u64::from(self.height) * SUBPIXELS,
        );
        let (x, y) = (u64::from(x), u64::from(y));
        if x >= w || y >= h {
            return false;
        }
        for (pair, (a, b)) in
            self.radii
                .into_iter()
                .zip([(x, y), (w - x, y), (w - x, h - y), (x, h - y)])
        {
            let (rx, ry) = (u64::from(pair[0]), u64::from(pair[1]));
            if a >= rx || b >= ry {
                continue;
            }
            let square = |n: u64| u128::from(n) * u128::from(n);
            // Axis <= MAX_AXIS * 256, so even sum of squared cross-products
            // remains inside u128. No division approximations.
            if square(rx - a) * square(ry) + square(ry - b) * square(rx) > square(rx) * square(ry) {
                return false;
            }
        }
        true
    }

    /// Fixed reference 4x4 coverage of one local pixel, 0..16. Not currently
    /// wired into a painter; future host work must charge all 16 samples.
    pub fn coverage_4x4(self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let (x, y) = (
            (u64::from(x) * SUBPIXELS) as u32,
            (u64::from(y) * SUBPIXELS) as u32,
        );
        let mut covered = 0;
        for dy in [32, 96, 160, 224] {
            for dx in [32, 96, 160, 224] {
                covered += u8::from(self.contains_subpixel(x + dx, y + dy));
            }
        }
        covered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_percentage_axes_and_global_overlap_reduction() {
        let ellipse = Radii::parse("50%").unwrap().resolve(100, 50).unwrap();
        assert_eq!(ellipse.radii_subpixels(), [[12800, 6400]; 4]);
        let pill = Radii::parse("80px").unwrap().resolve(100, 40).unwrap();
        assert_eq!(pill.radii_subpixels(), [[5120, 5120]; 4]);
        let asymmetric = Radii::parse("80px 40px 20px 10px")
            .unwrap()
            .resolve(100, 60)
            .unwrap();
        assert_eq!(
            asymmetric.radii_subpixels(),
            [[13653, 13653], [6826, 6826], [3413, 3413], [1706, 1706]]
        );
    }

    #[test]
    fn flat_shorthand_order_and_bounded_numeric_spelling() {
        for zero in ["0", "+0", "0.0", ".000", "+0.000", "0PX", "0%"] {
            let square = Radii::parse(zero).unwrap().resolve(100, 80).unwrap();
            assert_eq!(square.radii_subpixels(), [[0, 0]; 4], "{zero}");
        }
        let two = Radii::parse("+5PX .5px").unwrap().resolve(100, 80).unwrap();
        assert_eq!(
            two.radii_subpixels(),
            [[1280, 1280], [128, 128], [1280, 1280], [128, 128]]
        );
        let three = Radii::parse("1px 2px 3px")
            .unwrap()
            .resolve(100, 80)
            .unwrap();
        assert_eq!(
            three.radii_subpixels(),
            [[256, 256], [512, 512], [768, 768], [512, 512]]
        );
    }

    #[test]
    fn exact_corner_membership_and_reference_coverage() {
        let r = Radii::parse("5px").unwrap().resolve(10, 10).unwrap();
        assert!(!r.contains_subpixel(0, 0));
        assert!(r.contains_subpixel(5 * 256, 0));
        assert!(r.contains_subpixel(5 * 256, 5 * 256));
        assert!(!r.contains_subpixel(10 * 256, 5 * 256));
        assert_eq!(r.coverage_4x4(0, 0), 0);
        // The 4×4 sample lattice in pixel (1,1) contains exactly ten sample
        // centers at squared distance at most 5² from the circle center.
        for (x, y) in [(1, 1), (8, 1), (8, 8), (1, 8)] {
            assert_eq!(r.coverage_4x4(x, y), 10);
        }
        assert_eq!(r.coverage_4x4(5, 5), 16);
        assert_eq!(r.coverage_4x4(10, 5), 0);
        let square = Radii::parse("0").unwrap().resolve(10, 10).unwrap();
        assert_eq!(square.coverage_4x4(0, 0), 16);
    }

    #[test]
    fn hostile_and_extreme_bounds_remain_normalized() {
        for bad in [
            "",
            "-2px",
            "1",
            "+",
            "1px 2px 3px 4px 5px",
            "10px / 20px",
            "calc(1px)",
            "NaNpx",
            "1001%",
            "1000001px",
            "1.0001px",
            "1.5 px",
            "1e2px",
        ] {
            assert_eq!(Radii::parse(bad), None, "{bad}");
        }
        for value in ["1000%", "1000000px", "100% 1px 0 50%", "0.001px"] {
            for (w, h) in [(1, 1), (32_000, 1), (1, 32_000), (MAX_AXIS, MAX_AXIS)] {
                let r = Radii::parse(value).unwrap().resolve(w, h).unwrap();
                let a = r.radii_subpixels();
                for (extent, sum) in [
                    (w, a[0][0] + a[1][0]),
                    (w, a[2][0] + a[3][0]),
                    (h, a[0][1] + a[3][1]),
                    (h, a[1][1] + a[2][1]),
                ] {
                    assert!(u64::from(sum) <= u64::from(extent) * SUBPIXELS);
                }
                assert!(r.coverage_4x4(0, 0) <= 16);
            }
        }
        assert!(Radii::parse("1px").unwrap().resolve(0, 100).is_none());
        assert!(
            Radii::parse("1px")
                .unwrap()
                .resolve(MAX_AXIS + 1, 100)
                .is_none()
        );
    }
}
