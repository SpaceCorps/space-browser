//! Pure bounded raster object-fit/position geometry, not a resource or paint authority.
//! Hosts must continue to apply their own decoded-pixel, clipping, visibility,
//! sampling, origin and lifetime policies. No image is fetched or decoded here.

use crate::layout::Rect;

/// Same maximum axis as the default bounded core layout. This is geometry
/// only; it is not permission to allocate a raster of these dimensions.
const MAX_AXIS: u32 = 1_000_000;
const POSITION_SCALE: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Fill,
    Contain,
    Cover,
}
impl Fit {
    /// Deliberately excludes none/scale-down and unsupported CSS functions.
    pub fn parse(value: &str) -> Option<Self> {
        if value.len() > 16 || !value.is_ascii() {
            return None;
        }
        let v = value.trim_ascii();
        if v.eq_ignore_ascii_case("fill") {
            Some(Self::Fill)
        } else if v.eq_ignore_ascii_case("contain") {
            Some(Self::Contain)
        } else if v.eq_ignore_ascii_case("cover") {
            Some(Self::Cover)
        } else {
            None
        }
    }
}

/// A bounded percentage of the free space on each axis. Private fixed-point
/// fields prevent nonfinite or out-of-subset authored values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    x: u32,
    y: u32,
}
impl Default for Position {
    fn default() -> Self {
        Self {
            x: POSITION_SCALE / 2,
            y: POSITION_SCALE / 2,
        }
    }
}
#[derive(Clone, Copy)]
enum Token {
    Horizontal(u32),
    Vertical(u32),
    Center,
    Percent(u32),
}
impl Token {
    fn x(self) -> Option<u32> {
        match self {
            Self::Horizontal(n) | Self::Percent(n) => Some(n),
            Self::Center => Some(POSITION_SCALE / 2),
            Self::Vertical(_) => None,
        }
    }
    fn y(self) -> Option<u32> {
        match self {
            Self::Vertical(n) | Self::Percent(n) => Some(n),
            Self::Center => Some(POSITION_SCALE / 2),
            Self::Horizontal(_) => None,
        }
    }
}
fn percent(value: &str) -> Option<u32> {
    let v = value.strip_suffix('%')?;
    if v.is_empty() || v.len() > 8 {
        return None;
    }
    let (whole, frac) = if let Some((w, f)) = v.split_once('.') {
        if f.is_empty() || f.len() > 4 {
            return None;
        }
        (w, f)
    } else {
        (v, "")
    };
    if !whole.bytes().all(|c| c.is_ascii_digit()) || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse::<u32>().ok()?
    };
    let fraction = if frac.is_empty() {
        0
    } else {
        frac.parse::<u32>()
            .ok()?
            .checked_mul(10_u32.pow(4 - frac.len() as u32))?
    };
    let n = whole.checked_mul(10_000)?.checked_add(fraction)?;
    (n <= POSITION_SCALE).then_some(n)
}
fn token(value: &str) -> Option<Token> {
    if value.eq_ignore_ascii_case("left") {
        Some(Token::Horizontal(0))
    } else if value.eq_ignore_ascii_case("right") {
        Some(Token::Horizontal(POSITION_SCALE))
    } else if value.eq_ignore_ascii_case("top") {
        Some(Token::Vertical(0))
    } else if value.eq_ignore_ascii_case("bottom") {
        Some(Token::Vertical(POSITION_SCALE))
    } else if value.eq_ignore_ascii_case("center") {
        Some(Token::Center)
    } else {
        percent(value).map(Token::Percent)
    }
}
impl Position {
    /// A bounded flat subset: one/two keywords or 0..100% (up to four
    /// fractional digits). Two percentages are x then y. Keyword-only
    /// vertical-first forms are accepted; lengths, offsets, negative/outside
    /// percentages and functions are deliberately unsupported.
    pub fn parse(value: &str) -> Option<Self> {
        if value.len() > 64 || !value.is_ascii() {
            return None;
        }
        let mut words = value.split_ascii_whitespace();
        let a = token(words.next()?)?;
        let center = POSITION_SCALE / 2;
        let (x, y) = match words.next() {
            None => match a {
                Token::Vertical(y) => (center, y),
                _ => (a.x()?, center),
            },
            Some(w) => {
                let b = token(w)?;
                if words.next().is_some() {
                    return None;
                }
                match (a, b) {
                    (Token::Vertical(y), Token::Horizontal(x)) => (x, y),
                    (Token::Vertical(y), Token::Center) => (center, y),
                    (Token::Center, Token::Horizontal(x)) => (x, center),
                    _ => (a.x()?, b.y()?),
                }
            }
        };
        Some(Self { x, y })
    }
    /// Bounded typed transport representation for a trusted host.
    pub fn from_millionths(x: u32, y: u32) -> Option<Self> {
        (x <= POSITION_SCALE && y <= POSITION_SCALE).then_some(Self { x, y })
    }
    pub fn millionths(self) -> (u32, u32) {
        (self.x, self.y)
    }
    fn fractions(self) -> (f64, f64) {
        (
            f64::from(self.x) / f64::from(POSITION_SCALE),
            f64::from(self.y) / f64::from(POSITION_SCALE),
        )
    }
}

/// Continuous pixel edges, not rounded pixel indices. A host sampling policy
/// can preserve subpixel mapping without expanding the proven destination.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}
impl Edges {
    pub fn width(self) -> f64 {
        self.right - self.left
    }
    pub fn height(self) -> f64 {
        self.bottom - self.top
    }
    fn intersect(self, other: Self) -> Option<Self> {
        let r = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (r.width() > 0.0 && r.height() > 0.0).then_some(r)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    /// Crop in actual decoded pixel coordinates.
    pub source: Edges,
    /// Visible destination in the same CSS coordinate system as box/clip.
    pub destination: Edges,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidSource,
    InvalidGeometry,
}
fn box_edges(rect: Rect) -> Result<Edges, Error> {
    let x = i64::from(rect.x);
    let y = i64::from(rect.y);
    let r = x + i64::from(rect.width);
    let b = y + i64::from(rect.height);
    let max = i64::from(MAX_AXIS);
    if rect.width > MAX_AXIS
        || rect.height > MAX_AXIS
        || [x, y, r, b].into_iter().any(|n| n.abs() > max)
    {
        return Err(Error::InvalidGeometry);
    }
    Ok(Edges {
        left: x as f64,
        top: y as f64,
        right: r as f64,
        bottom: b as f64,
    })
}
fn source_edges(w: f64, h: f64) -> Edges {
    Edges {
        left: 0.0,
        top: 0.0,
        right: w,
        bottom: h,
    }
}
fn cropped(start: f64, end: f64, d0: f64, d1: f64, v0: f64, v1: f64) -> (f64, f64) {
    let span = end - start;
    let size = d1 - d0;
    let at = |v: f64| (start + span * ((v - d0) / size).clamp(0.0, 1.0)).clamp(start, end);
    (at(v0), at(v1))
}

/// Map an already available decoded raster to the existing content box, then
/// intersect its actual fitted destination with that box and caller clip.
/// Cover crops source instead of constructing an enormous off-box destination;
/// contain letterboxes rather than stretching. No result can enlarge the
/// supplied box or authorize a fetch. Zero visible area is Ok(None).
pub fn map(
    source_width: u32,
    source_height: u32,
    box_rect: Rect,
    clip: Rect,
    fit: Fit,
    position: Position,
) -> Result<Option<Mapping>, Error> {
    if source_width == 0
        || source_height == 0
        || source_width > MAX_AXIS
        || source_height > MAX_AXIS
    {
        return Err(Error::InvalidSource);
    }
    let bounds = box_edges(box_rect)?;
    let clip = box_edges(clip)?;
    if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return Ok(None);
    }
    let (sw, sh) = (f64::from(source_width), f64::from(source_height));
    let (bw, bh) = (bounds.width(), bounds.height());
    let (px, py) = position.fractions();
    let mut source = source_edges(sw, sh);
    let mut destination = bounds;
    // Cross products use bounded exact integer dimensions before f64 division.
    let wider = u64::from(source_width) * u64::from(box_rect.height)
        > u64::from(source_height) * u64::from(box_rect.width);
    match fit {
        Fit::Fill => {}
        Fit::Contain => {
            let (w, h) = if wider {
                (bw, (bw * sh / sw).min(bh))
            } else {
                ((bh * sw / sh).min(bw), bh)
            };
            let left = bounds.left + (bw - w) * px;
            let top = bounds.top + (bh - h) * py;
            destination = Edges {
                left,
                top,
                right: (left + w).min(bounds.right),
                bottom: (top + h).min(bounds.bottom),
            };
        }
        Fit::Cover => {
            let (w, h) = if wider {
                ((sh * bw / bh).min(sw), sh)
            } else {
                (sw, (sw * bh / bw).min(sh))
            };
            let left = (sw - w) * px;
            let top = (sh - h) * py;
            source = Edges {
                left,
                top,
                right: (left + w).min(sw),
                bottom: (top + h).min(sh),
            };
        }
    }
    let Some(visible) = destination
        .intersect(bounds)
        .and_then(|r| r.intersect(clip))
    else {
        return Ok(None);
    };
    let (left, right) = cropped(
        source.left,
        source.right,
        destination.left,
        destination.right,
        visible.left,
        visible.right,
    );
    let (top, bottom) = cropped(
        source.top,
        source.bottom,
        destination.top,
        destination.bottom,
        visible.top,
        visible.bottom,
    );
    let source = Edges {
        left,
        top,
        right,
        bottom,
    };
    if source.width() <= 0.0 || source.height() <= 0.0 {
        return Ok(None);
    }
    Ok(Some(Mapping {
        source,
        destination: visible,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-8, "{a} != {b}")
    }
    fn edges(r: Edges, l: f64, t: f64, rr: f64, b: f64) {
        near(r.left, l);
        near(r.top, t);
        near(r.right, rr);
        near(r.bottom, b)
    }
    #[test]
    fn actual_author_position_subset_and_rejection() {
        assert_eq!(Fit::parse("CoVeR"), Some(Fit::Cover));
        assert_eq!(Fit::parse("contain"), Some(Fit::Contain));
        assert_eq!(Fit::parse("scale-down"), None);
        for (text, expected) in [
            ("30% 45%", (0.3, 0.45)),
            ("46% 50%", (0.46, 0.5)),
            ("center 25%", (0.5, 0.25)),
            ("top left", (0.0, 0.0)),
            ("bottom", (0.5, 1.0)),
            ("right center", (1.0, 0.5)),
            (".5% 100.0000%", (0.005, 1.0)),
        ] {
            let (x, y) = Position::parse(text).unwrap().fractions();
            near(x, expected.0);
            near(y, expected.1);
        }
        for bad in [
            "",
            "-1%",
            "101%",
            "1e1%",
            "NaN%",
            "1.00001%",
            "top bottom",
            "left right",
            "center 25% 0",
            "calc(50%)",
            "10px",
            "top 25%",
            "100.0001%",
            "50.%",
        ] {
            assert_eq!(Position::parse(bad), None, "{bad}")
        }
    }
    #[test]
    fn cover_and_contain_crop_exactly_with_live_clip() {
        let b = rect(10, 20, 100, 100);
        let c = map(
            400,
            200,
            b,
            rect(35, 45, 50, 50),
            Fit::Cover,
            Position::parse("30% 45%").unwrap(),
        )
        .unwrap()
        .unwrap();
        edges(c.destination, 35.0, 45.0, 85.0, 95.0);
        edges(c.source, 110.0, 50.0, 210.0, 150.0);
        let c = map(
            400,
            200,
            b,
            rect(20, 40, 40, 30),
            Fit::Contain,
            Position::parse("center 25%").unwrap(),
        )
        .unwrap()
        .unwrap();
        edges(c.destination, 20.0, 40.0, 60.0, 70.0);
        edges(c.source, 40.0, 30.0, 200.0, 150.0);
        assert_eq!(
            map(
                400,
                200,
                b,
                rect(10, 20, 100, 10),
                Fit::Contain,
                Position::default()
            )
            .unwrap(),
            None
        );
    }
    #[test]
    fn actual_previous_decoded_dimensions_and_css_box_preserve_ratio() {
        // Previously verified isolated decoded output was 512x329 from 1180x760;
        // the actual mobile paint box was 375x234. This checks geometry only.
        let b = rect(0, 0, 375, 234);
        let cover = map(
            512,
            329,
            b,
            b,
            Fit::Cover,
            Position::parse("30% 45%").unwrap(),
        )
        .unwrap()
        .unwrap();
        edges(cover.destination, 0.0, 0.0, 375.0, 234.0);
        let crop = 512.0 * 234.0 / 375.0;
        near(cover.source.height(), crop);
        near(cover.source.top, (329.0 - crop) * 0.45);
        near(cover.source.width() / cover.source.height(), 375.0 / 234.0);
        let contain = map(
            512,
            329,
            b,
            b,
            Fit::Contain,
            Position::parse("46% 50%").unwrap(),
        )
        .unwrap()
        .unwrap();
        edges(contain.source, 0.0, 0.0, 512.0, 329.0);
        near(
            contain.destination.width() / contain.destination.height(),
            512.0 / 329.0,
        );
        near(contain.destination.height(), 234.0);
    }
    #[test]
    fn fill_existing_behavior_and_fail_closed_geometry() {
        let b = rect(0, 0, 100, 80);
        let m = map(
            4,
            2,
            b,
            rect(25, 20, 50, 40),
            Fit::Fill,
            Position::default(),
        )
        .unwrap()
        .unwrap();
        edges(m.source, 1.0, 0.5, 3.0, 1.5);
        edges(m.destination, 25.0, 20.0, 75.0, 60.0);
        assert_eq!(
            map(0, 2, b, b, Fit::Cover, Position::default()),
            Err(Error::InvalidSource)
        );
        assert_eq!(
            map(
                4,
                2,
                rect(i32::MAX, 0, 1, 1),
                b,
                Fit::Cover,
                Position::default()
            ),
            Err(Error::InvalidGeometry)
        );
        assert_eq!(
            map(
                4,
                2,
                b,
                rect(0, 0, 0, 80),
                Fit::Contain,
                Position::default()
            ),
            Ok(None)
        );
        let b = rect(-(MAX_AXIS as i32), 0, MAX_AXIS, MAX_AXIS);
        let m = map(MAX_AXIS, 1, b, b, Fit::Cover, Position::default())
            .unwrap()
            .unwrap();
        assert!(m.source.width() > 0.0 && m.source.height() > 0.0);
        assert!(m.source.left >= 0.0 && m.source.right <= f64::from(MAX_AXIS));
        edges(
            m.destination,
            -f64::from(MAX_AXIS),
            0.0,
            0.0,
            f64::from(MAX_AXIS),
        );
    }
    #[test]
    fn bounded_ratio_and_clip_matrix_never_expands_authority() {
        let sources = [
            (1, 1),
            (400, 200),
            (200, 400),
            (512, 329),
            (1, 1280),
            (1280, 1),
        ];
        let boxes = [
            rect(0, 0, 1, 1),
            rect(11, 7, 375, 234),
            rect(-10, -20, 100, 100),
            rect(0, 0, 60, 400),
        ];
        let clips = [
            rect(-100, -100, 1000, 1000),
            rect(5, 5, 50, 50),
            rect(15, 30, 1, 1),
            rect(0, 0, 0, 1),
        ];
        let positions = ["0% 0%", "100% 100%", "30% 45%", "center 25%"];
        for (sw, sh) in sources {
            for b in boxes {
                for clip in clips {
                    for value in positions {
                        for fit in [Fit::Fill, Fit::Contain, Fit::Cover] {
                            let Some(m) =
                                map(sw, sh, b, clip, fit, Position::parse(value).unwrap()).unwrap()
                            else {
                                continue;
                            };
                            let bound = box_edges(b).unwrap();
                            let visible = box_edges(clip).unwrap();
                            let s = m.source;
                            let d = m.destination;
                            assert!(
                                [
                                    s.left, s.top, s.right, s.bottom, d.left, d.top, d.right,
                                    d.bottom
                                ]
                                .into_iter()
                                .all(f64::is_finite)
                            );
                            assert!(
                                s.left >= 0.0
                                    && s.top >= 0.0
                                    && s.right <= f64::from(sw)
                                    && s.bottom <= f64::from(sh)
                            );
                            assert!(
                                s.width() > 0.0
                                    && s.height() > 0.0
                                    && d.width() > 0.0
                                    && d.height() > 0.0
                            );
                            assert_eq!(d.intersect(bound), Some(d));
                            assert_eq!(d.intersect(visible), Some(d));
                            if fit != Fit::Fill {
                                let x = s.width() / d.width();
                                let y = s.height() / d.height();
                                assert!((x - y).abs() <= 1e-8 * x.max(y).max(1.0), "{fit:?} {m:?}");
                            }
                        }
                    }
                }
            }
        }
    }
}
