//! Bounded, deterministic normal-flow layout and display-list foundation.
//! This deliberately is not a full CSS layout engine. Hosts may supply a bounded font measurer.
use crate::{
    css::gradient::{self, GradientLine, LinearGradient},
    html::{Document, NodeId, NodeKind},
    image_fit::{Fit, Position},
    rounded_geometry::{Radii, RoundedRect},
};
use std::{
    borrow::Cow,
    fmt,
    io::{self, Write},
    mem::size_of,
};

/// Adapter for an independently computed cascade. Values are CSS tokens, not trusted numbers.
pub trait StyleSource {
    fn value(&self, node: NodeId, property: &'static str) -> Option<&str>;
}
/// Real adapter for the independently computed author cascade. Text nodes inherit their element style in flow.
impl StyleSource for crate::css::StyleTable {
    fn value(&self, node: NodeId, property: &'static str) -> Option<&str> {
        self.get(node, crate::css::Property::from_name(property)?)
    }
}
#[derive(Default)]
pub struct Unstyled;
impl StyleSource for Unstyled {
    fn value(&self, _: NodeId, _: &'static str) -> Option<&str> {
        None
    }
}

/// Explicit host-owned measurement. The default `layout` remains font-independent.
/// Return the actual nonnegative horizontal advance rounded up to CSS pixels.
/// Text is one line fragment in logical order; the same font and shaping policy
/// must be used by a host's display-list rasterizer.
pub trait TextMeasure {
    fn width(&self, text: &str, font_px: u32) -> Result<u32, Error>;
}
const MEASURE_FRAGMENT_BYTES: usize = 4096;
const MAX_MEASURED_BYTES: usize = 32 * 1024 * 1024;
const MAX_CASE_FRAGMENT_BYTES: usize = 4096;
const MAX_CASE_WORK_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll {
    pub x: u32,
    pub y: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl Rect {
    fn right(self) -> i32 {
        self.x + self.width as i32
    }
    fn bottom(self) -> i32 {
        self.y + self.height as i32
    }
    fn intersect(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        (r > x && b > y).then_some(Self {
            x,
            y,
            width: (r - x).max(0) as u32,
            height: (b - y).max(0) as u32,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);
impl Color {
    pub const BLACK: Self = Self(0, 0, 0, 255);
    pub const WHITE: Self = Self(255, 255, 255, 255);
    pub const TRANSPARENT: Self = Self(0, 0, 0, 0);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextRange {
    pub start: u32,
    pub len: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawKind {
    Fill(Color),
    Text {
        content: TextRange,
        color: Color,
        font_px: u32,
    },
    GradientText {
        content: TextRange,
        font_px: u32,
        owner: NodeId,
    },
    ImagePlaceholder {
        alt: TextRange,
        /// Authored raster mapping, not a resource or paint authority.
        fit: Fit,
        position: Position,
        /// True only when every normal-flow clipping block observed by this
        /// layout pass contains the placeholder on the clipped axes.
        clip_proven: bool,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawCommand {
    pub node: NodeId,
    pub rect: Rect,
    pub kind: DrawKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleCommand<'a> {
    pub command: &'a DrawCommand,
    /// Original rectangle translated by the clamped scroll, before clipping.
    pub viewport_rect: Rect,
    pub clip: Rect,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub visited_nodes: usize,
    pub blocks: usize,
    pub lines: usize,
    /// Real direct absolute boxes placed outside normal flow.
    pub positioned_boxes: usize,
    /// Real one-line atomic inline boxes.
    pub inline_boxes: usize,
    /// Complex inline boxes or unsupported decorative content in the partial subset.
    pub unsupported_inline_boxes: usize,
    /// Unsupported positioning kept in the explicitly partial flow fallback.
    pub unsupported_positioning: usize,
    /// Resource-visibility proof work exhausted; rendering still completes.
    pub image_clip_limit: bool,
    pub gradient_text_groups: usize,
    pub unsupported_gradient_text: usize,
    pub draw_items: usize,
    pub text_bytes: usize,
    /// Retained capacities of this layout's output arenas, not DOM or process RSS.
    pub retained_bytes: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_draw_items: usize,
    pub max_text_bytes: usize,
    pub max_retained_bytes: usize,
    pub max_extent: u32,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_nodes: 250_000,
            max_depth: 128,
            max_draw_items: 200_000,
            max_text_bytes: 8 * 1024 * 1024,
            max_retained_bytes: 32 * 1024 * 1024,
            max_extent: 1_000_000,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidLimits,
    InvalidViewport,
    InvalidDom,
    Limit(&'static str),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLimits => write!(f, "invalid layout limits"),
            Self::InvalidViewport => write!(f, "invalid viewport"),
            Self::InvalidDom => write!(f, "invalid DOM links"),
            Self::Limit(kind) => write!(f, "layout resource limit: {kind}"),
        }
    }
}
impl std::error::Error for Error {}

const MAX_GRADIENT_GROUPS: usize = 128;
pub const MAX_GRADIENT_COMMANDS: usize = 256;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientPaint {
    pub owner: NodeId,
    pub ramp: LinearGradient,
    pub line: GradientLine,
}
// Optional paint-only metadata, with a bounded candidate and final arena.
const MAX_ROUNDED_BACKGROUNDS: usize = 256;
const MAX_ROUNDED_CANDIDATE_CHECKS: usize = 4096;
const MAX_ROUNDED_SCAN: usize = 200_000;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoundedBackground {
    pub owner: NodeId,
    pub rect: Rect,
    pub color: Color,
    pub shape: RoundedRect,
}
struct RoundedCandidate {
    owner: NodeId,
    radii: Radii,
    seen: Option<DrawCommand>,
    ambiguous: bool,
}
#[derive(Debug)]
pub struct DisplayList {
    viewport: Viewport,
    page: Viewport,
    commands: Vec<DrawCommand>,
    text: String,
    gradients: Vec<GradientPaint>,
    rounded: Vec<RoundedBackground>,
    stats: Stats,
}
impl DisplayList {
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }
    pub fn page_size(&self) -> Viewport {
        self.page
    }
    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }
    pub fn gradient(&self, owner: NodeId) -> Option<&GradientPaint> {
        self.gradients
            .binary_search_by_key(&owner, |g| g.owner)
            .ok()
            .map(|i| &self.gradients[i])
    }
    /// Optional rounded solid-background metadata for the exact final Fill
    /// command. Rectangular commands, hit testing and resource visibility
    /// remain unchanged; hosts do not use this metadata yet.
    pub fn rounded_background(&self, command: &DrawCommand) -> Option<&RoundedBackground> {
        let DrawKind::Fill(color) = command.kind else {
            return None;
        };
        let index = self
            .rounded
            .binary_search_by_key(&command.node, |item| item.owner)
            .ok()?;
        let item = &self.rounded[index];
        (item.rect == command.rect && item.color == color).then_some(item)
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn text(&self, range: TextRange) -> Option<&str> {
        let start = range.start as usize;
        let end = start.checked_add(range.len as usize)?;
        self.text.get(start..end)
    }
    pub fn clamp_scroll(&self, scroll: Scroll) -> Scroll {
        Scroll {
            x: scroll
                .x
                .min(self.page.width.saturating_sub(self.viewport.width)),
            y: scroll
                .y
                .min(self.page.height.saturating_sub(self.viewport.height)),
        }
    }
    pub fn visible(&self, scroll: Scroll) -> impl DoubleEndedIterator<Item = VisibleCommand<'_>> {
        let scroll = self.clamp_scroll(scroll);
        let vp = Rect {
            x: 0,
            y: 0,
            width: self.viewport.width,
            height: self.viewport.height,
        };
        self.commands.iter().filter_map(move |command| {
            let viewport_rect = Rect {
                x: command.rect.x - scroll.x as i32,
                y: command.rect.y - scroll.y as i32,
                ..command.rect
            };
            Some(VisibleCommand {
                command,
                viewport_rect,
                clip: viewport_rect.intersect(vp)?,
            })
        })
    }
    /// Hit the topmost visible paint command in viewport CSS pixels. This is display geometry,
    /// not a browser event target: transparent boxes and pointer-events are not modeled.
    pub fn hit_test(&self, scroll: Scroll, x: i32, y: i32) -> Option<VisibleCommand<'_>> {
        if x < 0 || y < 0 || x >= self.viewport.width as i32 || y >= self.viewport.height as i32 {
            return None;
        }
        self.visible(scroll).rev().find(|item| {
            x >= item.clip.x && x < item.clip.right() && y >= item.clip.y && y < item.clip.bottom()
        })
    }
    /// Silent local geometry preview: no URLs, script, font or image loading.
    pub fn write_svg(&self, mut out: impl Write, scroll: Scroll) -> io::Result<()> {
        writeln!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">"#,
            self.viewport.width, self.viewport.height, self.viewport.width, self.viewport.height
        )?;
        writeln!(
            out,
            r#"<rect width="100%" height="100%" fill="white"/><defs><clipPath id="viewport"><rect width="100%" height="100%"/></clipPath>"#
        )?;
        let scroll = self.clamp_scroll(scroll);
        for g in &self.gradients {
            writeln!(
                out,
                r#"<linearGradient id="gradient-{}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}" color-interpolation="sRGB">"#,
                g.owner.index(),
                g.line.start[0] - scroll.x as f64,
                g.line.start[1] - scroll.y as f64,
                g.line.end[0] - scroll.x as f64,
                g.line.end[1] - scroll.y as f64
            )?;
            for stop in g.ramp.stops() {
                let [r, bg, b, a] = stop.rgba;
                writeln!(
                    out,
                    r#"<stop offset="{}" stop-color="rgb({},{},{})" stop-opacity="{}"/>"#,
                    stop.offset as f64 / gradient::STOP_END as f64,
                    r,
                    bg,
                    b,
                    a as f64 / 255.0
                )?;
            }
            writeln!(out, "</linearGradient>")?;
        }
        writeln!(out, r#"</defs><g clip-path="url(#viewport)">"#)?;
        for item in self.visible(scroll) {
            let r = item.viewport_rect;
            match item.command.kind {
                DrawKind::Fill(c) => svg_rect(&mut out, r, c)?,
                DrawKind::Text {
                    content,
                    color,
                    font_px,
                } => {
                    if let Some(text) = self.text(content) {
                        svg_text(&mut out, r, text, color, font_px)?;
                    }
                }
                DrawKind::GradientText {
                    content,
                    font_px,
                    owner,
                } => {
                    if let Some(text) = self.text(content) {
                        write!(
                            out,
                            r#"<text x="{}" y="{}" font-family="monospace" font-size="{}" textLength="{}" lengthAdjust="spacingAndGlyphs" fill="url(#gradient-{})" xml:space="preserve">"#,
                            r.x,
                            r.y + font_px as i32,
                            font_px,
                            r.width,
                            owner.index()
                        )?;
                        svg_text_content(&mut out, text)?;
                    }
                }
                DrawKind::ImagePlaceholder { alt, .. } => {
                    svg_rect(&mut out, r, Color(225, 229, 235, 255))?;
                    writeln!(
                        out,
                        r##"<path d="M {} {} L {} {} M {} {} L {} {}" stroke="#8795a7" fill="none"/>"##,
                        r.x,
                        r.y,
                        r.right(),
                        r.bottom(),
                        r.right(),
                        r.y,
                        r.x,
                        r.bottom()
                    )?;
                    if let Some(text) = self.text(alt) {
                        svg_text(
                            &mut out,
                            Rect {
                                x: r.x + 3,
                                y: r.y + 2,
                                ..r
                            },
                            text,
                            Color(30, 40, 55, 255),
                            12,
                        )?;
                    }
                }
            }
        }
        writeln!(out, "</g></svg>")
    }
}
fn svg_rect(out: &mut impl Write, r: Rect, c: Color) -> io::Result<()> {
    writeln!(
        out,
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="rgb({},{},{})" fill-opacity="{:.3}"/>"#,
        r.x,
        r.y,
        r.width,
        r.height,
        c.0,
        c.1,
        c.2,
        c.3 as f64 / 255.0
    )
}
fn svg_text(out: &mut impl Write, r: Rect, text: &str, c: Color, font: u32) -> io::Result<()> {
    write!(
        out,
        r#"<text x="{}" y="{}" font-family="monospace" font-size="{}" textLength="{}" lengthAdjust="spacingAndGlyphs" fill="rgb({},{},{})" fill-opacity="{:.3}" xml:space="preserve">"#,
        r.x,
        r.y + font as i32,
        font,
        r.width,
        c.0,
        c.1,
        c.2,
        c.3 as f64 / 255.0
    )?;
    svg_text_content(out, text)
}
fn svg_text_content(out: &mut impl Write, text: &str) -> io::Result<()> {
    for ch in text.chars() {
        match ch {
            '&' => write!(out, "&amp;")?,
            '<' => write!(out, "&lt;")?,
            '>' => write!(out, "&gt;")?,
            '\u{0}'..='\u{8}'
            | '\u{b}'
            | '\u{c}'
            | '\u{e}'..='\u{1f}'
            | '\u{fffe}'
            | '\u{ffff}' => write!(out, "\u{fffd}")?,
            _ => write!(out, "{ch}")?,
        }
    }
    writeln!(out, "</text>")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Display {
    None,
    Inline,
    Block,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum WhiteSpace {
    Normal,
    Pre,
    PreWrap,
    PreLine,
    NoWrap,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum TextCase {
    None,
    Upper,
    Lower,
}
// One deterministic case projection for measurement, intrinsic sizing and
// display strings. Only ASCII letters change; byte length, whitespace,
// non-ASCII text and all original document values remain intact.
fn project_case<'t>(
    text: &'t str,
    case: TextCase,
    work_bytes: &mut usize,
) -> Result<Cow<'t, str>, Error> {
    if case == TextCase::None || text.len() > MAX_CASE_FRAGMENT_BYTES {
        return Ok(Cow::Borrowed(text));
    }
    *work_bytes = work_bytes
        .checked_add(text.len().saturating_mul(2))
        .filter(|n| *n <= MAX_CASE_WORK_BYTES)
        .ok_or(Error::Limit("text transform work"))?;
    let mut transformed = String::new();
    transformed
        .try_reserve_exact(text.len())
        .map_err(|_| Error::Limit("text transform allocation"))?;
    transformed.push_str(text);
    match case {
        TextCase::None => {}
        TextCase::Upper => transformed.make_ascii_uppercase(),
        TextCase::Lower => transformed.make_ascii_lowercase(),
    }
    Ok(Cow::Owned(transformed))
}
#[derive(Clone, Copy)]
struct TextStyle {
    font: u32,
    line: u32,
    color: Color,
    visible: bool,
    whitespace: WhiteSpace,
    align: Align,
    text_case: TextCase,
    case_protected: bool,
    gradient_owner: Option<NodeId>,
    gradient_unsupported: bool,
}
impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font: 16,
            line: 20,
            color: Color::BLACK,
            visible: true,
            whitespace: WhiteSpace::Normal,
            align: Align::Left,
            text_case: TextCase::None,
            case_protected: false,
            gradient_owner: None,
            gradient_unsupported: false,
        }
    }
}
#[derive(Clone, Copy)]
struct Edges {
    top: u32,
    right: u32,
    bottom: u32,
    left: u32,
}
#[derive(Clone, Copy)]
struct Flow {
    x: i32,
    y: i32,
    width: u32,
    used: u32,
    line_height: u32,
    pending_space: bool,
    line_start: usize,
    base_line: u32,
    align: Align,
    list_index: u32,
    // Exact direct replaced child of the narrow aspect-ratio block lane.
    ratio_image: Option<(NodeId, u32)>,
}
impl Flow {
    fn new(x: i32, y: i32, width: u32, style: TextStyle, start: usize) -> Self {
        Self {
            x,
            y,
            width,
            used: 0,
            line_height: 0,
            pending_space: false,
            line_start: start,
            base_line: style.line,
            align: style.align,
            list_index: 0,
            ratio_image: None,
        }
    }
}

fn hidden_tag(tag: &str) -> bool {
    matches!(
        tag,
        "head" | "script" | "style" | "meta" | "title" | "link" | "template" | "noscript" | "base"
    )
}
fn block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "html"
            | "body"
            | "div"
            | "p"
            | "main"
            | "article"
            | "section"
            | "header"
            | "footer"
            | "nav"
            | "aside"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "pre"
            | "blockquote"
            | "figure"
            | "figcaption"
            | "form"
            | "table"
            | "tr"
            | "td"
            | "th"
            | "hr"
            | "details"
            | "summary"
            | "address"
            | "dl"
            | "dt"
            | "dd"
    )
}
fn css_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t' | '\u{c}')
}
// One linear pass over existing text without allocating segments.
// HTML input normally has normalized newlines; a literal CRLF (e.g.
// character references) is still one break within a text node.
fn collapsed_segments(mut text: &str, pre_line: bool) -> impl Iterator<Item = (&str, bool)> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        if pre_line && let Some(i) = text.find(['\r', '\n']) {
            let (segment, rest) = text.split_at(i);
            text = &rest[if rest.starts_with("\r\n") { 2 } else { 1 }..];
            return Some((segment, true));
        }
        Some((std::mem::take(&mut text), false))
    })
}
fn number(s: &str) -> Option<f64> {
    if s.len() > 32 {
        return None;
    };
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.0)
}
fn length(s: &str, basis: u32, font: u32, max: u32, viewport: Viewport) -> Option<u32> {
    let t = s.trim();
    let n = if let Some(math) = crate::css::math::parse(t) {
        math.resolve(
            f64::from(basis),
            f64::from(font),
            Some((viewport.width, viewport.height)),
        )?
    } else if let Some(v) = t.strip_suffix("px") {
        number(v)?
    } else if let Some(v) = t.strip_suffix('%') {
        number(v)? * basis as f64 / 100.0
    } else if let Some(v) = t.strip_suffix("rem") {
        number(v)? * 16.0
    } else if let Some(v) = t.strip_suffix("em") {
        number(v)? * font as f64
    } else if let Some(v) = t.strip_suffix("vmin") {
        number(v)? * viewport.width.min(viewport.height) as f64 / 100.0
    } else if let Some(v) = t.strip_suffix("vmax") {
        number(v)? * viewport.width.max(viewport.height) as f64 / 100.0
    } else if let Some(v) = t.strip_suffix("vw") {
        number(v)? * viewport.width as f64 / 100.0
    } else if let Some(v) = t.strip_suffix("vh") {
        number(v)? * viewport.height as f64 / 100.0
    } else if t == "0" {
        0.0
    } else {
        return None;
    };
    (n <= max as f64).then_some(n.round() as u32)
}
fn color(s: &str) -> Option<Color> {
    match s.trim() {
        "transparent" => Some(Color::TRANSPARENT),
        "black" => Some(Color::BLACK),
        "white" => Some(Color::WHITE),
        "red" => Some(Color(255, 0, 0, 255)),
        "green" => Some(Color(0, 128, 0, 255)),
        "blue" => Some(Color(0, 0, 255, 255)),
        "gray" | "grey" => Some(Color(128, 128, 128, 255)),
        "yellow" => Some(Color(255, 255, 0, 255)),
        _ => {
            let h = s.trim().strip_prefix('#')?;
            let n = |a: &str| u8::from_str_radix(a, 16).ok();
            if !h.is_ascii() {
                return None;
            }
            match h.len() {
                3 | 4 => Some(Color(
                    n(&h[0..1])? * 17,
                    n(&h[1..2])? * 17,
                    n(&h[2..3])? * 17,
                    if h.len() == 4 { n(&h[3..4])? * 17 } else { 255 },
                )),
                6 | 8 => Some(Color(
                    n(&h[0..2])?,
                    n(&h[2..4])?,
                    n(&h[4..6])?,
                    if h.len() == 8 { n(&h[6..8])? } else { 255 },
                )),
                _ => None,
            }
        }
    }
}

// Single-line flex layout is intentionally bounded independently of ordinary
// flow. The plan and paint metadata are temporary; retained output is still
// governed by the existing display-list budget.
const MAX_FLEX_ITEMS: usize = 1024;
const MAX_FLEX_INTRINSIC_BYTES: usize = 512;
const MAX_ACTIVE_FLEX_ITEMS: usize = 4096;
const MAX_FLEX_TRANSLATED_COMMANDS: usize = 2_000_000;
const MAX_INLINE_BOXES: usize = 4096;
const MAX_INLINE_SCAN: usize = 24;
const MAX_POSITIONED_CHILDREN: usize = 128;
const MAX_POSITIONED_BOXES: usize = 4096;
const MAX_POSITIONED_PAINT_WORK: usize = 2_000_000;
#[derive(Clone, Copy)]
struct AbsoluteItem {
    node: NodeId,
    z: i32,
}
struct AbsolutePlan {
    items: Vec<AbsoluteItem>,
    skip: Vec<NodeId>,
}
struct FlexContainer<'a> {
    minimum_inner_height: u32,
    definite_height: bool,
    skip: &'a [NodeId],
}
#[derive(Clone, Copy)]
struct BlockSizing {
    basis: u32,
    intrinsic_content: Option<u32>,
    flex_item: bool,
    positioned_inner_height: Option<u32>,
}
#[derive(Clone, Copy)]
struct BlockPaint {
    rect: Rect,
    margin: Edges,
    border: [u32; 4],
    fill: Option<usize>,
    border_draw: [Option<usize>; 4],
    auto_height: bool,
    has_positioned_children: bool,
}
#[derive(Clone, Copy)]
struct FlexPlan {
    node: NodeId,
    intrinsic_content: Option<u32>,
}
#[derive(Clone, Copy)]
struct GridPlanItem {
    node: NodeId,
    row: usize,
    x_offset: u32,
    width: u32,
}
#[derive(Clone, Copy)]
struct FlexPaint {
    start: usize,
    end: usize,
    width: u32,
    height: u32,
    block: Option<BlockPaint>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum FlexAxis {
    Row,
    Column,
}
#[derive(Clone, Copy)]
enum FlexAlign {
    Start,
    End,
    Center,
    Stretch,
}
#[derive(Clone, Copy)]
enum FlexJustify {
    Start,
    End,
    Center,
    Between,
    Around,
    Evenly,
}
#[derive(Clone, Copy)]
struct FlexSettings {
    axis: FlexAxis,
    align: FlexAlign,
    justify: FlexJustify,
    minimum_inner_height: u32,
    main_gap: u32,
    row_gap: u32,
    wrap: bool,
}
impl FlexJustify {
    fn offset(self, spare: u32, i: usize, n: usize) -> u32 {
        let s = u64::from(spare);
        let i = i as u64;
        let n = n as u64;
        match self {
            Self::Start => 0,
            Self::End => spare,
            Self::Center => spare / 2,
            Self::Between if n > 1 => (s * i / (n - 1)) as u32,
            Self::Around if n > 0 => (s * (2 * i + 1) / (2 * n)) as u32,
            Self::Evenly => (s * (i + 1) / (n + 1)) as u32,
            _ => 0,
        }
    }
}

struct Engine<'a> {
    doc: &'a Document,
    styles: &'a dyn StyleSource,
    measure: Option<&'a dyn TextMeasure>,
    measured_bytes: usize,
    case_work_bytes: usize,
    active_flex_items: usize,
    translated_flex_commands: usize,
    positioned_paint_work: usize,
    image_clip_work: usize,
    planned_positioned_boxes: usize,
    canvas_source: Option<NodeId>,
    rounded_candidates: Vec<RoundedCandidate>,
    rounded_checks: usize,
    limits: Limits,
    out: DisplayList,
}
impl Engine<'_> {
    // Record provenance only when an actual modeled, borderless, static solid
    // background was emitted. No geometry, command or paint authority changes.
    fn remember_rounded_background(&mut self, id: NodeId, border: [u32; 4]) {
        if id == self.doc.root()
            || id == self.doc.html()
            || id == self.doc.body()
            || self.canvas_source == Some(id)
            || border != [0; 4]
        {
            return;
        }
        let Some(value) = self.get(id, "border-radius") else {
            return;
        };
        if value == "0px" || self.rounded_checks >= MAX_ROUNDED_CANDIDATE_CHECKS {
            return;
        }
        // The borrowed style value is consumed before recording the check.
        let radii = Radii::parse(value);
        self.rounded_checks += 1;
        let Some(radii) = radii else {
            return;
        };
        if radii.is_zero()
            || !matches!(self.get(id, "background-image"), None | Some("none"))
            || !matches!(self.get(id, "background-clip"), None | Some("border-box"))
            || !matches!(self.get(id, "position"), None | Some("static"))
            || !matches!(self.get(id, "opacity"), None | Some("1"))
            || ["overflow-x", "overflow-y"]
                .into_iter()
                .any(|property| !matches!(self.get(id, property), None | Some("visible")))
        {
            return;
        }
        match self
            .rounded_candidates
            .binary_search_by_key(&id, |candidate| candidate.owner)
        {
            Ok(index) => self.rounded_candidates[index].ambiguous = true,
            Err(index) if self.rounded_candidates.len() < MAX_ROUNDED_BACKGROUNDS => {
                if self.rounded_candidates.capacity() == 0
                    && self
                        .rounded_candidates
                        .try_reserve_exact(MAX_ROUNDED_BACKGROUNDS)
                        .is_err()
                {
                    return;
                }
                self.rounded_candidates.insert(
                    index,
                    RoundedCandidate {
                        owner: id,
                        radii,
                        seen: None,
                        ambiguous: false,
                    },
                );
            }
            Err(_) => {}
        }
    }

    fn finish_rounded_backgrounds(&mut self) {
        if self.rounded_candidates.is_empty() || self.out.commands.len() > MAX_ROUNDED_SCAN {
            return;
        }
        // Normalize only the final geometry after all line alignment, block
        // resizing, flex/grid translation and absolute positioning. Reject
        // any owner with more than one Fill command, regardless of color.
        for command in &self.out.commands {
            if !matches!(command.kind, DrawKind::Fill(_)) {
                continue;
            }
            if let Ok(index) = self
                .rounded_candidates
                .binary_search_by_key(&command.node, |candidate| candidate.owner)
            {
                let candidate = &mut self.rounded_candidates[index];
                if candidate.seen.is_some() {
                    candidate.ambiguous = true;
                } else {
                    candidate.seen = Some(*command);
                }
            }
        }
        // Do not consume any budget needed by the already committed baseline
        // commands, text or gradients. Missing capacity means no metadata.
        let max = (self
            .limits
            .max_retained_bytes
            .saturating_sub(self.retained())
            / size_of::<RoundedBackground>())
        .min(self.rounded_candidates.len());
        if self.out.rounded.try_reserve_exact(max).is_err()
            || self.retained() > self.limits.max_retained_bytes
        {
            self.out.rounded = Vec::new();
            return;
        }
        for candidate in &self.rounded_candidates {
            if self.out.rounded.len() >= max {
                break;
            }
            if candidate.ambiguous {
                continue;
            }
            let Some(command) = candidate.seen else {
                continue;
            };
            let DrawKind::Fill(color) = command.kind else {
                continue;
            };
            let Some(shape) = candidate
                .radii
                .resolve(command.rect.width, command.rect.height)
            else {
                continue;
            };
            if shape.radii_subpixels() == [[0, 0]; 4] {
                continue;
            }
            self.out.rounded.push(RoundedBackground {
                owner: candidate.owner,
                rect: command.rect,
                color,
                shape,
            });
        }
    }

    fn finish_gradients(&mut self) {
        // Only final translated geometry may authorize a gradient. Bounded
        // owner table, at most 128 groups; each must be one contiguous line.
        let mut groups: Vec<(NodeId, Rect, bool)> = Vec::new();
        if !self
            .out
            .commands
            .iter()
            .any(|c| matches!(c.kind, DrawKind::GradientText { .. }))
        {
            return;
        }
        let count = self
            .out
            .commands
            .iter()
            .filter(|c| matches!(c.kind, DrawKind::GradientText { .. }))
            .count();
        if count <= MAX_GRADIENT_COMMANDS && groups.try_reserve_exact(MAX_GRADIENT_GROUPS).is_ok() {
            for c in &self.out.commands {
                let DrawKind::GradientText { owner, .. } = c.kind else {
                    continue;
                };
                let r = c.rect;
                match groups.binary_search_by_key(&owner, |g| g.0) {
                    Ok(i) => {
                        let (_, prior, valid) = &mut groups[i];
                        if r.y != prior.y
                            || r.height != prior.height
                            || r.x > prior.right()
                            || r.right() < prior.x
                            || r.width == 0
                            || r.height == 0
                        {
                            *valid = false;
                        } else {
                            let right = prior.right().max(r.right());
                            prior.x = prior.x.min(r.x);
                            prior.width = (right - prior.x) as u32;
                        }
                    }
                    Err(i) if groups.len() < MAX_GRADIENT_GROUPS => {
                        groups.insert(i, (owner, r, r.width > 0 && r.height > 0))
                    }
                    Err(_) => {}
                }
            }
        }
        let max = (self
            .limits
            .max_retained_bytes
            .saturating_sub(self.retained())
            / size_of::<GradientPaint>())
        .min(groups.len());
        if self.out.gradients.try_reserve_exact(max).is_ok()
            && self.retained() <= self.limits.max_retained_bytes
        {
            for (owner, r, valid) in groups {
                if self.out.gradients.len() >= max {
                    break;
                }
                if !valid {
                    continue;
                }
                let Some(ramp) = self
                    .get(owner, "background-image")
                    .and_then(gradient::parse)
                else {
                    continue;
                };
                // Native shader parity is in the opaque legacy-color lane.
                // Keep alpha-stop text explicit unsupported until both
                // native hosts share verified interpolation semantics.
                if ramp.stops().iter().any(|stop| stop.rgba[3] != 255) {
                    continue;
                }
                let Some(line) = ramp.line(r.x as f64, r.y as f64, r.width as f64, r.height as f64)
                else {
                    continue;
                };
                self.out.gradients.push(GradientPaint { owner, ramp, line });
            }
        }
        if self.retained() > self.limits.max_retained_bytes {
            self.out.gradients = Vec::new();
        }
        let retained = &self.out.gradients;
        let before = self.out.commands.len();
        self.out.commands.retain(|c|!matches!(c.kind,DrawKind::GradientText{owner,..} if retained.binary_search_by_key(&owner,|g|g.owner).is_err()));
        self.out.stats.gradient_text_groups = retained.len();
        self.out.stats.unsupported_gradient_text += before - self.out.commands.len();
    }
    fn retained(&self) -> usize {
        self.out.commands.capacity() * size_of::<DrawCommand>()
            + self.out.text.capacity()
            + self.out.gradients.capacity() * size_of::<GradientPaint>()
            + self.out.rounded.capacity() * size_of::<RoundedBackground>()
    }
    fn reserve_item(&mut self) -> Result<(), Error> {
        if self.out.commands.len() >= self.limits.max_draw_items {
            return Err(Error::Limit("draw items"));
        }
        if self.out.commands.len() == self.out.commands.capacity() {
            let cap = self.out.commands.capacity();
            let next = cap
                .max(16)
                .saturating_mul(2)
                .min(self.limits.max_draw_items)
                .max(cap + 1);
            let available = self
                .limits
                .max_retained_bytes
                .saturating_sub(self.out.text.capacity())
                / size_of::<DrawCommand>();
            let next = next.min(available);
            if next <= cap {
                return Err(Error::Limit("retained bytes"));
            }
            self.out
                .commands
                .try_reserve_exact(next - cap)
                .map_err(|_| Error::Limit("draw allocation"))?;
            if self.retained() > self.limits.max_retained_bytes {
                return Err(Error::Limit("retained bytes"));
            }
        }
        Ok(())
    }
    fn text_range(&mut self, text: &str) -> Result<TextRange, Error> {
        let len = self
            .out
            .text
            .len()
            .checked_add(text.len())
            .filter(|n| *n <= self.limits.max_text_bytes)
            .ok_or(Error::Limit("text bytes"))?;
        if len > self.out.text.capacity() {
            let cap = self.out.text.capacity();
            let available = self
                .limits
                .max_retained_bytes
                .saturating_sub(self.out.commands.capacity() * size_of::<DrawCommand>());
            let next = cap
                .max(128)
                .saturating_mul(2)
                .max(len)
                .min(self.limits.max_text_bytes)
                .min(available);
            if next < len {
                return Err(Error::Limit("retained bytes"));
            }
            self.out
                .text
                .try_reserve_exact(next - self.out.text.len())
                .map_err(|_| Error::Limit("text allocation"))?;
            if self.retained() > self.limits.max_retained_bytes {
                return Err(Error::Limit("retained bytes"));
            }
        }
        let range = TextRange {
            start: self.out.text.len() as u32,
            len: text.len() as u32,
        };
        self.out.text.push_str(text);
        Ok(range)
    }
    fn bound(&mut self, r: Rect) -> Result<(), Error> {
        let max = self.limits.max_extent as i64;
        let right = r.x as i64 + r.width as i64;
        let bottom = r.y as i64 + r.height as i64;
        if r.x < 0 || r.y < 0 || right > max || bottom > max {
            return Err(Error::Limit("page extent"));
        }
        self.out.page.width = self.out.page.width.max(right as u32);
        self.out.page.height = self.out.page.height.max(bottom as u32);
        Ok(())
    }
    fn push(&mut self, cmd: DrawCommand) -> Result<usize, Error> {
        self.bound(cmd.rect)?;
        self.reserve_item()?;
        let at = self.out.commands.len();
        self.out.commands.push(cmd);
        Ok(at)
    }
    fn get(&self, id: NodeId, p: &'static str) -> Option<&str> {
        self.styles.value(id, p)
    }
    fn text_style(&self, id: NodeId, parent: TextStyle) -> TextStyle {
        let mut s = parent;
        // Never reinterpret editable text/control contents as authored visual
        // casing. Protection is inherited conservatively even on nested nodes.
        s.case_protected = parent.case_protected
            || self.doc.node(id).is_some_and(|node| {
                matches!(&node.kind, NodeKind::Element { name, attributes }
                    if matches!(name.as_str(), "input" | "textarea" | "select" | "option" | "optgroup")
                        || attributes.iter().any(|a| a.name == "contenteditable"))
            });
        if s.case_protected {
            s.text_case = TextCase::None;
        } else if let Some(value) = self.get(id, "text-transform") {
            s.text_case = match value {
                "uppercase" => TextCase::Upper,
                "lowercase" => TextCase::Lower,
                _ => TextCase::None,
            };
        }
        // Relative font-size from an unresolved inherited cascade is ambiguous. Only absolute px/keywords/rem are interpreted here.
        if let Some(v) = self.get(id, "font-size") {
            let f = match v.trim() {
                "xx-small" => Some(9),
                "x-small" => Some(11),
                "small" => Some(13),
                "medium" => Some(16),
                "large" => Some(18),
                "x-large" => Some(24),
                "xx-large" => Some(32),
                "xxx-large" => Some(48),
                x if x == "0" || x.ends_with("px") || x.ends_with("rem") => {
                    length(x, 16, 16, 256, self.out.viewport)
                }
                _ => None,
            };
            if let Some(f) = f {
                s.font = f;
            }
        }
        if s.font != parent.font {
            s.line = (s.font * 5).div_ceil(4);
        }
        if let Some(v) = self.get(id, "line-height") {
            if v == "normal" {
                s.line = (s.font * 5).div_ceil(4);
            }
            let lh = length(v, s.font, s.font, 1024, self.out.viewport).or_else(|| {
                number(v)
                    .filter(|n| *n <= 64.0)
                    .map(|n| (n * s.font as f64).round() as u32)
            });
            if let Some(lh) = lh.filter(|lh| *lh > 0) {
                s.line = lh.max(s.font);
            }
        }
        if let Some(c) = self.get(id, "color").and_then(color) {
            s.color = c;
        }
        // This subset supports a direct-text, ordinary inline owner only.
        // Mark nested/box/position ambiguity rather than inventing a solid
        // foreground or a gradient on unrelated fragments.
        s.gradient_owner = None;
        s.gradient_unsupported = parent.gradient_unsupported;
        if s.color.3 == 0 && self.get(id, "background-clip") == Some("text") {
            s.gradient_unsupported = true;
            let position = self.get(id, "position");
            let simple_position = matches!(position, None | Some("static" | "relative"))
                && (position != Some("relative")
                    || ["top", "right", "bottom", "left"]
                        .into_iter()
                        .all(|p| matches!(self.get(id, p), None | Some("auto" | "0" | "0px"))));
            let small_children = self.doc.children(id).take(33).count() <= 32
                && self.doc.children(id).take(32).all(|child| {
                    self.doc
                        .node(child)
                        .is_some_and(|n| matches!(n.kind, NodeKind::Text(_) | NodeKind::Comment(_)))
                });
            if self.get(id, "display") == Some("inline")
                && simple_position
                && small_children
                && matches!(self.get(id, "opacity"), None | Some("1"))
                && [
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                ]
                .into_iter()
                .all(|p| matches!(self.get(id, p), None | Some("0" | "0px")))
                && [
                    "border-top-style",
                    "border-right-style",
                    "border-bottom-style",
                    "border-left-style",
                ]
                .into_iter()
                .all(|p| matches!(self.get(id, p), None | Some("none")))
                && self
                    .get(id, "background-image")
                    .is_some_and(|v| v != "none" && v.len() <= 512)
            {
                s.gradient_owner = Some(id);
                s.gradient_unsupported = false;
            }
        }
        if let Some(v) = self.get(id, "visibility") {
            s.visible = match v {
                "hidden" | "collapse" => false,
                "visible" => true,
                _ => s.visible,
            };
        }
        if let Some(v) = self.get(id, "white-space") {
            s.whitespace = match v {
                "pre" => WhiteSpace::Pre,
                "pre-wrap" => WhiteSpace::PreWrap,
                "nowrap" => WhiteSpace::NoWrap,
                "normal" => WhiteSpace::Normal,
                "pre-line" => WhiteSpace::PreLine,
                _ => s.whitespace,
            };
        }
        if let Some(v) = self.get(id, "text-align") {
            s.align = match v {
                "center" => Align::Center,
                "right" | "end" => Align::Right,
                "left" | "start" => Align::Left,
                _ => s.align,
            };
        }
        s
    }
    fn display(&self, id: NodeId, tag: &str) -> Display {
        if hidden_tag(tag) {
            return Display::None;
        }
        match self.get(id, "display") {
            Some("none") => Display::None,
            Some("inline" | "inline-block" | "inline-flex" | "contents") => Display::Inline,
            Some(
                "block" | "list-item" | "table" | "table-row" | "table-cell" | "table-row-group"
                | "table-header-group" | "table-footer-group" | "table-caption" | "flow-root"
                | "flex" | "grid",
            ) => Display::Block,
            _ => {
                if block_tag(tag) {
                    Display::Block
                } else {
                    Display::Inline
                }
            }
        }
    }
    fn len(&self, id: NodeId, prop: &'static str, basis: u32, font: u32) -> Option<u32> {
        self.get(id, prop)
            .and_then(|v| length(v, basis, font, self.limits.max_extent, self.out.viewport))
    }
    // CSS gap order is row then column. Percentages on an indefinite
    // block axis use zero in flex; grid's cyclic percentages remain unsupported.
    fn gaps(
        &self,
        id: NodeId,
        width: u32,
        height: u32,
        font: u32,
        grid: bool,
    ) -> Option<(u32, u32)> {
        let (values, count) =
            crate::css::math::parts::<2>(self.get(id, "gap").unwrap_or("normal"))?;
        let row = values[0];
        let column = if count == 2 { values[1] } else { row };
        if grid && (crate::css::math::has_percent(row) || crate::css::math::has_percent(column)) {
            return None;
        }
        let resolve = |value, basis| {
            if value == "normal" {
                Some(0)
            } else {
                length(
                    value,
                    basis,
                    font,
                    self.limits.max_extent,
                    self.out.viewport,
                )
            }
        };
        Some((resolve(row, height)?, resolve(column, width)?))
    }
    fn edges(
        &self,
        id: NodeId,
        props: [&'static str; 4],
        basis: u32,
        font: u32,
        default: u32,
    ) -> Edges {
        let a = props.map(|p| {
            if self.get(id, p) == Some("auto") {
                0
            } else {
                self.len(id, p, basis, font).unwrap_or(default)
            }
        });
        Edges {
            top: a[0],
            right: a[1],
            bottom: a[2],
            left: a[3],
        }
    }
    fn borders(&self, id: NodeId, style: TextStyle) -> ([u32; 4], [Color; 4]) {
        let widths = [
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ];
        let kinds = [
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
        ];
        let colors = [
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ];
        let mut w = [0; 4];
        let mut c = [style.color; 4];
        for i in 0..4 {
            if !matches!(self.get(id, kinds[i]), Some("none" | "hidden") | None) {
                w[i] = match self.get(id, widths[i]) {
                    Some("thin") => 1,
                    Some("thick") => 5,
                    Some("medium") | None => 3,
                    Some(v) => length(v, 0, style.font, self.limits.max_extent, self.out.viewport)
                        .unwrap_or(0),
                };
                c[i] = self
                    .get(id, colors[i])
                    .and_then(color)
                    .unwrap_or(style.color);
            }
        }
        (w, c)
    }
    fn flush(&mut self, f: &mut Flow, force: bool) -> Result<(), Error> {
        if f.used > 0 || f.line_height > 0 || force {
            let h = f.line_height.max(f.base_line);
            let spare = f.width.saturating_sub(f.used);
            let offset = match f.align {
                Align::Left => 0,
                Align::Center => spare / 2,
                Align::Right => spare,
            };
            if offset > 0 {
                for cmd in &mut self.out.commands[f.line_start..] {
                    cmd.rect.x += offset as i32;
                }
            }
            self.bound(Rect {
                x: f.x,
                y: f.y,
                width: f.used,
                height: h,
            })?;
            f.y += h as i32;
            f.used = 0;
            f.line_height = 0;
            self.out.stats.lines += 1;
        }
        f.pending_space = false;
        f.line_start = self.out.commands.len();
        Ok(())
    }
    fn advance(&mut self, f: &mut Flow, w: u32, h: u32) -> Result<Rect, Error> {
        let r = Rect {
            x: f.x + f.used as i32,
            y: f.y,
            width: w,
            height: h,
        };
        self.bound(r)?;
        f.used += w;
        f.line_height = f.line_height.max(h);
        Ok(r)
    }
    fn emit_text(
        &mut self,
        id: NodeId,
        txt: &str,
        w: u32,
        s: TextStyle,
        f: &mut Flow,
    ) -> Result<(), Error> {
        let r = self.advance(f, w, s.line)?;
        if !s.visible || txt.is_empty() {
            return Ok(());
        }
        if s.color.3 == 0 {
            if let Some(owner) = s.gradient_owner {
                // A collapsed space before the first painted fragment may
                // originate outside this inline owner. It still advances
                // flow; remove the blank prefix from the gradient glyph box.
                let first=!self.out.commands.last().is_some_and(|c|c.rect.y==r.y&&matches!(c.kind,DrawKind::GradientText{owner:previous,..} if previous==owner));
                let text = if first {
                    txt.trim_start_matches(css_space)
                } else {
                    txt
                };
                if text.is_empty() {
                    return Ok(());
                }
                let mut r = r;
                if text.len() != txt.len() {
                    let actual = if self.measure.is_some() {
                        self.measured_width(text, s.font)?
                    } else {
                        r.width.saturating_sub(
                            (s.font * 3)
                                .div_ceil(5)
                                .saturating_mul((txt.len() - text.len()) as u32),
                        )
                    };
                    if actual > r.width {
                        self.out.stats.unsupported_gradient_text += 1;
                        return Ok(());
                    }
                    r.x += (r.width - actual) as i32;
                    r.width = actual;
                }
                let content = self.text_range(text)?;
                self.push(DrawCommand {
                    node: id,
                    rect: r,
                    kind: DrawKind::GradientText {
                        content,
                        font_px: s.font,
                        owner,
                    },
                })?;
            } else if s.gradient_unsupported {
                self.out.stats.unsupported_gradient_text += 1;
            }
            return Ok(());
        }
        let content = self.text_range(txt)?;
        if self.measure.is_none()
            && let Some(last) = self.out.commands.last_mut()
            && last.node == id
            && last.rect.y == r.y
            && last.rect.right() == r.x
            && last.rect.height == r.height
            && let DrawKind::Text {
                content: old,
                color,
                font_px,
            } = &mut last.kind
            && *color == s.color
            && *font_px == s.font
            && old.start + old.len == content.start
        {
            old.len += content.len;
            last.rect.width += r.width;
            return Ok(());
        }
        self.push(DrawCommand {
            node: id,
            rect: r,
            kind: DrawKind::Text {
                content,
                color: s.color,
                font_px: s.font,
            },
        })?;
        Ok(())
    }
    fn word(
        &mut self,
        id: NodeId,
        word: &str,
        s: TextStyle,
        f: &mut Flow,
        wrap: bool,
        advance: u32,
    ) -> Result<(), Error> {
        let count = word.chars().count();
        let total = (count as u64) * (advance as u64);
        if f.pending_space && f.used > 0 {
            if wrap && total + advance as u64 + f.used as u64 > f.width as u64 {
                self.flush(f, false)?;
            } else {
                self.emit_text(id, " ", advance, s, f)?;
            }
        }
        f.pending_space = false;
        if wrap && f.used > 0 && total + f.used as u64 > f.width as u64 {
            self.flush(f, false)?;
        }
        if !wrap || total <= f.width as u64 {
            if total > self.limits.max_extent as u64 {
                return Err(Error::Limit("text advance"));
            }
            return self.emit_text(id, word, total as u32, s, f);
        }
        // Single pass over a long token; split at codepoint boundaries rather than allocate substrings.
        let per_line = (f.width / advance).max(1) as usize;
        let mut at = 0;
        let mut n = 0;
        for (i, _) in word.char_indices() {
            if n == per_line {
                self.emit_text(id, &word[at..i], advance * n as u32, s, f)?;
                self.flush(f, false)?;
                at = i;
                n = 0;
            }
            n += 1;
        }
        if n > 0 {
            self.emit_text(id, &word[at..], advance * n as u32, s, f)?;
        }
        Ok(())
    }
    fn measured_width(&mut self, text: &str, font: u32) -> Result<u32, Error> {
        if text.len() > MEASURE_FRAGMENT_BYTES {
            return Err(Error::Limit("shaped line fragment bytes"));
        }
        self.measured_bytes = self
            .measured_bytes
            .checked_add(text.len())
            .filter(|n| *n <= MAX_MEASURED_BYTES)
            .ok_or(Error::Limit("text measurement work"))?;
        let width = self
            .measure
            .ok_or(Error::Limit("text measurer"))?
            .width(text, font)?;
        if width > self.limits.max_extent {
            return Err(Error::Limit("text advance"));
        }
        Ok(width)
    }
    // A paint command is a complete measured line fragment from one text node.
    // Measuring the accumulated fragment (not independent scalars/words) keeps
    // kerning, contextual forms, ligatures and bidi consistent with the painter.
    // Fragments do not cross DOM nodes; full CSS paragraph bidi is future work.
    #[allow(clippy::too_many_arguments)]
    fn measured_piece(
        &mut self,
        id: NodeId,
        text: &str,
        leading_space: bool,
        wrap: bool,
        s: TextStyle,
        f: &mut Flow,
        line: &mut String,
        width: &mut u32,
    ) -> Result<(), Error> {
        let old_len = line.len();
        let sep = usize::from(leading_space);
        if old_len
            .checked_add(sep)
            .and_then(|n| n.checked_add(text.len()))
            .is_none_or(|n| n > MEASURE_FRAGMENT_BYTES)
        {
            if !wrap || line.is_empty() {
                return Err(Error::Limit("shaped line fragment bytes"));
            }
            self.emit_text(id, line, *width, s, f)?;
            self.flush(f, false)?;
            line.clear();
            *width = 0;
            return self.measured_piece(id, text, false, false, s, f, line, width);
        }
        if leading_space {
            line.push(' ');
        }
        line.push_str(text);
        let candidate = self.measured_width(line, s.font)?;
        if wrap
            && (old_len > 0 || f.used > 0)
            && (u64::from(candidate) + u64::from(f.used) > u64::from(f.width))
        {
            line.truncate(old_len);
            if !line.is_empty() {
                self.emit_text(id, line, *width, s, f)?;
            }
            self.flush(f, false)?;
            line.clear();
            line.push_str(text);
            *width = self.measured_width(line, s.font)?;
        } else {
            *width = candidate;
        }
        Ok(())
    }
    fn measured_text(
        &mut self,
        id: NodeId,
        t: &str,
        s: TextStyle,
        f: &mut Flow,
    ) -> Result<(), Error> {
        let mut line = String::new();
        let mut width = 0;
        match s.whitespace {
            WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine => {
                let wrap = s.whitespace != WhiteSpace::NoWrap;
                for (segment, break_after) in
                    collapsed_segments(t, s.whitespace == WhiteSpace::PreLine)
                {
                    let mut start = None;
                    for (i, c) in segment.char_indices() {
                        if css_space(c) {
                            if let Some(a) = start.take() {
                                let leading = f.pending_space && (f.used > 0 || !line.is_empty());
                                self.measured_piece(
                                    id,
                                    &segment[a..i],
                                    leading,
                                    wrap,
                                    s,
                                    f,
                                    &mut line,
                                    &mut width,
                                )?;
                            }
                            f.pending_space = true;
                        } else if start.is_none() {
                            start = Some(i);
                        }
                    }
                    if let Some(a) = start {
                        let leading = f.pending_space && (f.used > 0 || !line.is_empty());
                        self.measured_piece(
                            id,
                            &segment[a..],
                            leading,
                            wrap,
                            s,
                            f,
                            &mut line,
                            &mut width,
                        )?;
                        f.pending_space = false;
                    }
                    if break_after {
                        if !line.is_empty() {
                            self.emit_text(id, &line, width, s, f)?;
                        }
                        line.clear();
                        width = 0;
                        f.line_height = f.line_height.max(s.line);
                        self.flush(f, true)?;
                    }
                }
            }
            WhiteSpace::Pre | WhiteSpace::PreWrap => {
                let wrap = s.whitespace == WhiteSpace::PreWrap;
                f.pending_space = false;
                let mut from = 0;
                let mut cr = false;
                for (i, c) in t.char_indices() {
                    if !matches!(c, '\r' | '\n' | '\t' | ' ') {
                        cr = false;
                        continue;
                    }
                    if from < i {
                        self.measured_piece(
                            id,
                            &t[from..i],
                            false,
                            wrap,
                            s,
                            f,
                            &mut line,
                            &mut width,
                        )?;
                    }
                    from = i + c.len_utf8();
                    if c == '\n' && cr {
                        cr = false;
                        continue;
                    }
                    cr = c == '\r';
                    if matches!(c, '\n' | '\r') {
                        if !line.is_empty() {
                            self.emit_text(id, &line, width, s, f)?;
                        }
                        self.flush(f, true)?;
                        line.clear();
                        width = 0;
                    } else {
                        // Explicit simplified tab policy (four spaces); no glyph
                        // or grapheme splitting to manufacture a fitting width.
                        let piece = if c == '\t' { "    " } else { " " };
                        self.measured_piece(id, piece, false, wrap, s, f, &mut line, &mut width)?;
                    }
                }
                if from < t.len() {
                    self.measured_piece(id, &t[from..], false, wrap, s, f, &mut line, &mut width)?;
                }
            }
        }
        if !line.is_empty() {
            self.emit_text(id, &line, width, s, f)?;
        }
        Ok(())
    }
    fn presented_text<'t>(
        &mut self,
        text: &'t str,
        style: TextStyle,
    ) -> Result<Cow<'t, str>, Error> {
        project_case(text, style.text_case, &mut self.case_work_bytes)
    }
    fn text(&mut self, id: NodeId, t: &str, s: TextStyle, f: &mut Flow) -> Result<(), Error> {
        if s.font == 0 {
            return Ok(());
        }
        let presented = self.presented_text(t, s)?;
        let t = presented.as_ref();
        if self.measure.is_some() {
            return self.measured_text(id, t, s, f);
        }
        let advance = (s.font * 3).div_ceil(5).max(1);
        match s.whitespace {
            WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine => {
                let wrap = s.whitespace != WhiteSpace::NoWrap;
                for (segment, break_after) in
                    collapsed_segments(t, s.whitespace == WhiteSpace::PreLine)
                {
                    let mut start = None;
                    for (i, c) in segment.char_indices() {
                        if css_space(c) {
                            if let Some(a) = start.take() {
                                self.word(id, &segment[a..i], s, f, wrap, advance)?;
                            }
                            f.pending_space = true;
                        } else if start.is_none() {
                            start = Some(i);
                        }
                    }
                    if let Some(a) = start {
                        self.word(id, &segment[a..], s, f, wrap, advance)?;
                    }
                    if break_after {
                        f.line_height = f.line_height.max(s.line);
                        self.flush(f, true)?;
                    }
                }
            }
            WhiteSpace::Pre | WhiteSpace::PreWrap => {
                let wrap = s.whitespace == WhiteSpace::PreWrap;
                let mut cr = false;
                for c in t.chars() {
                    if c == '\n' && cr {
                        cr = false;
                        continue;
                    }
                    cr = c == '\r';
                    if c == '\n' || c == '\r' {
                        self.flush(f, true)?;
                        continue;
                    }
                    if c == '\t' {
                        let n = 4 - (f.used / advance) % 4;
                        for _ in 0..n {
                            if wrap && f.used > 0 && f.used + advance > f.width {
                                self.flush(f, false)?;
                            }
                            self.emit_text(id, " ", advance, s, f)?;
                        }
                        continue;
                    }
                    if wrap && f.used > 0 && f.used + advance > f.width {
                        self.flush(f, false)?;
                    }
                    self.emit_text(id, c.encode_utf8(&mut [0; 4]), advance, s, f)?;
                }
            }
        }
        Ok(())
    }
    fn image(
        &mut self,
        id: NodeId,
        attributes: &[crate::html::Attribute],
        s: TextStyle,
        f: &mut Flow,
    ) -> Result<(), Error> {
        let attr = |name: &str| {
            attributes
                .iter()
                .find(|a| a.name == name)
                .map(|a| a.value.as_str())
        };
        let authored = |p: &'static str| {
            attr(p)
                .and_then(|v| v.trim().parse::<u32>().ok())
                .filter(|&n| n <= self.limits.max_extent)
        };
        let (aw, ah) = (authored("width"), authored("height"));
        let ratio_basis = f.ratio_image.filter(|(child, _)| *child == id);
        let (cw, ch) = (
            self.len(id, "width", f.width, s.font),
            self.len(
                id,
                "height",
                ratio_basis.map_or(f.width, |(_, height)| height),
                s.font,
            ),
        );
        let authored_ratio = aw
            .zip(ah)
            .filter(|&(w, h)| w > 0 && h > 0)
            .map(|(w, h)| f64::from(w) / f64::from(h));
        let preferred_ratio = self
            .get(id, "aspect-ratio")
            .and_then(crate::css::aspect::parse)
            .or(authored_ratio);
        let derive = |n: f64| -> Result<u32, Error> {
            if !n.is_finite() || n < 0.0 || n > f64::from(self.limits.max_extent) {
                return Err(Error::Limit("image aspect extent"));
            }
            Ok(if n == 0.0 {
                0
            } else {
                n.round().max(1.0) as u32
            })
        };
        let mut w = cw.or(aw).unwrap_or(96);
        let mut h = ch.or(ah).unwrap_or(64);
        // A single definite height derives an auto width from the known
        // authored/preferred ratio. Width constraints still apply afterward.
        if cw.is_none()
            && ch.is_some()
            && let Some(ratio) = preferred_ratio
        {
            w = derive(f64::from(h) * ratio)?;
        }
        let unconstrained_width = w;
        if let Some(max) = self.len(id, "max-width", f.width, s.font) {
            w = w.min(max);
        }
        if let Some(min) = self.len(id, "min-width", f.width, s.font) {
            w = w.max(min);
        }
        // A definite CSS width or a width clamped by min/max-width derives its
        // auto height from the preferred ratio. If neither dimension changes,
        // retain both authored dimensions. An explicitly sized height wins.
        if ch.is_none()
            && (cw.is_some() || w != unconstrained_width || ah.is_none())
            && let Some(ratio) = preferred_ratio
        {
            h = derive(f64::from(w) / ratio)?;
        }
        if f.pending_space && f.used > 0 {
            let a = if self.measure.is_some() {
                self.measured_width(" ", s.font)?
            } else {
                (s.font * 3).div_ceil(5).max(1)
            };
            if f.used + a + w > f.width {
                self.flush(f, false)?;
            } else {
                self.emit_text(id, " ", a, s, f)?;
            }
        }
        f.pending_space = false;
        if f.used > 0 && f.used + w > f.width {
            self.flush(f, false)?;
        }
        let r = self.advance(f, w, h)?;
        if s.visible && w > 0 && h > 0 {
            let alt = attr("alt").unwrap_or("image");
            let end = alt
                .char_indices()
                .map(|(i, _)| i)
                .take_while(|i| *i <= 256)
                .last()
                .unwrap_or(0);
            let alt = if alt.len() <= 256 { alt } else { &alt[..end] };
            let range = self.text_range(alt)?;
            let fit = self
                .get(id, "object-fit")
                .and_then(Fit::parse)
                .unwrap_or_default();
            let position = self
                .get(id, "object-position")
                .and_then(Position::parse)
                .unwrap_or_default();
            self.push(DrawCommand {
                node: id,
                rect: r,
                kind: DrawKind::ImagePlaceholder {
                    alt: range,
                    fit,
                    position,
                    // Geometry support alone does not establish a new
                    // automatic remote image visibility proof.
                    clip_proven: ratio_basis.is_none(),
                },
            })?;
        }
        Ok(())
    }
    // A details disclosure is closed by default. HTML boolean attributes use
    // presence, not the spelling of their value (open="false" is still open).
    fn closed_details(&self, id: NodeId) -> bool {
        matches!(self.doc.node(id).map(|node| &node.kind), Some(NodeKind::Element { name, attributes }) if name == "details" && !attributes.iter().any(|a| a.name == "open"))
    }
    fn children(
        &mut self,
        id: NodeId,
        style: TextStyle,
        f: &mut Flow,
        depth: usize,
    ) -> Result<(), Error> {
        self.children_except(id, style, f, depth, &[])
    }
    fn children_except(
        &mut self,
        id: NodeId,
        style: TextStyle,
        f: &mut Flow,
        depth: usize,
        skip: &[NodeId],
    ) -> Result<(), Error> {
        if self.closed_details(id) {
            // Only the first direct summary is the closed disclosure's visible
            // content, even if malformed markup places other children before it.
            // Count each scanned sibling against the same visit/depth budget.
            // Hidden subtrees never get paint commands or link hit targets.
            for child in self.doc.children(id) {
                self.check_visits(1, depth + 1)?;
                let node = self.doc.node(child).ok_or(Error::InvalidDom)?;
                if matches!(&node.kind, NodeKind::Element { name, .. } if name == "summary") {
                    return self.node(child, style, f, depth + 1);
                }
                self.visit(depth + 1)?;
            }
            // The UA supplies a default summary when the document omits one.
            // This is a static text fallback, not an interactive control.
            return self.text(id, "Details", style, f);
        }
        for child in self.doc.children(id) {
            if skip
                .binary_search_by_key(&child.index(), |id| id.index())
                .is_ok()
            {
                // The deferred child still counts as a visited DOM node.
                self.visit(depth + 1)?;
            } else {
                self.node(child, style, f, depth + 1)?;
            }
        }
        Ok(())
    }
    fn check_visits(&self, count: usize, depth: usize) -> Result<(), Error> {
        if count > 0 && depth > self.limits.max_depth {
            return Err(Error::Limit("layout depth"));
        }
        self.out
            .stats
            .visited_nodes
            .checked_add(count)
            .filter(|&n| n <= self.limits.max_nodes)
            .ok_or(Error::Limit("layout nodes"))?;
        Ok(())
    }
    fn visit(&mut self, depth: usize) -> Result<(), Error> {
        self.check_visits(1, depth)?;
        self.out.stats.visited_nodes += 1;
        Ok(())
    }
    fn node(
        &mut self,
        id: NodeId,
        parent: TextStyle,
        f: &mut Flow,
        depth: usize,
    ) -> Result<(), Error> {
        self.visit(depth)?;
        let node = self.doc.node(id).ok_or(Error::InvalidDom)?;
        // Text inherits its owner's resolved layout style, not a separately re-applied relative size.
        match &node.kind {
            NodeKind::Text(t) => self.text(id, t, parent, f),
            NodeKind::Element { name, attributes } => {
                let d = self.display(id, name);
                if d == Display::None || attributes.iter().any(|a| a.name == "hidden") {
                    return Ok(());
                }
                if matches!(self.get(id, "position"), Some("absolute" | "fixed"))
                    || (d != Display::Block && self.unsupported_relative(id))
                {
                    // A supported absolute child is deferred and never reaches this
                    // normal-flow entry point. Other positioning is a partial fallback.
                    self.out.stats.unsupported_positioning += 1;
                }
                let mut s = self.text_style(id, parent);
                if name == "pre" && self.get(id, "white-space").is_none() {
                    s.whitespace = WhiteSpace::Pre;
                }
                if name == "br" {
                    return self.flush(f, true);
                }
                if name == "img" {
                    if d == Display::Block {
                        self.flush(f, false)?;
                    }
                    self.image(id, attributes, s, f)?;
                    if d == Display::Block {
                        self.flush(f, false)?;
                    }
                    return Ok(());
                }
                if matches!(
                    self.get(id, "display"),
                    Some("inline-block" | "inline-flex")
                ) {
                    if self.inline_box(id, parent, s, f, depth)? {
                        return Ok(());
                    }
                    self.out.stats.unsupported_inline_boxes += 1;
                }
                if d == Display::Block {
                    self.block(id, name, s, f, depth)
                } else {
                    self.children(id, s, f, depth)
                }
            }
            NodeKind::Document => self.children(id, parent, f, depth),
            _ => Ok(()),
        }
    }
    // A very small decorative inline SVG is still not drawn. For the atomic
    // text subset only, preserve its authored blank box so text and padding
    // geometry remain useful; never invent paths, external resources or icons.
    fn empty_svg_box(
        &mut self,
        id: NodeId,
        basis: u32,
        style: TextStyle,
        depth: usize,
        scanned: &mut usize,
    ) -> Result<Option<(u32, u32)>, Error> {
        let doc = self.doc;
        let NodeKind::Element { name, attributes } = &doc.node(id).ok_or(Error::InvalidDom)?.kind
        else {
            return Ok(None);
        };
        if name != "svg"
            || !attributes
                .iter()
                .any(|a| a.name == "aria-hidden" && a.value == "true")
        {
            return Ok(None);
        }
        let dimension = |p: &'static str| {
            let v = match self.get(id, p) {
                None | Some("auto") => attributes
                    .iter()
                    .find(|a| a.name == p)
                    .and_then(|a| a.value.parse::<u32>().ok()),
                Some(v) if !crate::css::math::has_percent(v) => self.len(id, p, basis, style.font),
                _ => None,
            };
            v.filter(|&n| n > 0 && n <= 128)
        };
        let (Some(w), Some(h)) = (dimension("width"), dimension("height")) else {
            return Ok(None);
        };
        let mut stack = vec![(id, depth)];
        while let Some((parent, level)) = stack.pop() {
            if level - depth >= 4
                && doc
                    .node(parent)
                    .ok_or(Error::InvalidDom)?
                    .first_child
                    .is_some()
            {
                return Ok(None);
            }
            for child in doc.children(parent) {
                *scanned += 1;
                if *scanned > MAX_INLINE_SCAN {
                    return Ok(None);
                }
                self.visit(level + 1)?;
                match &doc.node(child).ok_or(Error::InvalidDom)?.kind {
                    NodeKind::Text(t) if t.chars().all(css_space) => {}
                    NodeKind::Comment(_) => {}
                    NodeKind::Element { name, .. }
                        if matches!(
                            name.as_str(),
                            "g" | "path"
                                | "line"
                                | "rect"
                                | "circle"
                                | "ellipse"
                                | "polyline"
                                | "polygon"
                        ) =>
                    {
                        stack.push((child, level + 1))
                    }
                    _ => return Ok(None),
                }
            }
        }
        Ok(Some((w, h)))
    }
    // Real atomic, single-line inline boxes: one existing text fragment, plus
    // optionally one trailing, inert, explicitly hidden SVG's blank geometry.
    // Complex shrink-to-fit, wrapping inside the atom, bidi/baseline and
    // multi-item inline-flex are deliberately not inferred.
    fn inline_box(
        &mut self,
        id: NodeId,
        parent: TextStyle,
        s: TextStyle,
        f: &mut Flow,
        depth: usize,
    ) -> Result<bool, Error> {
        if self.out.stats.inline_boxes >= MAX_INLINE_BOXES {
            return Err(Error::Limit("inline boxes"));
        }
        if self.closed_details(id)
            || !matches!(self.get(id, "position"), None | Some("static"))
            || !matches!(
                s.whitespace,
                WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine
            )
            || s.font == 0
        {
            return Ok(false);
        }
        let flex = self.get(id, "display") == Some("inline-flex");
        if flex
            && (!matches!(self.get(id, "flex-direction"), None | Some("row"))
                || !matches!(self.get(id, "flex-wrap"), None | Some("nowrap"))
                || !matches!(
                    self.get(id, "justify-content"),
                    None | Some(
                        "normal"
                            | "start"
                            | "flex-start"
                            | "left"
                            | "center"
                            | "end"
                            | "flex-end"
                            | "right"
                    )
                )
                || !matches!(
                    self.get(id, "align-items"),
                    None | Some(
                        "normal"
                            | "stretch"
                            | "start"
                            | "flex-start"
                            | "center"
                            | "end"
                            | "flex-end"
                    )
                ))
        {
            return Ok(false);
        }
        let doc = self.doc;
        let mut text_node = None;
        let mut icon = None;
        let mut scanned = 0;
        for child in doc.children(id) {
            scanned += 1;
            if scanned > MAX_INLINE_SCAN {
                return Ok(false);
            }
            self.visit(depth + 1)?;
            match &doc.node(child).ok_or(Error::InvalidDom)?.kind {
                NodeKind::Text(t)
                    if s.whitespace == WhiteSpace::PreLine && t.contains(['\r', '\n']) =>
                {
                    return Ok(false);
                }
                NodeKind::Text(t) if t.chars().all(css_space) => {}
                NodeKind::Comment(_) => {}
                NodeKind::Element { name, attributes }
                    if self.display(child, name) == Display::None
                        || attributes.iter().any(|a| a.name == "hidden") => {}
                NodeKind::Text(t)
                    if text_node.is_none()
                        && icon.is_none()
                        && t.len() <= MAX_FLEX_INTRINSIC_BYTES =>
                {
                    text_node = Some((child, t.as_str()))
                }
                NodeKind::Element { .. } if flex && text_node.is_some() && icon.is_none() => {
                    let Some(dim) =
                        self.empty_svg_box(child, f.width, s, depth + 1, &mut scanned)?
                    else {
                        return Ok(false);
                    };
                    icon = Some(dim);
                }
                _ => return Ok(false),
            }
        }
        let Some((text_id, raw)) = text_node else {
            return Ok(false);
        };
        // Measure and paint the same collapsed, case-projected text.
        let Some((text, text_width)) = self.collapsed_intrinsic(raw, s)? else {
            return Ok(false);
        };
        if text_width == 0 {
            return Ok(false);
        }
        let horizontal_props = [
            "margin-right",
            "margin-left",
            "padding-right",
            "padding-left",
            "padding-top",
            "padding-bottom",
            "margin-top",
            "margin-bottom",
        ];
        if horizontal_props.into_iter().any(|p| {
            self.get(id, p)
                .is_some_and(|v| v != "auto" && self.len(id, p, f.width, s.font).is_none())
        }) {
            return Ok(false);
        }
        let width_props = ["width", "min-width", "max-width"];
        let height_props = ["height", "min-height", "max-height"];
        if width_props.into_iter().any(|p| {
            !matches!(self.get(id, p), None | Some("auto" | "none"))
                && self.len(id, p, f.width, s.font).is_none()
        }) || height_props.into_iter().any(|p| {
            !matches!(self.get(id, p), None | Some("auto" | "none"))
                && (self.get(id, p).is_some_and(crate::css::math::has_percent)
                    || self.len(id, p, self.out.viewport.height, s.font).is_none())
        }) {
            return Ok(false);
        }
        let m = self.edges(
            id,
            ["margin-top", "margin-right", "margin-bottom", "margin-left"],
            f.width,
            s.font,
            0,
        );
        let p = self.edges(
            id,
            [
                "padding-top",
                "padding-right",
                "padding-bottom",
                "padding-left",
            ],
            f.width,
            s.font,
            0,
        );
        let (border, border_colors) = self.borders(id, s);
        let horizontal = self.flex_extent(&[p.left, p.right, border[1], border[3]])?;
        let vertical = self.flex_extent(&[p.top, p.bottom, border[0], border[2]])?;
        let border_box = self.get(id, "box-sizing") == Some("border-box");
        let (icon_width, icon_height) = icon.unwrap_or((0, 0));
        let gap = if icon.is_some() {
            let Some((_, column)) = self.gaps(id, f.width, 0, s.font, true) else {
                return Ok(false);
            };
            column
        } else {
            0
        };
        let intrinsic = self.flex_extent(&[text_width, icon_width, gap])?;
        let natural_height = s.line.max(icon_height);
        let adjust = |v: u32, edges| {
            if border_box {
                v.saturating_sub(edges)
            } else {
                v
            }
        };
        let mut width = self
            .len(id, "width", f.width, s.font)
            .map(|w| adjust(w, horizontal))
            .unwrap_or(intrinsic);
        let mut height = self
            .len(id, "height", self.out.viewport.height, s.font)
            .map(|h| adjust(h, vertical))
            .unwrap_or(natural_height);
        if let Some(max) = self.len(id, "max-width", f.width, s.font) {
            width = width.min(adjust(max, horizontal));
        }
        if let Some(min) = self.len(id, "min-width", f.width, s.font) {
            width = width.max(adjust(min, horizontal));
        }
        if let Some(max) = self.len(id, "max-height", self.out.viewport.height, s.font) {
            height = height.min(adjust(max, vertical));
        }
        if let Some(min) = self.len(id, "min-height", self.out.viewport.height, s.font) {
            height = height.max(adjust(min, vertical));
        }
        if width < intrinsic || height < natural_height {
            return Ok(false);
        }
        let outer_width = self.flex_extent(&[width, horizontal])?;
        let outer_height = self.flex_extent(&[height, vertical])?;
        let total_width = self.flex_extent(&[outer_width, m.left, m.right])?;
        let total_height = self.flex_extent(&[outer_height, m.top, m.bottom])?;
        if total_width > f.width {
            return Ok(false);
        }
        // Pending whitespace belongs to the surrounding flow, not to the link
        // or atom. Reserve its geometry without creating an invisible hit target.
        let a = if f.pending_space && f.used > 0 {
            if self.measure.is_some() {
                self.measured_width(" ", parent.font)?
            } else {
                (parent.font * 3).div_ceil(5).max(1)
            }
        } else {
            0
        };
        if matches!(
            parent.whitespace,
            WhiteSpace::Normal | WhiteSpace::PreWrap | WhiteSpace::PreLine
        ) && f.used > 0
            && u64::from(f.used) + u64::from(a) + u64::from(total_width) > u64::from(f.width)
        {
            self.flush(f, false)?;
        } else if a > 0 {
            self.advance(f, a, parent.line)?;
        }
        f.pending_space = false;
        let reserved = self.advance(f, total_width, total_height)?;
        let r = Rect {
            x: reserved.x + m.left as i32,
            y: reserved.y + m.top as i32,
            width: outer_width,
            height: outer_height,
        };
        let spare = width - intrinsic;
        let offset = if flex {
            match self.get(id, "justify-content") {
                Some("center") => spare / 2,
                Some("end" | "flex-end" | "right") => spare,
                _ => 0,
            }
        } else {
            match s.align {
                Align::Left => 0,
                Align::Center => spare / 2,
                Align::Right => spare,
            }
        };
        let cross = if flex {
            match self.get(id, "align-items") {
                Some("center") => (height - s.line) / 2,
                Some("end" | "flex-end") => height - s.line,
                _ => 0,
            }
        } else {
            0
        };
        if s.visible {
            let bg = self
                .get(id, "background-color")
                .and_then(color)
                .unwrap_or(Color::TRANSPARENT);
            if bg.3 > 0 {
                self.push(DrawCommand {
                    node: id,
                    rect: r,
                    kind: DrawKind::Fill(bg),
                })?;
                self.remember_rounded_background(id, border);
            }
            let border_rects = [
                Rect {
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: border[0],
                },
                Rect {
                    x: r.right() - border[1] as i32,
                    y: r.y,
                    width: border[1],
                    height: r.height,
                },
                Rect {
                    x: r.x,
                    y: r.bottom() - border[2] as i32,
                    width: r.width,
                    height: border[2],
                },
                Rect {
                    x: r.x,
                    y: r.y,
                    width: border[3],
                    height: r.height,
                },
            ];
            for i in 0..4 {
                if border[i] > 0 && border_colors[i].3 > 0 {
                    self.push(DrawCommand {
                        node: id,
                        rect: border_rects[i],
                        kind: DrawKind::Fill(border_colors[i]),
                    })?;
                }
            }
            if s.color.3 == 0 && (s.gradient_owner.is_some() || s.gradient_unsupported) {
                self.out.stats.unsupported_gradient_text += 1;
            }
            if s.color.3 > 0 {
                let content = self.text_range(&text)?;
                self.push(DrawCommand {
                    node: text_id,
                    rect: Rect {
                        x: r.x + border[3] as i32 + p.left as i32 + offset as i32,
                        y: r.y + border[0] as i32 + p.top as i32 + cross as i32,
                        width: text_width,
                        height: s.line,
                    },
                    kind: DrawKind::Text {
                        content,
                        color: s.color,
                        font_px: s.font,
                    },
                })?;
            }
        }
        self.out.stats.inline_boxes += 1;
        if icon.is_some() {
            self.out.stats.unsupported_inline_boxes += 1;
        }
        Ok(true)
    }
    // Max-content width for a small, single normal/nowrap text fragment.
    // Complex auto-sized subtrees fall back to normal flow rather than inventing
    // an equal distribution and calling it Flexbox.
    fn simple_intrinsic(&mut self, text: &str, style: TextStyle) -> Result<Option<u32>, Error> {
        Ok(self
            .collapsed_intrinsic(text, style)?
            .map(|(_, width)| width))
    }
    fn collapsed_intrinsic(
        &mut self,
        text: &str,
        style: TextStyle,
    ) -> Result<Option<(String, u32)>, Error> {
        if !matches!(
            style.whitespace,
            WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine
        ) || text.len() > MAX_FLEX_INTRINSIC_BYTES
            || (style.whitespace == WhiteSpace::PreLine && text.contains(['\r', '\n']))
            || (text.chars().count() as u64) * u64::from(style.font) > 12_000
        {
            return Ok(None);
        }
        let presented = self.presented_text(text, style)?;
        let text = presented.as_ref();
        let mut collapsed = String::new();
        collapsed
            .try_reserve(text.len())
            .map_err(|_| Error::Limit("flex intrinsic allocation"))?;
        let mut space = false;
        for c in text.chars() {
            if css_space(c) {
                space = !collapsed.is_empty();
            } else {
                if space {
                    collapsed.push(' ');
                }
                space = false;
                collapsed.push(c);
            }
        }
        if collapsed.is_empty() || style.font == 0 {
            return Ok(Some((collapsed, 0)));
        }
        let w = if self.measure.is_some() {
            self.measured_width(&collapsed, style.font)?
        } else {
            let count = collapsed.chars().count() as u64;
            let advance = u64::from((style.font * 3).div_ceil(5).max(1));
            u32::try_from(count * advance).map_err(|_| Error::Limit("flex intrinsic width"))?
        };
        if w > self.limits.max_extent {
            return Err(Error::Limit("flex intrinsic width"));
        }
        Ok(Some((collapsed, w)))
    }
    fn simple_item_intrinsic(
        &mut self,
        id: NodeId,
        style: TextStyle,
        depth: usize,
    ) -> Result<Option<u32>, Error> {
        // Do not infer the auto width of a closed disclosure from hidden contents.
        // The narrow flex subset falls back to actual visible normal flow instead.
        if self.closed_details(id) {
            return Ok(None);
        }
        // Only direct children are examined, never a recursive speculative layout.
        // Check the next level before inspecting it, just as ordinary flow will.
        if self
            .doc
            .node(id)
            .ok_or(Error::InvalidDom)?
            .first_child
            .is_some()
        {
            self.check_visits(1, depth + 1)?;
        }
        let mut text = None;
        for child in self.doc.children(id) {
            match &self.doc.node(child).ok_or(Error::InvalidDom)?.kind {
                NodeKind::Text(value) if !value.chars().all(css_space) => {
                    if text.is_some() {
                        return Ok(None);
                    }
                    text = Some(value.as_str());
                }
                NodeKind::Text(_) | NodeKind::Comment(_) => {}
                _ => return Ok(None),
            }
        }
        self.simple_intrinsic(text.unwrap_or(""), style)
    }
    fn flex_extent(&self, values: &[u32]) -> Result<u32, Error> {
        let total: u64 = values.iter().map(|&v| u64::from(v)).sum();
        if total > u64::from(self.limits.max_extent) {
            return Err(Error::Limit("flex extent"));
        }
        Ok(total as u32)
    }
    fn shift_flex_commands(
        &mut self,
        start: usize,
        end: usize,
        dx: u32,
        dy: u32,
    ) -> Result<(), Error> {
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        self.translated_flex_commands = self
            .translated_flex_commands
            .checked_add(end - start)
            .filter(|&v| v <= MAX_FLEX_TRANSLATED_COMMANDS)
            .ok_or(Error::Limit("flex translation work"))?;
        for index in start..end {
            let mut r = self.out.commands[index].rect;
            r.x += dx as i32;
            r.y += dy as i32;
            self.bound(r)?;
            self.out.commands[index].rect = r;
        }
        Ok(())
    }
    // Explicit, bounded auto-placed grid columns. A recognized unsupported
    // feature falls back to normal flow before any item's paint is committed.
    fn grid_children(
        &mut self,
        id: NodeId,
        style: TextStyle,
        inner: &mut Flow,
        depth: usize,
        skip: &[NodeId],
    ) -> Result<bool, Error> {
        use crate::css::grid::{MAX_COLUMNS, Track, auto_column_span, parse_columns};
        let Some(columns) = self
            .get(id, "grid-template-columns")
            .and_then(parse_columns)
        else {
            return Ok(false);
        };
        if !matches!(self.get(id, "grid-template-rows"), None | Some("none"))
            || !matches!(self.get(id, "grid-template-areas"), None | Some("none"))
            || !matches!(self.get(id, "grid-auto-flow"), None | Some("row"))
            || !matches!(self.get(id, "grid-auto-rows"), None | Some("auto"))
            || !matches!(self.get(id, "grid-auto-columns"), None | Some("auto"))
            || !matches!(
                self.get(id, "justify-content"),
                None | Some("normal" | "start" | "stretch")
            )
            || !matches!(
                self.get(id, "justify-items"),
                None | Some("normal" | "stretch")
            )
        {
            return Ok(false);
        }
        let stretch = match self.get(id, "align-items") {
            None | Some("normal" | "stretch") => true,
            Some("start" | "self-start") => false,
            _ => return Ok(false),
        };
        let count = self.doc.children(id).take(MAX_FLEX_ITEMS + 1).count();
        if count > MAX_FLEX_ITEMS || self.active_flex_items + count > MAX_ACTIVE_FLEX_ITEMS {
            return Ok(false);
        }
        self.check_visits(count, depth + 1)?;
        // A percentage row gap depends on implicit grid height; this pilot
        // does not approximate that cyclic sizing with the inline basis.
        let Some((row_gap, column_gap)) = self.gaps(id, inner.width, 0, style.font, true) else {
            return Ok(false);
        };
        let gaps = (columns.len().saturating_sub(1) as u64) * u64::from(column_gap);
        let mut widths = Vec::with_capacity(columns.len());
        let mut fixed = 0u64;
        let mut total_fr = 0.0;
        for t in &columns {
            let value = match *t {
                Track::Px(v) => v,
                Track::Percent(v) => v * f64::from(inner.width) / 100.0,
                Track::Fraction(v) => {
                    total_fr += v;
                    widths.push(0);
                    continue;
                }
            };
            if !value.is_finite() || value > f64::from(self.limits.max_extent) {
                return Err(Error::Limit("grid track extent"));
            }
            let w = value.round() as u32;
            fixed += u64::from(w);
            widths.push(w);
        }
        if fixed + gaps > u64::from(self.limits.max_extent) {
            return Err(Error::Limit("grid track extent"));
        }
        let free = u64::from(inner.width).saturating_sub(fixed + gaps);
        let mut cumulative = 0.0;
        let mut allocated = 0u32;
        for (i, t) in columns.iter().enumerate() {
            if let Track::Fraction(v) = t {
                cumulative += v;
                // Fractions summing to less than one take a partial share.
                let end = (free as f64 * cumulative / total_fr.max(1.0)).round() as u32;
                widths[i] = end.saturating_sub(allocated);
                allocated = end;
            }
        }
        // Zero-sized tracks need intrinsic min-sizing, which is outside this
        // subset; prefer readable flow instead of collapsing their text.
        if widths.contains(&0) {
            return Ok(false);
        }
        let full_width = self.flex_extent(&widths)?;
        if u64::from(full_width) + gaps > u64::from(self.limits.max_extent) {
            return Err(Error::Limit("grid track extent"));
        }
        // Track offsets and ends exclude a trailing gap. The existing extent
        // preflight above bounds the total, so a span includes only its
        // internal column gaps and never constructs implicit tracks.
        let mut starts = [0u32; MAX_COLUMNS];
        let mut ends = [0u32; MAX_COLUMNS];
        let mut track_end = 0u32;
        for (i, &width) in widths.iter().enumerate() {
            starts[i] = track_end;
            track_end = track_end
                .checked_add(width)
                .ok_or(Error::Limit("grid track extent"))?;
            ends[i] = track_end;
            if i + 1 < widths.len() {
                track_end = track_end
                    .checked_add(column_gap)
                    .ok_or(Error::Limit("grid track extent"))?;
            }
        }
        let mut plan = Vec::new();
        plan.try_reserve_exact(count)
            .map_err(|_| Error::Limit("grid plan allocation"))?;
        let mut previous_text = false;
        let mut row = 0usize;
        let mut column = 0usize;
        for child in self.doc.children(id) {
            if skip
                .binary_search_by_key(&child.index(), |id| id.index())
                .is_ok()
            {
                continue;
            }
            let node = self.doc.node(child).ok_or(Error::InvalidDom)?;
            let (span, child_style) = match &node.kind {
                NodeKind::Text(text) => {
                    if text.chars().all(css_space) {
                        continue;
                    }
                    if previous_text {
                        return Ok(false);
                    }
                    previous_text = true;
                    (1, None)
                }
                NodeKind::Element { name, attributes } => {
                    if self.display(child, name) == Display::None
                        || attributes.iter().any(|a| a.name == "hidden")
                    {
                        continue;
                    }
                    if matches!(name.as_str(), "img" | "br")
                        || matches!(self.get(child, "display"), Some("contents"))
                        || matches!(self.get(child, "position"), Some("absolute" | "fixed"))
                        || ["margin-top", "margin-right", "margin-bottom", "margin-left"]
                            .iter()
                            .any(|&p| self.get(child, p) == Some("auto"))
                        || ["grid-row-start", "grid-row-end"]
                            .iter()
                            .any(|&p| !matches!(self.get(child, p), None | Some("auto")))
                        || !matches!(self.get(child, "order"), None | Some("0"))
                        || !matches!(
                            self.get(child, "justify-self"),
                            None | Some("auto" | "normal" | "stretch")
                        )
                        || !matches!(self.get(child, "align-self"), None | Some("auto"))
                            && !(stretch
                                && matches!(
                                    self.get(child, "align-self"),
                                    Some("normal" | "stretch")
                                ))
                    {
                        return Ok(false);
                    }
                    let Some(span) = auto_column_span(
                        self.get(child, "grid-column-start"),
                        self.get(child, "grid-column-end"),
                        widths.len(),
                    ) else {
                        return Ok(false);
                    };
                    previous_text = false;
                    (span, Some(self.text_style(child, style)))
                }
                _ => continue,
            };
            // Row-major sparse placement: advance to the next row if the
            // remaining explicit tracks cannot contain this complete item.
            // There are at most count rows, with one preflight visit per item.
            if column + span > widths.len() {
                row += 1;
                column = 0;
            }
            let width = ends[column + span - 1] - starts[column];
            if let Some(child_style) = child_style
                && (self.len(child, "width", width, child_style.font).is_none()
                    && self.get(child, "width").is_some_and(|v| v != "auto")
                    || self
                        .len(child, "height", self.out.viewport.height, child_style.font)
                        .is_none()
                        && self.get(child, "height").is_some_and(|v| v != "auto"))
            {
                return Ok(false);
            }
            plan.push(GridPlanItem {
                node: child,
                row,
                x_offset: starts[column],
                width,
            });
            column += span;
        }
        self.out.stats.visited_nodes += count;
        // Grid and flex share the existing cap for nested temporary item plans.
        self.active_flex_items += count;
        let result = self.paint_grid_plan(&plan, row_gap, style, inner, depth, stretch);
        self.active_flex_items -= count;
        result.map(|()| true)
    }
    #[allow(clippy::too_many_arguments)]
    fn paint_grid_plan(
        &mut self,
        plan: &[GridPlanItem],
        row_gap: u32,
        style: TextStyle,
        inner: &mut Flow,
        depth: usize,
        stretch: bool,
    ) -> Result<(), Error> {
        let mut list_index = inner.list_index;
        let mut row_y = inner.y;
        for (row, items) in plan.chunk_by(|a, b| a.row == b.row).enumerate() {
            if row > 0 {
                row_y += row_gap as i32;
                self.bound(Rect {
                    x: inner.x,
                    y: row_y,
                    width: 0,
                    height: 0,
                })?;
            }
            let mut row_height = 0u32;
            let mut boxes = Vec::with_capacity(items.len());
            for item in items {
                let id = item.node;
                let node = self.doc.node(id).ok_or(Error::InvalidDom)?;
                let width = item.width;
                let x = inner.x + item.x_offset as i32;
                let mut f = Flow::new(x, row_y, width, style, self.out.commands.len());
                f.list_index = list_index;
                let block = match &node.kind {
                    NodeKind::Text(text) => {
                        self.text(id, text, style, &mut f)?;
                        self.flush(&mut f, false)?;
                        None
                    }
                    NodeKind::Element { name, .. } => {
                        let child_style = self.text_style(id, style);
                        Some(self.block_sized(
                            id,
                            name,
                            child_style,
                            &mut f,
                            depth + 1,
                            BlockSizing {
                                basis: width,
                                intrinsic_content: None,
                                flex_item: true,
                                positioned_inner_height: None,
                            },
                        )?)
                    }
                    _ => return Err(Error::InvalidDom),
                };
                list_index = f.list_index;
                let h = (f.y - row_y).max(0) as u32;
                row_height = row_height.max(h);
                boxes.push((h, block));
            }
            if stretch {
                for (h, block) in boxes {
                    if let Some(mut item) = block
                        && item.auto_height
                        && h < row_height
                    {
                        item.rect.height = self.flex_extent(&[item.rect.height, row_height - h])?;
                        if item.has_positioned_children {
                            self.out.stats.unsupported_positioning += 1;
                        }
                        self.set_block_paint(item)?;
                    }
                }
            }
            row_y += row_height as i32;
            self.bound(Rect {
                x: inner.x,
                y: row_y,
                width: 0,
                height: 0,
            })?;
        }
        inner.y = row_y;
        inner.list_index = list_index;
        inner.line_start = self.out.commands.len();
        Ok(())
    }
    fn flex_children(
        &mut self,
        id: NodeId,
        style: TextStyle,
        inner: &mut Flow,
        depth: usize,
        sizing: FlexContainer<'_>,
    ) -> Result<bool, Error> {
        let FlexContainer {
            minimum_inner_height,
            definite_height,
            skip,
        } = sizing;
        let wrap = match self.get(id, "flex-wrap") {
            None | Some("nowrap") => false,
            Some("wrap") => true,
            _ => return Ok(false),
        };
        let axis = match self.get(id, "flex-direction") {
            None | Some("row") => FlexAxis::Row,
            Some("column") => FlexAxis::Column,
            _ => return Ok(false),
        };
        // Multi-line support is restricted to natural-height horizontal rows.
        // Definite/min-height cross-axis align-content needs separate sizing.
        if wrap && (axis != FlexAxis::Row || definite_height || minimum_inner_height != 0) {
            return Ok(false);
        }
        let Some((row_gap, column_gap)) = self.gaps(
            id,
            inner.width,
            if definite_height {
                minimum_inner_height
            } else {
                0
            },
            style.font,
            false,
        ) else {
            return Ok(false);
        };
        let main_gap = if axis == FlexAxis::Row {
            column_gap
        } else {
            row_gap
        };
        let align = match self.get(id, "align-items") {
            None | Some("normal" | "stretch") => FlexAlign::Stretch,
            Some("start" | "flex-start" | "self-start") => FlexAlign::Start,
            Some("end" | "flex-end" | "self-end") => FlexAlign::End,
            Some("center") => FlexAlign::Center,
            _ => return Ok(false),
        };
        let justify = match self.get(id, "justify-content") {
            None | Some("normal" | "start" | "flex-start" | "left" | "stretch") => {
                FlexJustify::Start
            }
            Some("end" | "flex-end") => FlexJustify::End,
            Some("right") if axis == FlexAxis::Row => FlexJustify::End,
            Some("right") => FlexJustify::Start,
            Some("center") => FlexJustify::Center,
            Some("space-between") => FlexJustify::Between,
            Some("space-around") => FlexJustify::Around,
            Some("space-evenly") => FlexJustify::Evenly,
            _ => return Ok(false),
        };
        let count = self.doc.children(id).take(MAX_FLEX_ITEMS + 1).count();
        if count > MAX_FLEX_ITEMS || self.active_flex_items + count > MAX_ACTIVE_FLEX_ITEMS {
            return Ok(false);
        }
        // Verify all direct children, including text/hidden/comment nodes that
        // produce no flex item, before any intrinsic preflight. If we fall
        // back, normal flow performs its own visits; do not charge twice.
        self.check_visits(count, depth + 1)?;
        let mut plan = Vec::new();
        plan.try_reserve_exact(count)
            .map_err(|_| Error::Limit("flex plan allocation"))?;
        let doc = self.doc;
        let mut previous_text = false;
        for child in doc.children(id) {
            if skip
                .binary_search_by_key(&child.index(), |id| id.index())
                .is_ok()
            {
                continue;
            }
            let node = doc.node(child).ok_or(Error::InvalidDom)?;
            let intrinsic = match &node.kind {
                NodeKind::Text(text) => {
                    // Whitespace-only anonymous flex items do not participate.
                    if text.chars().all(css_space) {
                        continue;
                    }
                    // A larger anonymous run spanning several text nodes requires
                    // grouping and cross-node shaping; keep that case in normal flow.
                    if previous_text {
                        return Ok(false);
                    }
                    previous_text = true;
                    if axis == FlexAxis::Row || !matches!(align, FlexAlign::Stretch) {
                        let Some(w) = self.simple_intrinsic(text, style)? else {
                            return Ok(false);
                        };
                        Some(w)
                    } else {
                        None
                    }
                }
                NodeKind::Element { name, attributes } => {
                    if self.display(child, name) == Display::None
                        || attributes.iter().any(|a| a.name == "hidden")
                    {
                        continue;
                    }
                    if matches!(name.as_str(), "img" | "br")
                        || matches!(self.get(child, "display"), Some("contents"))
                        || matches!(self.get(child, "position"), Some("absolute" | "fixed"))
                        || ["margin-top", "margin-right", "margin-bottom", "margin-left"]
                            .iter()
                            .any(|&p| self.get(child, p) == Some("auto"))
                    {
                        return Ok(false);
                    }
                    previous_text = false;
                    let child_style = self.text_style(child, style);
                    let width = self.len(child, "width", inner.width, child_style.font);
                    if width.is_none() && self.get(child, "width").is_some_and(|v| v != "auto") {
                        return Ok(false);
                    }
                    if self
                        .len(child, "height", self.out.viewport.height, child_style.font)
                        .is_none()
                        && self.get(child, "height").is_some_and(|v| v != "auto")
                    {
                        return Ok(false);
                    }
                    if width.is_none()
                        && (axis == FlexAxis::Row || !matches!(align, FlexAlign::Stretch))
                    {
                        let Some(w) = self.simple_item_intrinsic(child, child_style, depth + 1)?
                        else {
                            return Ok(false);
                        };
                        Some(w)
                    } else {
                        None
                    }
                }
                _ => continue,
            };
            plan.push(FlexPlan {
                node: child,
                intrinsic_content: intrinsic,
            });
        }
        // The plan is accepted. Count each direct child exactly once, not
        // just painted flex items. Descendants are counted by their real layout.
        self.out.stats.visited_nodes += count;
        // Keep both temporary vectors bounded across nested flex containers.
        self.active_flex_items += count;
        let result = self.paint_flex_plan(
            &plan,
            style,
            inner,
            depth,
            FlexSettings {
                axis,
                align,
                justify,
                minimum_inner_height,
                main_gap,
                row_gap,
                wrap,
            },
        );
        self.active_flex_items -= count;
        result.map(|()| true)
    }
    fn paint_flex_plan(
        &mut self,
        plan: &[FlexPlan],
        style: TextStyle,
        inner: &mut Flow,
        depth: usize,
        settings: FlexSettings,
    ) -> Result<(), Error> {
        let FlexSettings {
            axis,
            align,
            justify,
            minimum_inner_height,
            main_gap,
            row_gap,
            wrap,
        } = settings;
        let mut paints = Vec::new();
        paints
            .try_reserve_exact(plan.len())
            .map_err(|_| Error::Limit("flex paint allocation"))?;
        let mut list_index = 0;
        for item in plan {
            let id = item.node;
            let node = self.doc.node(id).ok_or(Error::InvalidDom)?;
            let start = self.out.commands.len();
            let mut f = Flow::new(inner.x, inner.y, inner.width, style, start);
            f.list_index = list_index;
            let (w, h, block) = match &node.kind {
                NodeKind::Text(text) => {
                    f.width = item.intrinsic_content.unwrap_or(inner.width);
                    self.text(id, text, style, &mut f)?;
                    self.flush(&mut f, false)?;
                    (f.width, (f.y - inner.y) as u32, None)
                }
                NodeKind::Element { name, .. } => {
                    let mut child_style = self.text_style(id, style);
                    if name == "pre" && self.get(id, "white-space").is_none() {
                        child_style.whitespace = WhiteSpace::Pre;
                    }
                    let b = self.block_sized(
                        id,
                        name,
                        child_style,
                        &mut f,
                        depth + 1,
                        BlockSizing {
                            basis: inner.width,
                            intrinsic_content: item.intrinsic_content,
                            flex_item: true,
                            positioned_inner_height: None,
                        },
                    )?;
                    let width = self.flex_extent(&[b.rect.width, b.margin.left, b.margin.right])?;
                    let height =
                        self.flex_extent(&[b.rect.height, b.margin.top, b.margin.bottom])?;
                    (width, height, Some(b))
                }
                _ => return Err(Error::InvalidDom),
            };
            list_index = f.list_index;
            paints.push(FlexPaint {
                start,
                end: self.out.commands.len(),
                width: w,
                height: h,
                block,
            });
        }
        let mut consumed = 0;
        let mut first = true;
        let mut remaining = paints.as_mut_slice();
        while !remaining.is_empty() {
            let mut used = 0;
            let mut cross = 0;
            let mut count = 0;
            // Greedy row partition over actual outer boxes, one pass.
            for p in remaining.iter() {
                let (main, c) = if axis == FlexAxis::Row {
                    (p.width, p.height)
                } else {
                    (p.height, p.width)
                };
                let proposed = u64::from(used)
                    + u64::from(if count == 0 { 0 } else { main_gap })
                    + u64::from(main);
                if wrap && count != 0 && proposed > u64::from(inner.width) {
                    break;
                }
                used = self.flex_extent(&[used, if count == 0 { 0 } else { main_gap }, main])?;
                cross = cross.max(c);
                count += 1;
            }
            let (line, rest) = remaining.split_at_mut(count);
            remaining = rest;
            if !first {
                consumed = self.flex_extent(&[consumed, row_gap])?;
            }
            first = false;
            let main_available = if axis == FlexAxis::Row {
                inner.width
            } else {
                minimum_inner_height.max(used)
            };
            let cross_available = if axis == FlexAxis::Row {
                cross.max(minimum_inner_height)
            } else {
                inner.width
            };
            let spare = main_available.saturating_sub(used);
            let mut cursor = 0;
            let n = line.len();
            for (i, p) in line.iter_mut().enumerate() {
                if axis == FlexAxis::Row
                    && matches!(align, FlexAlign::Stretch)
                    && let Some(mut b) = p.block
                    && b.auto_height
                    && p.height < cross_available
                {
                    b.rect.height =
                        self.flex_extent(&[b.rect.height, cross_available - p.height])?;
                    if b.has_positioned_children {
                        self.out.stats.unsupported_positioning += 1;
                    }
                    self.set_block_paint(b)?;
                    p.height = cross_available;
                }
                let (main, c) = if axis == FlexAxis::Row {
                    (p.width, p.height)
                } else {
                    (p.height, p.width)
                };
                let main_offset = self.flex_extent(&[cursor, justify.offset(spare, i, n)])?;
                let cross_spare = cross_available.saturating_sub(c);
                let cross_offset = match align {
                    FlexAlign::End => cross_spare,
                    FlexAlign::Center => cross_spare / 2,
                    _ => 0,
                };
                let (dx, dy) = if axis == FlexAxis::Row {
                    (main_offset, self.flex_extent(&[consumed, cross_offset])?)
                } else {
                    (cross_offset, main_offset)
                };
                self.bound(Rect {
                    x: inner.x + dx as i32,
                    y: inner.y + dy as i32,
                    width: p.width,
                    height: p.height,
                })?;
                self.shift_flex_commands(p.start, p.end, dx, dy)?;
                cursor = self.flex_extent(&[cursor, main, if i + 1 < n { main_gap } else { 0 }])?;
            }
            consumed = self.flex_extent(&[
                consumed,
                if axis == FlexAxis::Row {
                    cross_available
                } else {
                    main_available
                },
            ])?;
        }
        consumed = consumed.max(minimum_inner_height);
        inner.y += consumed as i32;
        self.bound(Rect {
            x: inner.x,
            y: inner.y,
            width: 0,
            height: 0,
        })?;
        inner.line_start = self.out.commands.len();
        Ok(())
    }
    fn block(
        &mut self,
        id: NodeId,
        tag: &str,
        s: TextStyle,
        parent: &mut Flow,
        depth: usize,
    ) -> Result<(), Error> {
        self.block_sized(
            id,
            tag,
            s,
            parent,
            depth,
            BlockSizing {
                basis: parent.width,
                intrinsic_content: None,
                flex_item: false,
                positioned_inner_height: None,
            },
        )
        .map(|_| ())
    }
    // Preflight direct children only: no inferred containing block through
    // intervening static ancestors, fixed positions or cross-context stacking.
    fn absolute_plan(
        &mut self,
        id: NodeId,
        tag: &str,
        parent: TextStyle,
        depth: usize,
    ) -> Result<AbsolutePlan, Error> {
        let mut plan = AbsolutePlan {
            items: Vec::new(),
            skip: Vec::new(),
        };
        let positioned = matches!(self.get(id, "position"), Some("relative" | "absolute"));
        if self.closed_details(id) || !(positioned || tag == "body") {
            return Ok(plan);
        }
        let isolated = self.get(id, "isolation") == Some("isolate")
            || (positioned && !matches!(self.get(id, "z-index"), None | Some("auto")));
        for child in self.doc.children(id) {
            self.visit(depth + 1)?;
            let n = self.doc.node(child).ok_or(Error::InvalidDom)?;
            let NodeKind::Element { name, attributes } = &n.kind else {
                continue;
            };
            if self.get(child, "position") != Some("absolute")
                || self.display(child, name) == Display::None
                || attributes.iter().any(|a| a.name == "hidden")
                || matches!(name.as_str(), "img" | "br")
                || self.get(child, "display") == Some("contents")
            {
                continue;
            }
            let z = match self.get(child, "z-index") {
                None | Some("auto") => 0,
                Some(v) if isolated => match v.parse::<i32>() {
                    Ok(z) if (-32768..=32767).contains(&z) => z,
                    _ => continue,
                },
                _ => continue,
            };
            let font = self.text_style(child, parent).font;
            let valid = |p| {
                self.get(child, p).is_some_and(|v| {
                    length(
                        v,
                        self.out.viewport.width.max(self.out.viewport.height),
                        font,
                        self.limits.max_extent,
                        self.out.viewport,
                    )
                    .is_some()
                })
            };
            let auto = |p| matches!(self.get(child, p), None | Some("auto"));
            if !(valid("left") || valid("right"))
                || !(valid("top") || valid("bottom"))
                || !(valid("width") || (auto("width") && valid("left") && valid("right")))
                || !(valid("height") || (auto("height") && valid("top") && valid("bottom")))
                || ["left", "right", "top", "bottom"]
                    .into_iter()
                    .any(|p| !auto(p) && !valid(p))
                || ["margin-top", "margin-right", "margin-bottom", "margin-left"]
                    .into_iter()
                    .any(|p| {
                        self.get(child, p).is_some_and(|v| {
                            length(
                                v,
                                self.limits.max_extent,
                                font,
                                self.limits.max_extent,
                                self.out.viewport,
                            ) != Some(0)
                        })
                    })
                || ["min-width", "min-height", "max-width", "max-height"]
                    .into_iter()
                    .any(|p| {
                        !matches!(self.get(child, p), None | Some("auto" | "none")) && !valid(p)
                    })
            {
                continue;
            }
            if plan.items.len() == MAX_POSITIONED_CHILDREN
                || self.planned_positioned_boxes == MAX_POSITIONED_BOXES
            {
                return Err(Error::Limit("positioned boxes"));
            }
            self.planned_positioned_boxes += 1;
            plan.items.push(AbsoluteItem { node: child, z });
            plan.skip.push(child);
        }
        plan.items.sort_by_key(|item| item.z);
        plan.skip.sort_unstable_by_key(|id| id.index());
        Ok(plan)
    }
    fn charge_positioned_paint(&mut self, n: usize) -> Result<(), Error> {
        self.positioned_paint_work = self
            .positioned_paint_work
            .checked_add(n)
            .filter(|&v| v <= MAX_POSITIONED_PAINT_WORK)
            .ok_or(Error::Limit("positioned paint work"))?;
        Ok(())
    }
    fn paint_absolute(
        &mut self,
        item: AbsoluteItem,
        style: TextStyle,
        containing: Rect,
        depth: usize,
        clip_x: bool,
        clip_y: bool,
    ) -> Result<(), Error> {
        let id = item.node;
        let NodeKind::Element { name, .. } = &self.doc.node(id).ok_or(Error::InvalidDom)?.kind
        else {
            return Err(Error::InvalidDom);
        };
        let s = self.text_style(id, style);
        let len = |p, b| self.len(id, p, b, s.font);
        for (prop, basis) in [
            ("left", containing.width),
            ("right", containing.width),
            ("top", containing.height),
            ("bottom", containing.height),
            ("width", containing.width),
            ("height", containing.height),
            ("min-width", containing.width),
            ("max-width", containing.width),
            ("min-height", containing.height),
            ("max-height", containing.height),
        ] {
            if !matches!(self.get(id, prop), None | Some("auto" | "none"))
                && len(prop, basis).is_none()
            {
                return Err(Error::Limit("positioned extent"));
            }
        }
        let (left, right, top, bottom) = (
            len("left", containing.width),
            len("right", containing.width),
            len("top", containing.height),
            len("bottom", containing.height),
        );
        let p = self.edges(
            id,
            [
                "padding-top",
                "padding-right",
                "padding-bottom",
                "padding-left",
            ],
            containing.width,
            s.font,
            0,
        );
        let (border, _) = self.borders(id, s);
        let horizontal = p.left + p.right + border[1] + border[3];
        let vertical = p.top + p.bottom + border[0] + border[2];
        let border_box = self.get(id, "box-sizing") == Some("border-box");
        let intrinsic = containing
            .width
            .saturating_sub(left.unwrap_or(0))
            .saturating_sub(right.unwrap_or(0))
            .saturating_sub(horizontal);
        let adjust = |v: u32| {
            if border_box {
                v.saturating_sub(vertical)
            } else {
                v
            }
        };
        let mut h = len("height", containing.height)
            .map(adjust)
            .unwrap_or_else(|| {
                containing
                    .height
                    .saturating_sub(top.unwrap_or(0))
                    .saturating_sub(bottom.unwrap_or(0))
                    .saturating_sub(vertical)
            });
        if let Some(max) = len("max-height", containing.height) {
            h = h.min(adjust(max));
        }
        if let Some(min) = len("min-height", containing.height) {
            h = h.max(adjust(min));
        }
        let start = self.out.commands.len();
        let old_page = self.out.page;
        let mut detached = Flow::new(0, 0, containing.width, style, start);
        let paint = self.block_sized(
            id,
            name,
            s,
            &mut detached,
            depth,
            BlockSizing {
                basis: containing.width,
                intrinsic_content: Some(intrinsic),
                flex_item: true,
                positioned_inner_height: Some(h),
            },
        )?;
        self.out.page = old_page;
        let x = containing.x
            + if let Some(l) = left {
                l as i32
            } else {
                containing.width as i32 - right.unwrap_or(0) as i32 - paint.rect.width as i32
            };
        let y = containing.y
            + if let Some(t) = top {
                t as i32
            } else {
                containing.height as i32 - bottom.unwrap_or(0) as i32 - paint.rect.height as i32
            };
        let mapped = |r: Rect| -> Result<Rect, Error> {
            let r = Rect {
                x: r.x
                    .checked_add(x)
                    .ok_or(Error::Limit("positioned extent"))?,
                y: r.y
                    .checked_add(y)
                    .ok_or(Error::Limit("positioned extent"))?,
                ..r
            };
            if (clip_x && (r.x < containing.x || r.right() > containing.right()))
                || (clip_y && (r.y < containing.y || r.bottom() > containing.bottom()))
            {
                return Err(Error::Limit("absolute clipping unsupported"));
            }
            Ok(r)
        };
        self.bound(mapped(paint.rect)?)?;
        let own_clip_x = matches!(self.get(id, "overflow-x"), Some("hidden" | "clip"));
        let own_clip_y = matches!(self.get(id, "overflow-y"), Some("hidden" | "clip"));
        let own_padding = Rect {
            x: paint.rect.x + paint.border[3] as i32,
            y: paint.rect.y + paint.border[0] as i32,
            width: paint
                .rect
                .width
                .saturating_sub(paint.border[1] + paint.border[3]),
            height: paint
                .rect
                .height
                .saturating_sub(paint.border[0] + paint.border[2]),
        };
        self.charge_positioned_paint(self.out.commands.len() - start)?;
        for i in start..self.out.commands.len() {
            let command = &self.out.commands[i];
            let rect = command.rect;
            // The element's own background/borders are not its clipped content.
            if !(command.node == id && matches!(command.kind, DrawKind::Fill(_)))
                && ((own_clip_x && (rect.x < own_padding.x || rect.right() > own_padding.right()))
                    || (own_clip_y
                        && (rect.y < own_padding.y || rect.bottom() > own_padding.bottom())))
            {
                return Err(Error::Limit("absolute clipping unsupported"));
            }
            let r = mapped(rect)?;
            self.bound(r)?;
            self.out.commands[i].rect = r;
        }
        self.out.stats.positioned_boxes += 1;
        Ok(())
    }
    fn unsupported_relative(&self, id: NodeId) -> bool {
        self.get(id, "position") == Some("sticky")
            || (self.get(id, "position") == Some("relative")
                && ["top", "right", "bottom", "left"]
                    .into_iter()
                    .any(|prop| !matches!(self.get(id, prop), None | Some("auto" | "0" | "0px"))))
    }
    // Narrow, ordinary media wrapper: one direct block image with 100% by
    // 100% dimensions, and only bounded collapsing whitespace/comments.
    // Its exact used content width determines a preferred auto block height.
    // No flex/grid item, general percentage chain, clipping, or resource
    // authorization is inferred from this geometry.
    fn direct_ratio_image(
        &mut self,
        id: NodeId,
        width: u32,
        depth: usize,
        specified: Option<u32>,
    ) -> Result<Option<(NodeId, u32)>, Error> {
        let Some(ratio) = self
            .get(id, "aspect-ratio")
            .and_then(crate::css::aspect::parse)
        else {
            return Ok(None);
        };
        if width == 0
            || !matches!(self.get(id, "min-height"), None | Some("auto"))
            || !matches!(self.get(id, "max-height"), None | Some("none"))
            || self.get(id, "height").is_some_and(|v| {
                v != "auto" && (specified.is_none() || crate::css::math::has_percent(v))
            })
            || self.unsupported_relative(id)
            || !matches!(self.get(id, "position"), None | Some("static" | "relative"))
            || !matches!(self.get(id, "display"), None | Some("block" | "flow-root"))
        {
            return Ok(None);
        }
        let mut image = None;
        let mut whitespace_bytes = 0usize;
        let doc = self.doc;
        for (index, child) in doc.children(id).take(9).enumerate() {
            // Speculative scanning is charged, independently of normal visits.
            self.visit(depth + 1)?;
            if index == 8 {
                return Ok(None);
            }
            let node = doc.node(child).ok_or(Error::InvalidDom)?;
            match &node.kind {
                NodeKind::Comment(_) => (),
                NodeKind::Text(text) => {
                    whitespace_bytes = whitespace_bytes.saturating_add(text.len());
                    if whitespace_bytes > 512 || !text.chars().all(css_space) {
                        return Ok(None);
                    }
                }
                NodeKind::Element { name, attributes }
                    if name == "img"
                        && image.is_none()
                        && !attributes.iter().any(|a| a.name == "hidden")
                        && self.get(child, "display") == Some("block")
                        && matches!(self.get(child, "position"), None | Some("static"))
                        && self.get(child, "width") == Some("100%")
                        && self.get(child, "height") == Some("100%") =>
                {
                    image = Some(child);
                }
                _ => return Ok(None),
            }
        }
        let Some(image) = image else {
            return Ok(None);
        };
        let height = if let Some(height) = specified {
            height
        } else {
            let height = f64::from(width) / ratio;
            if !height.is_finite() || height > f64::from(self.limits.max_extent) {
                return Err(Error::Limit("block aspect extent"));
            }
            height.round().max(1.0) as u32
        };
        Ok(Some((image, height)))
    }
    fn block_sized(
        &mut self,
        id: NodeId,
        tag: &str,
        mut s: TextStyle,
        parent: &mut Flow,
        depth: usize,
        sizing: BlockSizing,
    ) -> Result<BlockPaint, Error> {
        // Flex/grid direct children are actually blockified here even when
        // their computed display is inline. Their background box may be much
        // wider than the glyph union. Do not authorize the inline-only ramp.
        // Nested independent ordinary inline spans may still qualify.
        if s.gradient_owner == Some(id) {
            s.gradient_owner = None;
            s.gradient_unsupported = true;
        }
        self.flush(parent, false)?;
        self.out.stats.blocks += 1;
        if self.unsupported_relative(id) {
            self.out.stats.unsupported_positioning += 1;
        }
        let m = self.edges(
            id,
            ["margin-top", "margin-right", "margin-bottom", "margin-left"],
            sizing.basis,
            s.font,
            if tag == "body" { 8 } else { 0 },
        );
        let p = self.edges(
            id,
            [
                "padding-top",
                "padding-right",
                "padding-bottom",
                "padding-left",
            ],
            sizing.basis,
            s.font,
            0,
        );
        let (border, border_colors) = self.borders(id, s);
        let horizontal = p
            .left
            .saturating_add(p.right)
            .saturating_add(border[1])
            .saturating_add(border[3]);
        let available = sizing.basis.saturating_sub(m.left.saturating_add(m.right));
        let requested = self.len(id, "width", sizing.basis, s.font);
        let border_box = self.get(id, "box-sizing") == Some("border-box");
        let content = requested
            .map(|w| {
                if border_box {
                    w.saturating_sub(horizontal)
                } else {
                    w
                }
            })
            .unwrap_or_else(|| {
                sizing
                    .intrinsic_content
                    .unwrap_or(available.saturating_sub(horizontal))
            });
        let mut content = content;
        if let Some(max) = self.len(id, "max-width", sizing.basis, s.font) {
            content = content.min(if border_box {
                max.saturating_sub(horizontal)
            } else {
                max
            });
        }
        if let Some(min) = self.len(id, "min-width", sizing.basis, s.font) {
            content = content.max(if border_box {
                min.saturating_sub(horizontal)
            } else {
                min
            });
        }
        let outer = horizontal.saturating_add(content);
        let auto_left = !sizing.flex_item && self.get(id, "margin-left") == Some("auto");
        let auto_right = !sizing.flex_item && self.get(id, "margin-right") == Some("auto");
        let spare = available.saturating_sub(outer);
        let x = parent.x
            + m.left as i32
            + if auto_left {
                if auto_right {
                    spare as i32 / 2
                } else {
                    spare as i32
                }
            } else {
                0
            };
        let y = parent.y + m.top as i32;
        self.bound(Rect {
            x,
            y,
            width: outer,
            height: 0,
        })?;
        let bg = self
            .get(id, "background-color")
            .and_then(color)
            .unwrap_or(Color::TRANSPARENT);
        let fill = if s.visible && bg.3 > 0 && self.canvas_source != Some(id) {
            let fill = self.push(DrawCommand {
                node: id,
                rect: Rect {
                    x,
                    y,
                    width: outer,
                    height: 0,
                },
                kind: DrawKind::Fill(bg),
            })?;
            self.remember_rounded_background(id, border);
            Some(fill)
        } else {
            None
        };
        let mut border_draw = [None; 4];
        for i in 0..4 {
            if border[i] > 0 && border_colors[i].3 > 0 && s.visible {
                border_draw[i] = Some(self.push(DrawCommand {
                    node: id,
                    rect: Rect {
                        x,
                        y,
                        width: 0,
                        height: 0,
                    },
                    kind: DrawKind::Fill(border_colors[i]),
                })?);
            }
        }
        let plan = self.absolute_plan(id, tag, s, depth)?;
        let content_start = self.out.commands.len();
        let inner_y = y + p.top as i32 + border[0] as i32;
        let mut inner = Flow::new(
            x + p.left as i32 + border[3] as i32,
            inner_y,
            content,
            s,
            self.out.commands.len(),
        );
        // Basic in-flow markers, without scanning previous siblings. A
        // suppressed marker never suppresses this actual list item's ordinal.
        if tag == "li" && self.get(id, "display").is_none_or(|d| d == "list-item") {
            parent.list_index = parent.list_index.saturating_add(1);
            let marker_type = self.get(id, "list-style-type");
            if marker_type != Some("none") {
                let ordered = match marker_type {
                    Some("decimal") => true,
                    Some("disc") => false,
                    // Preserve the existing Unstyled/custom StyleSource
                    // ordered-parent behavior when no modeled type is supplied.
                    _ => self
                        .doc
                        .node(id)
                        .and_then(|n| n.parent)
                        .and_then(|p| self.doc.node(p))
                        .is_some_and(
                            |n| matches!(&n.kind, NodeKind::Element { name, .. } if name == "ol"),
                        ),
                };
                let marker = if ordered {
                    format!("{}. ", parent.list_index)
                } else {
                    "\u{2022} ".to_owned()
                };
                self.text(id, &marker, s, &mut inner)?;
            }
        }
        let specified = self.len(id, "height", self.out.viewport.height, s.font);
        if matches!(tag, "div" | "section" | "figure" | "article")
            && !sizing.flex_item
            && sizing.positioned_inner_height.is_none()
            && plan.items.is_empty()
            && horizontal == 0
            && p.top == 0
            && p.bottom == 0
            && border[0] == 0
            && border[2] == 0
            && s.whitespace == WhiteSpace::Normal
        {
            inner.ratio_image = self.direct_ratio_image(id, content, depth, specified)?;
        }
        let min = self
            .len(id, "min-height", self.out.viewport.height, s.font)
            .unwrap_or(0);
        let minimum_inner_height = specified
            .unwrap_or(0)
            .max(min)
            .saturating_sub(if border_box {
                p.top + p.bottom + border[0] + border[2]
            } else {
                0
            });
        let minimum_inner_height = sizing
            .positioned_inner_height
            .unwrap_or(minimum_inner_height)
            .max(inner.ratio_image.map_or(0, |(_, height)| height));
        // The closed disclosure has only one visible summary (or a default
        // generated one). Do not let flex/grid planners inspect the hidden
        // children as items; use this subset's normal-flow fallback.
        let formatted = match self.get(id, "display") {
            _ if self.closed_details(id) => false,
            Some("flex") => self.flex_children(
                id,
                s,
                &mut inner,
                depth,
                FlexContainer {
                    minimum_inner_height,
                    definite_height: specified.is_some()
                        || sizing.positioned_inner_height.is_some(),
                    skip: &plan.skip,
                },
            )?,
            Some("grid") => self.grid_children(id, s, &mut inner, depth, &plan.skip)?,
            _ => false,
        };
        if !formatted {
            self.children_except(id, s, &mut inner, depth, &plan.skip)?;
        }
        self.flush(&mut inner, false)?;
        let actual = (inner.y - inner_y).max(0) as u32;
        // Preserve the pilot's explicit-height-as-minimum overflow behavior.
        let height = sizing
            .positioned_inner_height
            .unwrap_or(actual.max(minimum_inner_height))
            .saturating_add(p.top)
            .saturating_add(p.bottom)
            .saturating_add(border[0])
            .saturating_add(border[2]);
        let r = Rect {
            x,
            y,
            width: outer,
            height,
        };
        let paint = BlockPaint {
            rect: r,
            margin: m,
            border,
            fill,
            border_draw,
            auto_height: specified.is_none() && sizing.positioned_inner_height.is_none(),
            has_positioned_children: !plan.items.is_empty(),
        };
        self.set_block_paint(paint)?;
        let containing = if tag == "body"
            && !matches!(self.get(id, "position"), Some("relative" | "absolute"))
        {
            Rect {
                x: 0,
                y: 0,
                width: self.out.viewport.width,
                height: self.out.viewport.height,
            }
        } else {
            Rect {
                x: x + border[3] as i32,
                y: y + border[0] as i32,
                width: outer.saturating_sub(border[1] + border[3]),
                height: height.saturating_sub(border[0] + border[2]),
            }
        };
        let clip_x = matches!(self.get(id, "overflow-x"), Some("hidden" | "clip"));
        let clip_y = matches!(self.get(id, "overflow-y"), Some("hidden" | "clip"));
        // A resource candidate may depend on normal-flow clipping even when
        // this pilot still paints overflow. Prove containment against the
        // actual padding box, without changing existing placeholder paint.
        let scroll_clip = ["overflow-x", "overflow-y"]
            .into_iter()
            .any(|p| matches!(self.get(id, p), Some("auto" | "scroll")));
        if clip_x || clip_y || scroll_clip {
            let count = self.out.commands.len() - content_start;
            if self
                .image_clip_work
                .checked_add(count)
                .is_none_or(|v| v > MAX_POSITIONED_PAINT_WORK)
            {
                self.out.stats.image_clip_limit = true;
            } else if !self.out.stats.image_clip_limit {
                self.image_clip_work += count;
                // Fixed/max-height clipping is not fully represented by the
                // pilot's height-as-minimum path. Root overflow and sub-scroll
                // containers are also ambiguous: never authorize those.
                let ambiguous = scroll_clip
                    || matches!(tag, "html" | "body")
                    || !matches!(self.get(id, "height"), None | Some("auto"))
                    || !matches!(self.get(id, "max-height"), None | Some("none"));
                for command in &mut self.out.commands[content_start..] {
                    if let DrawKind::ImagePlaceholder {
                        ref mut clip_proven,
                        ..
                    } = command.kind
                    {
                        let r = command.rect;
                        if ambiguous
                            || (clip_x && (r.x < containing.x || r.right() > containing.right()))
                            || (clip_y && (r.y < containing.y || r.bottom() > containing.bottom()))
                        {
                            *clip_proven = false;
                        }
                    }
                }
            }
        }
        let mut cursor = content_start;
        for item in plan.items {
            let start = self.out.commands.len();
            self.paint_absolute(item, s, containing, depth + 1, clip_x, clip_y)?;
            let end = self.out.commands.len();
            if item.z < 0 {
                self.charge_positioned_paint(end - cursor)?;
                self.out.commands[cursor..end].rotate_right(end - start);
                cursor += end - start;
            }
        }
        parent.y = y + height as i32 + m.bottom as i32;
        self.bound(Rect {
            x: parent.x,
            y: parent.y,
            width: 0,
            height: 0,
        })?;
        parent.line_start = self.out.commands.len();
        Ok(paint)
    }
    fn set_block_paint(&mut self, paint: BlockPaint) -> Result<(), Error> {
        let BlockPaint {
            rect: r,
            border,
            fill,
            border_draw,
            ..
        } = paint;
        let Rect {
            x,
            y,
            width: outer,
            height,
        } = r;
        self.bound(r)?;
        if let Some(i) = fill {
            self.out.commands[i].rect = r;
        }
        let border_rects = [
            Rect {
                x,
                y,
                width: outer,
                height: border[0],
            },
            Rect {
                x: x + outer as i32 - border[1] as i32,
                y,
                width: border[1],
                height,
            },
            Rect {
                x,
                y: y + height as i32 - border[2] as i32,
                width: outer,
                height: border[2],
            },
            Rect {
                x,
                y,
                width: border[3],
                height,
            },
        ];
        for i in 0..4 {
            if let Some(index) = border_draw[i] {
                self.out.commands[index].rect = border_rects[i];
            }
        }
        Ok(())
    }
}

pub fn layout(
    doc: &Document,
    styles: &dyn StyleSource,
    viewport: Viewport,
    limits: Limits,
) -> Result<DisplayList, Error> {
    layout_impl(doc, styles, viewport, limits, None)
}

/// Font-aware normal-flow layout using explicit host font measurement.
/// Long unbreakable words overflow instead of splitting a combining sequence.
pub fn layout_with_measurer(
    doc: &Document,
    styles: &dyn StyleSource,
    viewport: Viewport,
    limits: Limits,
    measure: &dyn TextMeasure,
) -> Result<DisplayList, Error> {
    layout_impl(doc, styles, viewport, limits, Some(measure))
}
// CSS Backgrounds 3 §2.11: in our solid-color-only HTML subset, root
// background paints the canvas, or body background when root is transparent.
// No image/gradient or containment semantics are inferred for unsupported CSS.
fn canvas_color(doc: &Document, styles: &dyn StyleSource) -> Option<(NodeId, Color)> {
    let shown = |id: NodeId| {
        styles.value(id, "display") != Some("none")
            && doc.node(id).is_some_and(|n| {
                matches!(&n.kind, NodeKind::Element { attributes,.. }
                if !attributes.iter().any(|a|a.name=="hidden"))
            })
    };
    let background = |id| {
        styles
            .value(id, "background-color")
            .and_then(color)
            .unwrap_or(Color::TRANSPARENT)
    };
    let root = doc.html();
    if !shown(root) {
        return None;
    }
    let c = background(root);
    if c.3 > 0 {
        return Some((root, c));
    }
    let body = doc.body();
    if doc.node(body).is_some_and(|n| n.parent == Some(root)) && shown(body) {
        let c = background(body);
        if c.3 > 0 {
            return Some((body, c));
        }
    }
    None
}

fn layout_impl(
    doc: &Document,
    styles: &dyn StyleSource,
    viewport: Viewport,
    limits: Limits,
    measure: Option<&dyn TextMeasure>,
) -> Result<DisplayList, Error> {
    if limits.max_nodes == 0
        || limits.max_depth == 0
        || limits.max_depth > 256
        || limits.max_draw_items == 0
        || limits.max_draw_items > 1_000_000
        || limits.max_text_bytes == 0
        || limits.max_text_bytes > 64 * 1024 * 1024
        || limits.max_retained_bytes < size_of::<DrawCommand>()
        || limits.max_extent == 0
        || limits.max_extent > 16_000_000
    {
        return Err(Error::InvalidLimits);
    }
    if viewport.width == 0
        || viewport.height == 0
        || viewport.width > limits.max_extent
        || viewport.height > limits.max_extent
    {
        return Err(Error::InvalidViewport);
    }
    if doc.nodes().len() > limits.max_nodes {
        return Err(Error::Limit("DOM nodes"));
    }
    if !doc.validate_links() {
        return Err(Error::InvalidDom);
    }
    let canvas = canvas_color(doc, styles);
    let mut engine = Engine {
        doc,
        styles,
        measure,
        measured_bytes: 0,
        case_work_bytes: 0,
        active_flex_items: 0,
        translated_flex_commands: 0,
        positioned_paint_work: 0,
        image_clip_work: 0,
        planned_positioned_boxes: 0,
        canvas_source: canvas.map(|(source, _)| source),
        rounded_candidates: Vec::new(),
        rounded_checks: 0,
        limits,
        out: DisplayList {
            viewport,
            page: viewport,
            commands: Vec::new(),
            text: String::new(),
            gradients: Vec::new(),
            rounded: Vec::new(),
            stats: Stats::default(),
        },
    };
    // Add the canvas below every element, through the same bounded draw-item
    // path. The propagated source does not paint a second layer.
    let canvas_index = if let Some((_, color)) = canvas {
        Some(engine.push(DrawCommand {
            node: doc.root(),
            rect: Rect {
                x: 0,
                y: 0,
                width: viewport.width,
                height: viewport.height,
            },
            kind: DrawKind::Fill(color),
        })?)
    } else {
        None
    };
    let style = TextStyle::default();
    let mut flow = Flow::new(0, 0, viewport.width, style, engine.out.commands.len());
    engine.node(doc.root(), style, &mut flow, 0)?;
    engine.flush(&mut flow, false)?;
    if let Some(index) = canvas_index {
        let page = engine.out.page;
        engine.out.commands[index].rect.width = page.width;
        engine.out.commands[index].rect.height = page.height;
    }
    engine.finish_gradients();
    engine.finish_rounded_backgrounds();
    engine.out.stats.draw_items = engine.out.commands.len();
    engine.out.stats.text_bytes = engine.out.text.len();
    engine.out.stats.retained_bytes = engine.retained();
    Ok(engine.out)
}

/// The exact anchor reached by a painted viewport hit in an approved local document.
/// This does not confer permission to navigate; the owning host must check its page allowlist,
/// current document generation and explicit user/agent authorization before changing documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalAnchor<'a> {
    pub node: NodeId,
    pub page_id: &'a str,
}

/// Resolve a real paint hit to the nearest ancestor anchor with an exact `local:PAGE_ID` target.
/// The supplied display list must have been created from this same document generation.
/// No arbitrary click events, script execution, downloads, new tabs, remote URLs, paths or
/// percent-decoded redirects are supported. Transparent/hidden non-painted nodes cannot hit.
pub fn local_anchor_at<'a>(
    doc: &'a Document,
    paint: &DisplayList,
    scroll: Scroll,
    x: i32,
    y: i32,
) -> Option<LocalAnchor<'a>> {
    let mut node = paint.hit_test(scroll, x, y)?.command.node;
    let mut candidate = None;
    for _ in 0..doc.nodes().len() {
        let current = doc.node(node)?;
        if let NodeKind::Element { name, attributes } = &current.kind {
            // This synthetic route is not DOM event dispatch. Never bypass
            // an event handler on the clicked element or its ancestors.
            if attributes.iter().any(|a| a.name.starts_with("on")) {
                return None;
            }
            if name == "a" {
                if candidate.is_some() {
                    return None;
                }
                if attributes.iter().any(|a| {
                    a.name == "download"
                        || a.name.starts_with("on")
                        || (a.name == "target"
                            && !a.value.is_empty()
                            && !a.value.eq_ignore_ascii_case("_self"))
                }) {
                    return None;
                }
                let id = attributes
                    .iter()
                    .find(|a| a.name == "href")?
                    .value
                    .strip_prefix("local:")?;
                if id.is_empty()
                    || id.len() > 48
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    return None;
                }
                candidate = Some(LocalAnchor { node, page_id: id });
            }
        }
        match current.parent {
            Some(p) => node = p,
            None => return candidate,
        }
    }
    None
}

#[cfg(test)]
mod rounded_metadata_tests {
    use super::*;
    use crate::{css, html};

    #[test]
    fn ambiguous_rounded_owner_never_gets_metadata_or_changes_fill_commands() {
        let doc = html::parse(
            b"<div style='width:40px;height:20px;background:red;border-radius:5px'>Text</div>",
            html::Limits::default(),
            html::ScanMode::Scalar,
        )
        .unwrap();
        let styles = css::compute(&doc, &[], css::Limits::default()).unwrap();
        let viewport = Viewport {
            width: 200,
            height: 100,
        };
        let limits = Limits::default();
        let owner = doc.first_element("div").unwrap();
        for duplicate_fill in [true, false] {
            let mut out = layout(&doc, &styles, viewport, limits).unwrap();
            let command = out
                .commands()
                .iter()
                .find(|c| c.node == owner && matches!(c.kind, DrawKind::Fill(_)))
                .copied()
                .unwrap();
            assert!(out.rounded_background(&command).is_some());
            // Reuse an actual emitted background and run the same production
            // metadata routine against a deliberately ambiguous internal state.
            out.rounded = Vec::new();
            let mut engine = Engine {
                doc: &doc,
                styles: &styles,
                measure: None,
                measured_bytes: 0,
                case_work_bytes: 0,
                active_flex_items: 0,
                translated_flex_commands: 0,
                positioned_paint_work: 0,
                image_clip_work: 0,
                planned_positioned_boxes: 0,
                canvas_source: None,
                rounded_candidates: Vec::new(),
                rounded_checks: 0,
                limits,
                out,
            };
            engine.remember_rounded_background(owner, [0; 4]);
            assert_eq!(engine.rounded_candidates.len(), 1);
            if duplicate_fill {
                // A second actual Fill record for this node must not be
                // mistaken for a unique background, even at a different box.
                let mut second = command;
                second.rect.x += 1;
                engine.push(second).unwrap();
            } else {
                // Repeated provenance recording alone is also ambiguous.
                engine.remember_rounded_background(owner, [0; 4]);
            }
            let unchanged = engine.out.commands.clone();
            engine.finish_rounded_backgrounds();
            assert_eq!(engine.out.commands, unchanged);
            assert!(engine.out.rounded.is_empty());
            assert!(engine.out.rounded_background(&command).is_none());
        }
    }
}

#[cfg(test)]
mod text_case_tests {
    use super::*;

    #[test]
    fn ascii_case_projection_has_exact_fragment_and_cumulative_limits() {
        let mut work = MAX_CASE_WORK_BYTES - 2;
        assert_eq!(project_case("a", TextCase::Upper, &mut work).unwrap(), "A");
        assert_eq!(work, MAX_CASE_WORK_BYTES);
        assert!(matches!(
            project_case("b", TextCase::Lower, &mut work),
            Err(Error::Limit("text transform work"))
        ));
        assert_eq!(work, MAX_CASE_WORK_BYTES);
        let oversized = "a".repeat(MAX_CASE_FRAGMENT_BYTES + 1);
        assert!(matches!(
            project_case(&oversized, TextCase::Upper, &mut work).unwrap(),
            Cow::Borrowed(value) if value == oversized.as_str()
        ));
        assert_eq!(work, MAX_CASE_WORK_BYTES);
        let mut work = 0;
        assert_eq!(
            project_case("MiXéÅ\t\n", TextCase::Lower, &mut work).unwrap(),
            "mixéÅ\t\n"
        );
        assert_eq!(work, "MiXéÅ\t\n".len() * 2);
    }
}
