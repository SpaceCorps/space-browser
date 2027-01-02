//! CPU painting of the actual layout display list and native browser chrome.
//! No screenshots, external image/font URLs, GPU dependency or page execution.
use crate::{BrowserShell, ChromeTarget, Dpi, SurfaceSize, contains};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use space_browser::{
    image_fit::{self, Fit, Position},
    layout::{Color, DrawKind, Rect, RoundedBackground},
};
use space_browser_text_shaping::{
    Limits as ShapingLimits,
    raster_face::{RasterBudget, RasterFace},
};
use std::{
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    rc::Rc,
};
const STRIP: Color = Color(231, 235, 240, 255);
const TOOLBAR: Color = Color(255, 255, 255, 255);
const INK: Color = Color(44, 55, 72, 255);
const MUTED: Color = Color(96, 110, 129, 255);
const DISABLED: Color = Color(174, 184, 197, 255);
const HOVER: Color = Color(222, 229, 238, 255);
const OMNIBOX: Color = Color(239, 243, 247, 255);
const ACCENT: Color = Color(37, 111, 135, 255);
const FOCUS: Color = Color(67, 123, 195, 255);
const DIVIDER: Color = Color(210, 218, 228, 255);
const WHITE: Color = Color(255, 255, 255, 255);
const MAX_GLYPHS: usize = 80_000;
// Additional bounded corner-mask samples, not a larger image/glyph budget.
const MAX_ROUNDED_SAMPLES: u64 = 4 * 1024 * 1024;
pub fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let rx = (a.x + a.width as i32).min(b.x + b.width as i32);
    let by = (a.y + a.height as i32).min(b.y + b.height as i32);
    (rx > x && by > y).then_some(Rect {
        x,
        y,
        width: (rx - x) as u32,
        height: (by - y) as u32,
    })
}
fn rgb(c: Color) -> u32 {
    u32::from(c.0) << 16 | u32::from(c.1) << 8 | u32::from(c.2)
}
fn gradient_color_at(
    paint: &space_browser::layout::GradientPaint,
    x: f64,
    y: f64,
) -> Option<Color> {
    let [r, g, b, a] = paint
        .line
        .fraction(x, y)
        .and_then(|f| paint.ramp.sample(f))?;
    Some(Color(r, g, b, a))
}
// Nearest-neighbor sampling of continuous fitted edges at device-pixel
// centers. Reject letterbox pixels before converting to source indices.
fn fitted_sample(
    pixel: i32,
    dest_start: f64,
    dest_end: f64,
    source_start: f64,
    source_end: f64,
    axis: u32,
) -> Option<usize> {
    let center = f64::from(pixel) + 0.5;
    if center < dest_start || center >= dest_end {
        return None;
    }
    let fraction = (center - dest_start) / (dest_end - dest_start);
    let source = source_start + fraction * (source_end - source_start);
    Some(source.floor().clamp(0.0, f64::from(axis - 1)) as usize)
}
// Transform the 4x4 device-pixel lattice into the existing normalized
// 1/256 CSS-pixel shape. Called only for a pixel inside the positive box.
fn rounded_axis_samples(pixel: i32, origin: i32, physical: u32, css: u32) -> [u32; 4] {
    let local = (i64::from(pixel) - i64::from(origin)) as u64 * 256;
    [32, 96, 160, 224]
        .map(|offset| ((local + offset) * u64::from(css) / u64::from(physical)) as u32)
}

pub struct Canvas {
    size: SurfaceSize,
    pixels: Vec<u32>,
    // Reused horizontal source samples for the current clipped image. The
    // surface's dimension cap bounds the requested entries; no decoded
    // raster or page resource is retained here.
    image_x_samples: Vec<usize>,
}
impl Canvas {
    pub fn new(size: SurfaceSize) -> io::Result<Self> {
        if !size.valid() {
            return Err(io::Error::other("surface dimensions exceed budget"));
        }
        let count = size
            .width
            .checked_mul(size.height)
            .ok_or_else(|| io::Error::other("surface overflow"))? as usize;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(count)
            .map_err(|_| io::Error::other("surface allocation failed"))?;
        pixels.resize(count, 0);
        Ok(Self {
            size,
            pixels,
            image_x_samples: Vec::new(),
        })
    }
    pub fn size(&self) -> SurfaceSize {
        self.size
    }
    pub fn rect(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: self.size.width,
            height: self.size.height,
        }
    }
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }
    pub fn pixel(&self, x: u32, y: u32) -> Option<u32> {
        (x < self.size.width && y < self.size.height)
            .then(|| self.pixels[(y * self.size.width + x) as usize])
    }
    pub fn clear(&mut self, c: Color) {
        self.pixels.fill(rgb(c))
    }
    fn raster_image(
        &mut self,
        rect: Rect,
        clip: Rect,
        image: &space_browser_raster::Image,
        fit: Fit,
        position: Position,
        budget: &mut u64,
    ) -> bool {
        let Some(clip) = intersect(rect, clip).and_then(|r| intersect(r, self.rect())) else {
            return true;
        };
        if rect.width == 0 || rect.height == 0 || image.width() == 0 || image.height() == 0 {
            return false;
        }
        let cost = u64::from(clip.width) * u64::from(clip.height);
        if cost > *budget {
            return false;
        }
        *budget -= cost;
        // The entire original visible box is still charged. A contain
        // letterbox is transparent to the already painted background.
        // Preserve the established integer Fill path exactly.
        let mapping = if fit == Fit::Fill {
            None
        } else {
            match image_fit::map(image.width(), image.height(), rect, clip, fit, position) {
                Ok(Some(mapping)) => Some(mapping),
                Ok(None) => return true,
                Err(_) => return false,
            }
        };
        let src = image.rgba();
        let stride = image.stride_bytes();
        // X is independent of Y for both the existing integer Fill mapping
        // and fitted continuous edges. Reuse exactly the same per-axis
        // sampler, without changing floating-point operation ordering.
        let sample_x = |x: i32| {
            if let Some(m) = mapping {
                fitted_sample(
                    x,
                    m.destination.left,
                    m.destination.right,
                    m.source.left,
                    m.source.right,
                    image.width(),
                )
            } else {
                Some(
                    ((i64::from(x) - i64::from(rect.x)) as u64 * u64::from(image.width())
                        / u64::from(rect.width)) as usize,
                )
            }
        };
        // One-row clips need no reuse. A failed scratch allocation uses the
        // original sampler per pixel rather than changing output or budget.
        // usize::MAX cannot be a source index (even a u32::MAX-wide axis
        // ends at u32::MAX - 1), and denotes an untouched letterbox column.
        self.image_x_samples.clear();
        let cached_x = clip.height > 1
            && self
                .image_x_samples
                .try_reserve_exact(clip.width as usize)
                .is_ok();
        if cached_x {
            self.image_x_samples.extend(
                (clip.x..clip.x + clip.width as i32)
                    .map(|x| sample_x(x).unwrap_or(usize::MAX)),
            );
        }
        for y in clip.y..clip.y + clip.height as i32 {
            let sy = if let Some(m) = mapping {
                let Some(sy) = fitted_sample(
                    y,
                    m.destination.top,
                    m.destination.bottom,
                    m.source.top,
                    m.source.bottom,
                    image.height(),
                ) else {
                    continue;
                };
                sy
            } else {
                ((i64::from(y) - i64::from(rect.y)) as u64 * u64::from(image.height())
                    / u64::from(rect.height)) as usize
            };
            for x in clip.x..clip.x + clip.width as i32 {
                let sx = if cached_x {
                    self.image_x_samples[(x - clip.x) as usize]
                } else {
                    sample_x(x).unwrap_or(usize::MAX)
                };
                if sx == usize::MAX {
                    continue;
                }
                let at = sy * stride + sx * 4;
                let c = Color(src[at], src[at + 1], src[at + 2], src[at + 3]);
                self.blend(x, y, c, 1., clip)
            }
        }
        true
    }
    fn blend(&mut self, x: i32, y: i32, c: Color, coverage: f32, clip: Rect) {
        if !contains(clip, x, y)
            || x < 0
            || y < 0
            || x >= self.size.width as i32
            || y >= self.size.height as i32
        {
            return;
        }
        let a = (f32::from(c.3) * coverage.clamp(0., 1.)).round() as u32;
        if a == 0 {
            return;
        }
        let idx = (y as u32 * self.size.width + x as u32) as usize;
        if a == 255 {
            self.pixels[idx] = rgb(c);
            return;
        }
        let p = self.pixels[idx];
        let inv = 255 - a;
        let r = (u32::from(c.0) * a + ((p >> 16) & 255) * inv + 127) / 255;
        let g = (u32::from(c.1) * a + ((p >> 8) & 255) * inv + 127) / 255;
        let b = (u32::from(c.2) * a + (p & 255) * inv + 127) / 255;
        self.pixels[idx] = (r << 16) | (g << 8) | b;
    }
    pub fn fill(&mut self, r: Rect, c: Color, clip: Rect) {
        let Some(r) = intersect(r, clip).and_then(|r| intersect(r, self.rect())) else {
            return;
        };
        if c.3 == 0 {
            return;
        }
        if c.3 == 255 {
            let w = self.size.width as usize;
            for y in r.y as usize..(r.y as u32 + r.height) as usize {
                let x = y * w + r.x as usize;
                self.pixels[x..x + r.width as usize].fill(rgb(c));
            }
        } else {
            for y in r.y..r.y + r.height as i32 {
                for x in r.x..r.x + r.width as i32 {
                    self.blend(x, y, c, 1., r)
                }
            }
        }
    }
    // Content backgrounds only; the separate existing chrome rounding path
    // remains unchanged. Refusal occurs before touching any framebuffer pixel.
    fn rounded_solid_background(
        &mut self,
        rect: Rect,
        clip: Rect,
        rounded: &RoundedBackground,
        budget: &mut u64,
    ) -> bool {
        let css = rounded.rect;
        if rect.width == 0
            || rect.height == 0
            || rect.width > i32::MAX as u32
            || rect.height > i32::MAX as u32
            || css.width == 0
            || css.height == 0
            || css.width > 1_000_000
            || css.height > 1_000_000
        {
            return false;
        }
        let Some(right) = rect.x.checked_add(rect.width as i32) else {
            return false;
        };
        let Some(bottom) = rect.y.checked_add(rect.height as i32) else {
            return false;
        };
        let Some(clip) = intersect(rect, clip).and_then(|r| intersect(r, self.rect())) else {
            return true;
        };
        // Conservatively enclose all potential corner samples in integer
        // physical boxes. Only those samples need an ellipse evaluation;
        // every interior pixel keeps the normal fast rectangular fill.
        let extent = |radius: u32, physical: u32, css: u32| {
            (u64::from(radius) * u64::from(physical))
                .div_ceil(u64::from(css) * 256)
                .min(u64::from(physical)) as u32
        };
        let axes = rounded.shape.radii_subpixels().map(|[rx, ry]| {
            [
                extent(rx, rect.width, css.width),
                extent(ry, rect.height, css.height),
            ]
        });
        let corners = [
            Rect {
                x: rect.x,
                y: rect.y,
                width: axes[0][0],
                height: axes[0][1],
            },
            Rect {
                x: right - axes[1][0] as i32,
                y: rect.y,
                width: axes[1][0],
                height: axes[1][1],
            },
            Rect {
                x: right - axes[2][0] as i32,
                y: bottom - axes[2][1] as i32,
                width: axes[2][0],
                height: axes[2][1],
            },
            Rect {
                x: rect.x,
                y: bottom - axes[3][1] as i32,
                width: axes[3][0],
                height: axes[3][1],
            },
        ];
        // Charge every 4x4 evaluation, overcount overlapping corner boxes,
        // and reject the entire optional rounded operation before paint.
        let cost = corners
            .iter()
            .filter_map(|&corner| intersect(corner, clip))
            .map(|r| u64::from(r.width) * u64::from(r.height) * 16)
            .sum::<u64>();
        if cost > *budget {
            return false;
        }
        *budget -= cost;
        let clip_right = clip.x + clip.width as i32;
        for y in clip.y..clip.y + clip.height as i32 {
            let active = |r: Rect| r.width > 0 && y >= r.y && y < r.y + r.height as i32;
            let left_end = [corners[0], corners[3]]
                .into_iter()
                .filter(|&r| active(r))
                .map(|r| r.x + r.width as i32)
                .max()
                .unwrap_or(rect.x)
                .clamp(clip.x, clip_right);
            let right_start = [corners[1], corners[2]]
                .into_iter()
                .filter(|&r| active(r))
                .map(|r| r.x)
                .min()
                .unwrap_or(right)
                .clamp(clip.x, clip_right);
            if left_end >= right_start {
                self.rounded_solid_edge(clip.x..clip_right, y, rect, clip, rounded);
            } else {
                self.rounded_solid_edge(clip.x..left_end, y, rect, clip, rounded);
                self.fill(
                    Rect {
                        x: left_end,
                        y,
                        width: (right_start - left_end) as u32,
                        height: 1,
                    },
                    rounded.color,
                    clip,
                );
                self.rounded_solid_edge(right_start..clip_right, y, rect, clip, rounded);
            }
        }
        true
    }

    fn rounded_solid_edge(
        &mut self,
        range: std::ops::Range<i32>,
        y: i32,
        rect: Rect,
        clip: Rect,
        rounded: &RoundedBackground,
    ) {
        if range.is_empty() {
            return;
        }
        let ys = rounded_axis_samples(y, rect.y, rect.height, rounded.rect.height);
        for x in range {
            let xs = rounded_axis_samples(x, rect.x, rect.width, rounded.rect.width);
            let mut covered = 0u8;
            for sy in ys {
                for sx in xs {
                    covered += u8::from(rounded.shape.contains_subpixel(sx, sy));
                }
            }
            self.blend(x, y, rounded.color, f32::from(covered) / 16.0, clip);
        }
    }

    pub fn rounded(&mut self, r: Rect, rad: i32, c: Color, clip: Rect) {
        let Some(visible) = intersect(r, clip).and_then(|r| intersect(r, self.rect())) else {
            return;
        };
        let rad = rad
            .max(0)
            .min((r.width.min(r.height) as i32 - 1).max(0) / 2);
        if rad == 0 {
            self.fill(r, c, clip);
            return;
        }
        for y in visible.y..visible.y + visible.height as i32 {
            for x in visible.x..visible.x + visible.width as i32 {
                let cx = x.clamp(r.x + rad, r.x + r.width as i32 - rad - 1);
                let cy = y.clamp(r.y + rad, r.y + r.height as i32 - rad - 1);
                let dist = ((x - cx) * (x - cx) + (y - cy) * (y - cy)) as f32;
                let alpha = (rad as f32 + 0.5 - dist.sqrt()).clamp(0., 1.);
                if alpha > 0. {
                    self.blend(x, y, c, alpha, visible)
                }
            }
        }
    }
    pub fn line(&mut self, a: (i32, i32), b: (i32, i32), c: Color, clip: Rect) {
        let Some(v) = intersect(clip, self.rect()) else {
            return;
        };
        let (x, y) = (a.0 as f64, a.1 as f64);
        let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
        let p = [-dx, dx, -dy, dy];
        let q = [
            x - f64::from(v.x),
            f64::from(v.x + v.width as i32 - 1) - x,
            y - f64::from(v.y),
            f64::from(v.y + v.height as i32 - 1) - y,
        ];
        let (mut lo, mut hi) = (0f64, 1f64);
        for (p, q) in p.into_iter().zip(q) {
            if p == 0. {
                if q < 0. {
                    return;
                }
            } else {
                let t = q / p;
                if p < 0. {
                    lo = lo.max(t)
                } else {
                    hi = hi.min(t)
                }
            }
        }
        if hi < lo {
            return;
        }
        let (x0, y0) = (x + lo * dx, y + lo * dy);
        let (x1, y1) = (x + hi * dx, y + hi * dy);
        let steps = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as usize)
            .clamp(1, MAX_SURFACE_PIXELS_FOR_LINE);
        for i in 0..=steps {
            let f = i as f64 / steps as f64;
            self.blend(
                (x0 + (x1 - x0) * f).round() as i32,
                (y0 + (y1 - y0) * f).round() as i32,
                c,
                1.,
                v,
            )
        }
    }
    pub fn outline(&mut self, r: Rect, c: Color, clip: Rect) {
        if r.width == 0 || r.height == 0 {
            return;
        }
        let x = r.x + r.width as i32 - 1;
        let y = r.y + r.height as i32 - 1;
        for (a, b) in [
            ((r.x, r.y), (x, r.y)),
            ((x, r.y), (x, y)),
            ((x, y), (r.x, y)),
            ((r.x, y), (r.x, r.y)),
        ] {
            self.line(a, b, c, clip)
        }
    }
    pub fn digest(&self) -> u64 {
        self.pixels.iter().fold(0xcbf29ce484222325u64, |h, p| {
            (h ^ u64::from(*p)).wrapping_mul(0x100000001b3)
        })
    }
    pub fn write_ppm(&self, path: &Path) -> io::Result<()> {
        let mut out = BufWriter::new(fs::File::create(path)?);
        writeln!(out, "P6\n{} {}\n255", self.size.width, self.size.height)?;
        let mut row = vec![0u8; self.size.width as usize * 3];
        for pixels in self.pixels.chunks_exact(self.size.width as usize) {
            for (p, r) in pixels.iter().zip(row.as_chunks_mut::<3>().0) {
                r[0] = (p >> 16) as u8;
                r[1] = (p >> 8) as u8;
                r[2] = *p as u8;
            }
            out.write_all(&row)?;
        }
        out.flush()
    }
}
const MAX_SURFACE_PIXELS_FOR_LINE: usize = 8192;
pub struct RasterFont {
    font: FontArc,
    page_face: Rc<RasterFace>,
    source: PathBuf,
}
impl RasterFont {
    /// Only trusted host-selected installed system fonts. No page-controlled font
    /// URLs, no copied font in repository or installer.
    pub fn load_system() -> io::Result<Self> {
        let mut candidates = Vec::new();
        if let Some(p) = std::env::var_os("SPACE_BROWSER_FONT") {
            candidates.push(PathBuf::from(p));
        }
        #[cfg(target_os = "windows")]
        {
            let win = std::env::var_os("WINDIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            candidates.extend(
                ["segoeui.ttf", "arial.ttf", "tahoma.ttf"].map(|f| win.join("Fonts").join(f)),
            );
        }
        #[cfg(target_os = "macos")]
        candidates.extend(
            [
                "/System/Library/Fonts/Supplemental/Arial.ttf",
                "/System/Library/Fonts/Supplemental/Verdana.ttf",
            ]
            .map(PathBuf::from),
        );
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        candidates.extend(
            [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
            ]
            .map(PathBuf::from),
        );
        for source in candidates {
            let limits = ShapingLimits::default();
            if fs::metadata(&source)
                .is_ok_and(|m| m.is_file() && m.len() <= limits.font_bytes as u64)
                && let Ok(bytes) = fs::read(&source)
                && let Ok(face) = RasterFace::new(bytes, limits)
            {
                let font = face.outlines().clone();
                return Ok(Self {
                    font,
                    source,
                    page_face: Rc::new(face),
                });
            }
        }
        Err(io::Error::other(
            "No supported installed system font. Set SPACE_BROWSER_FONT to a trusted local TTF/OTF.",
        ))
    }
    pub fn source(&self) -> &Path {
        &self.source
    }
    pub fn measure(&self, text: &str, size: f32) -> f32 {
        let f = self.font.as_scaled(PxScale::from(size));
        let mut previous = None;
        let mut total = 0.;
        for c in text.chars().take(4096) {
            let id = f.glyph_id(c);
            if let Some(p) = previous {
                total += f.kern(p, id)
            }
            total += f.h_advance(id);
            previous = Some(id)
        }
        total.max(0.)
    }
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        baseline: f32,
        size: f32,
        fit: Option<f32>,
        color: Color,
        clip: Rect,
        budget: &mut usize,
    ) {
        if *budget == 0 || size <= 0. || !size.is_finite() || clip.width == 0 || clip.height == 0 {
            return;
        }
        let natural = self.measure(text, size);
        let factor = fit
            .filter(|w| *w > 0. && natural > 0.)
            .map(|w| (w / natural).clamp(0.25, 1.))
            .unwrap_or(1.);
        let scale = PxScale {
            x: size * factor,
            y: size,
        };
        let f = self.font.as_scaled(scale);
        let mut pen = x;
        let mut previous = None;
        for c in text.chars().take(4096) {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            let id = f.glyph_id(c);
            if let Some(p) = previous {
                pen += f.kern(p, id)
            }
            let glyph = id.with_scale_and_position(scale, point(pen, baseline));
            if let Some(outlined) = self.font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let x0 = bounds.min.x.floor() as i32;
                let y0 = bounds.min.y.floor() as i32;
                if bounds.max.x >= clip.x as f32
                    && bounds.min.x < (clip.x + clip.width as i32) as f32
                    && bounds.max.y >= clip.y as f32
                    && bounds.min.y < (clip.y + clip.height as i32) as f32
                {
                    outlined.draw(|dx, dy, coverage| {
                        canvas.blend(x0 + dx as i32, y0 + dy as i32, color, coverage, clip)
                    });
                }
            }
            pen += f.h_advance(id);
            previous = Some(id);
            if pen > (clip.x + clip.width as i32) as f32 + size * 2. {
                break;
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PaintStats {
    pub commands: usize,
    pub glyphs: usize,
}
pub struct Painter {
    font: RasterFont,
}
impl Painter {
    pub fn new(font: RasterFont) -> Self {
        Self { font }
    }
    pub fn system() -> io::Result<Self> {
        Ok(Self::new(RasterFont::load_system()?))
    }
    pub fn page_font(&self) -> Rc<RasterFace> {
        self.font.page_face.clone()
    }
    pub fn font_source(&self) -> &Path {
        self.font.source()
    }
    /// Developer fixture paint only: one exact device-pixel viewport, no
    /// chrome, network, images, gradients, or external script authority.
    pub fn paint_trusted_fixture(
        &self,
        list: &space_browser::layout::DisplayList,
        canvas: &mut Canvas,
    ) -> io::Result<PaintStats> {
        let viewport = list.viewport();
        if viewport.width != canvas.size().width || viewport.height != canvas.size().height {
            return Err(io::Error::other("fixture viewport mismatch"));
        }
        canvas.clear(Color::WHITE);
        let mut budget = RasterBudget {
            glyphs: MAX_GLYPHS,
            coverage_pixels: 64 * 1024 * 1024,
        };
        let mut commands = 0;
        for v in list.visible(space_browser::layout::Scroll::default()) {
            commands += 1;
            match v.command.kind {
                DrawKind::Fill(c) => canvas.fill(v.viewport_rect, c, v.clip),
                DrawKind::Text {
                    content,
                    color,
                    font_px,
                } => {
                    let text = list
                        .text(content)
                        .ok_or_else(|| io::Error::other("invalid fixture text"))?;
                    self.font
                        .page_face
                        .draw(
                            text,
                            font_px,
                            1.,
                            (v.viewport_rect.x as f32, v.viewport_rect.y as f32),
                            v.clip,
                            &mut budget,
                            |x, y, coverage| canvas.blend(x, y, color, coverage, v.clip),
                        )
                        .map_err(io::Error::other)?;
                }
                _ => return Err(io::Error::other("unsupported fixture draw command")),
            }
        }
        Ok(PaintStats {
            commands,
            glyphs: MAX_GLYPHS - budget.glyphs,
        })
    }
    pub fn paint(&self, shell: &BrowserShell, canvas: &mut Canvas) -> io::Result<PaintStats> {
        let g = shell.geometry();
        if canvas.size() != g.size {
            return Err(io::Error::other("canvas and viewport size mismatch"));
        }
        canvas.clear(Color::WHITE);
        let full = canvas.rect();
        let content = g.content_rect();
        let mut budget = MAX_GLYPHS;
        let mut raster_budget = RasterBudget {
            glyphs: MAX_GLYPHS,
            coverage_pixels: 64 * 1024 * 1024,
        };
        let mut commands = 0;
        let mut image_budget = crate::MAX_SURFACE_PIXELS * 2;
        let mut rounded_budget = MAX_ROUNDED_SAMPLES;
        // Paint exactly the real visible command sequence, preserving ordering,
        // source text and alpha. Geometry uses the same fixed-point DPI transform
        // as hit testing. No iteration over full world's pixels or hidden commands.
        for v in shell.display().visible(shell.scroll()) {
            commands += 1;
            let rect = g.content_pixels(v.viewport_rect);
            let Some(clip) = intersect(g.content_pixels(v.clip), content) else {
                continue;
            };
            match v.command.kind {
                DrawKind::Fill(c) => {
                    let painted =
                        shell
                            .display()
                            .rounded_background(v.command)
                            .is_some_and(|rounded| {
                                canvas.rounded_solid_background(
                                    rect,
                                    clip,
                                    rounded,
                                    &mut rounded_budget,
                                )
                            });
                    if !painted {
                        canvas.fill(rect, c, clip);
                    }
                }
                DrawKind::Text {
                    content: range,
                    color,
                    font_px,
                } => {
                    if let Some(text) = shell.display().text(range) {
                        if let Some(face) = shell.page_font() {
                            face.draw(
                                text,
                                font_px,
                                g.content_dpi.scale(),
                                (rect.x as f32, rect.y as f32),
                                clip,
                                &mut raster_budget,
                                |x, y, c| canvas.blend(x, y, color, c, clip),
                            )
                            .map_err(io::Error::other)?;
                            budget = raster_budget.glyphs;
                        } else {
                            let size = font_px as f32 * g.content_dpi.scale();
                            self.font.draw(
                                canvas,
                                text,
                                rect.x as f32,
                                rect.y as f32 + size,
                                size,
                                Some(rect.width as f32),
                                color,
                                clip,
                                &mut budget,
                            );
                        }
                    }
                }
                DrawKind::GradientText {
                    content: range,
                    font_px,
                    owner,
                } => {
                    if let (Some(text), Some(paint)) =
                        (shell.display().text(range), shell.display().gradient(owner))
                    {
                        let scroll = shell.display().clamp_scroll(shell.scroll());
                        let scale = f64::from(g.content_dpi.scale());
                        // Same native glyph coverage as the ordinary shaped
                        // text path; project each covered pixel into the
                        // proven owner's world-space gradient line.
                        let face = shell.page_font().unwrap_or(&self.font.page_face);
                        face.draw(
                            text,
                            font_px,
                            g.content_dpi.scale(),
                            (rect.x as f32, rect.y as f32),
                            clip,
                            &mut raster_budget,
                            |x, y, coverage| {
                                let px = (f64::from(x) + 0.5) / scale + f64::from(scroll.x);
                                let py = (f64::from(y - g.content_top) + 0.5) / scale
                                    + f64::from(scroll.y);
                                if let Some(color) = gradient_color_at(paint, px, py) {
                                    canvas.blend(x, y, color, coverage, clip);
                                }
                            },
                        )
                        .map_err(io::Error::other)?;
                        budget = raster_budget.glyphs;
                    }
                }
                DrawKind::ImagePlaceholder {
                    alt, fit, position, ..
                } => {
                    if let Some(image) = shell.image(v.command.node)
                        && canvas.raster_image(rect, clip, image, fit, position, &mut image_budget)
                    {
                        continue;
                    }
                    canvas.fill(rect, Color(225, 229, 235, 255), clip);
                    let c = Color(135, 149, 167, 255);
                    let x = rect.x + rect.width as i32 - 1;
                    let y = rect.y + rect.height as i32 - 1;
                    canvas.line((rect.x, rect.y), (x, y), c, clip);
                    canvas.line((x, rect.y), (rect.x, y), c, clip);
                    if let Some(text) = shell.display().text(alt) {
                        let color = Color(30, 40, 55, 255);
                        if let Some(face) = shell.page_font() {
                            face.draw(
                                text,
                                12,
                                g.content_dpi.scale(),
                                (rect.x as f32 + 3., rect.y as f32 + 2.),
                                clip,
                                &mut raster_budget,
                                |x, y, c| canvas.blend(x, y, color, c, clip),
                            )
                            .map_err(io::Error::other)?;
                            budget = raster_budget.glyphs;
                        } else {
                            let size = 12. * g.content_dpi.scale();
                            self.font.draw(
                                canvas,
                                text,
                                rect.x as f32 + 3.,
                                rect.y as f32 + size + 2.,
                                size,
                                None,
                                color,
                                clip,
                                &mut budget,
                            );
                        }
                    }
                }
            }
        }
        if let Some(hit) = shell.selected_hit {
            canvas.outline(
                g.content_pixels(hit.rect),
                Color(20, 155, 153, 255),
                content,
            )
        }
        self.paint_chrome(shell, canvas, full, &mut budget);
        Ok(PaintStats {
            commands,
            glyphs: MAX_GLYPHS - budget,
        })
    }
}

impl Painter {
    fn ellipsize(&self, text: &str, size: f32, max: f32) -> String {
        if max <= 0. {
            return String::new();
        }
        if self.font.measure(text, size) <= max {
            return text.to_owned();
        }
        let tail = "…";
        let mut out = String::new();
        for ch in text.chars() {
            out.push(ch);
            if self.font.measure(&format!("{out}{tail}"), size) > max {
                out.pop();
                break;
            }
        }
        if self.font.measure(tail, size) > max {
            return String::new();
        }
        out.push_str(tail);
        out
    }
    // The paint helper takes a geometry rectangle, text and explicit styling.
    #[allow(clippy::too_many_arguments)]
    fn label(
        &self,
        canvas: &mut Canvas,
        r: Rect,
        text: &str,
        size: f32,
        color: Color,
        center: bool,
        budget: &mut usize,
    ) {
        if r.width == 0 || r.height == 0 {
            return;
        }
        let text = self.ellipsize(text, size, r.width as f32);
        let width = self.font.measure(&text, size);
        let x = if center {
            r.x as f32 + (r.width as f32 - width) / 2.
        } else {
            r.x as f32
        };
        let baseline = r.y as f32 + (r.height as f32 + size) / 2. - 1.5;
        self.font
            .draw(canvas, &text, x, baseline, size, None, color, r, budget);
    }
    fn icon(canvas: &mut Canvas, r: Rect, d: Dpi, kind: ChromeTarget, color: Color) {
        let cx = r.x + r.width as i32 / 2;
        let cy = r.y + r.height as i32 / 2;
        let p = |x: i32, y: i32| (cx + d.px(x), cy + d.px(y));
        let mut line = |a: (i32, i32), b: (i32, i32)| {
            let pa = p(a.0, a.1);
            let pb = p(b.0, b.1);
            canvas.line(pa, pb, color, r);
            if d.scale() > 1.4 {
                canvas.line((pa.0, pa.1 + 1), (pb.0, pb.1 + 1), color, r);
            }
        };
        match kind {
            ChromeTarget::Back | ChromeTarget::Forward => {
                let sign = if kind == ChromeTarget::Forward { 1 } else { -1 };
                line((-sign * 7, 0), (sign * 7, 0));
                line((sign * 7, 0), (sign, -6));
                line((sign * 7, 0), (sign, 6));
            }
            ChromeTarget::Reload => {
                let mut last = None;
                for i in 0..=17 {
                    let a = (45. + i as f32 * 17.0).to_radians();
                    let q = ((a.cos() * 7.).round() as i32, (a.sin() * 7.).round() as i32);
                    if let Some(v) = last {
                        line(v, q);
                    }
                    last = Some(q);
                }
                line((7, -3), (7, -8));
                line((7, -3), (2, -3));
            }
            ChromeTarget::Home => {
                line((-8, -1), (0, -8));
                line((0, -8), (8, -1));
                line((-6, -3), (-6, 7));
                line((6, -3), (6, 7));
                line((-6, 7), (-2, 7));
                line((2, 7), (6, 7));
                line((-2, 7), (-2, 2));
                line((2, 7), (2, 2));
                line((-2, 2), (2, 2));
            }
            ChromeTarget::NewTab => {
                line((-6, 0), (6, 0));
                line((0, -6), (0, 6));
            }
            ChromeTarget::CloseTab(_) => {
                line((-4, -4), (4, 4));
                line((-4, 4), (4, -4));
            }
            _ => {}
        }
    }
    fn paint_chrome(
        &self,
        shell: &BrowserShell,
        canvas: &mut Canvas,
        full: Rect,
        budget: &mut usize,
    ) {
        let g = shell.geometry();
        let cr = shell.chrome();
        let d = g.dpi;
        let size = 13. * d.scale();
        let hover = shell.hovered();
        let kb = shell.keyboard_focus();
        let rad = d.px(5);
        canvas.fill(cr.strip, STRIP, full);
        canvas.fill(cr.toolbar, TOOLBAR, full);
        for (i, t) in cr.tabs.iter().enumerate() {
            let active = i == shell.active_index();
            let tab_hover =
                matches!(hover,Some(ChromeTarget::Tab(n)|ChromeTarget::CloseTab(n)) if n==i);
            if active {
                canvas.rounded(t.body, rad + 2, TOOLBAR, full);
                // Square the lower corners so the active tab joins the toolbar.
                canvas.fill(
                    Rect {
                        x: t.body.x,
                        y: t.body.y + rad,
                        width: t.body.width,
                        height: t.body.height.saturating_sub(rad as u32),
                    },
                    TOOLBAR,
                    full,
                );
            } else if tab_hover {
                canvas.rounded(t.body, rad, HOVER, full);
            } else if i > 0 && i != shell.active_index() + 1 {
                let x = t.body.x - 2;
                canvas.line((x, d.px(5)), (x, d.px(19)), DIVIDER, cr.strip);
            }
            if kb == Some(ChromeTarget::Tab(i)) {
                canvas.outline(t.body, FOCUS, cr.strip)
            }
            // Original small orbit/favicon mark, not a copied browser logo.
            canvas.rounded(t.icon, d.px(5), ACCENT, full);
            let cx = t.icon.x + t.icon.width as i32 / 2;
            let cy = t.icon.y + t.icon.height as i32 / 2;
            canvas.line(
                (cx - d.px(4), cy + d.px(3)),
                (cx + d.px(4), cy - d.px(3)),
                WHITE,
                t.icon,
            );
            let dot = Rect {
                x: cx - d.px(1),
                y: cy - d.px(1),
                width: d.px(3).max(1) as u32,
                height: d.px(3).max(1) as u32,
            };
            canvas.rounded(dot, d.px(2), WHITE, t.icon);
            if let Some(title) = shell.tab_title(i) {
                self.label(
                    canvas,
                    t.label,
                    title,
                    size,
                    if active { INK } else { MUTED },
                    false,
                    budget,
                );
            }
            if let Some(close) = t.close {
                let target = ChromeTarget::CloseTab(i);
                if hover == Some(target) {
                    canvas.rounded(close, d.px(10), HOVER, full)
                }
                Self::icon(
                    canvas,
                    close,
                    d,
                    target,
                    if active || tab_hover { INK } else { MUTED },
                );
                if kb == Some(target) {
                    canvas.outline(close, FOCUS, cr.strip)
                }
            }
        }
        let plus = ChromeTarget::NewTab;
        if hover == Some(plus) && shell.target_enabled(plus) {
            canvas.rounded(cr.new_tab, d.px(14), HOVER, full)
        }
        Self::icon(
            canvas,
            cr.new_tab,
            d,
            plus,
            if shell.target_enabled(plus) {
                INK
            } else {
                DISABLED
            },
        );
        if kb == Some(plus) {
            canvas.outline(cr.new_tab, FOCUS, cr.strip)
        }
        for (r, target) in [
            (cr.back, ChromeTarget::Back),
            (cr.forward, ChromeTarget::Forward),
            (cr.reload, ChromeTarget::Reload),
            (cr.home, ChromeTarget::Home),
        ] {
            let enabled = shell.target_enabled(target);
            if enabled && hover == Some(target) {
                canvas.rounded(r, d.px(16), OMNIBOX, full)
            }
            Self::icon(canvas, r, d, target, if enabled { INK } else { DISABLED });
            if enabled && kb == Some(target) {
                canvas.outline(r, FOCUS, cr.toolbar)
            }
        }
        // Real editable rounded omnibox; local fixture marker, never a TLS lock.
        let ar = cr.address;
        let focused = shell.address.focused;
        if focused {
            canvas.rounded(ar, d.px(14), FOCUS, full);
            let border = d.px(2).max(1);
            canvas.rounded(
                Rect {
                    x: ar.x + border,
                    y: ar.y + border,
                    width: ar.width.saturating_sub((2 * border) as u32),
                    height: ar.height.saturating_sub((2 * border) as u32),
                },
                d.px(12),
                WHITE,
                full,
            );
        } else {
            canvas.rounded(ar, d.px(14), OMNIBOX, full);
        }
        // Small document outline on the left (not an invented security icon).
        let ix = ar.x + d.px(16);
        let iy = ar.y + ar.height as i32 / 2;
        let ir = Rect {
            x: ix - d.px(5),
            y: iy - d.px(7),
            width: d.px(10) as u32,
            height: d.px(14) as u32,
        };
        canvas.outline(ir, MUTED, ar);
        canvas.line(
            (ix - d.px(2), iy - d.px(2)),
            (ix + d.px(2), iy - d.px(2)),
            MUTED,
            ar,
        );
        canvas.line(
            (ix - d.px(2), iy + d.px(2)),
            (ix + d.px(2), iy + d.px(2)),
            MUTED,
            ar,
        );
        let pad = d.px(10);
        let leading = d.px(32);
        let text_r = Rect {
            x: ar.x + leading,
            y: ar.y + 1,
            width: ar.width.saturating_sub((leading + pad) as u32),
            height: ar.height.saturating_sub(2),
        };
        let address_size = 14. * d.scale();
        let prefix = self.font.measure(
            &shell.address.draft[..shell.address.cursor.min(shell.address.draft.len())],
            address_size,
        );
        let offset = (prefix - text_r.width as f32 + 4.).max(0.);
        let baseline = text_r.y as f32 + (text_r.height as f32 + address_size) / 2. - 1.5;
        if shell.address.selected_all {
            let selected_width =
                self.font.measure(&shell.address.draft, address_size).ceil() as u32;
            canvas.fill(
                Rect {
                    x: text_r.x,
                    y: text_r.y + d.px(4),
                    width: selected_width.min(text_r.width),
                    height: text_r.height.saturating_sub(d.px(8) as u32),
                },
                Color(191, 216, 248, 255),
                text_r,
            );
        }
        let text = if shell.address.draft.is_empty() {
            "Enter local or HTTP(S) address"
        } else {
            &shell.address.draft
        };
        let color = if shell.address.draft.is_empty() {
            MUTED
        } else {
            INK
        };
        self.font.draw(
            canvas,
            text,
            text_r.x as f32 - offset,
            baseline,
            address_size,
            None,
            color,
            text_r,
            budget,
        );
        if focused && !shell.address.selected_all {
            let x = (text_r.x as f32 - offset + prefix).round() as i32;
            canvas.line(
                (x, text_r.y + d.px(5)),
                (x, text_r.y + text_r.height as i32 - d.px(5)),
                INK,
                text_r,
            );
        }
        if let Some(b) = cr.badge {
            canvas.rounded(b, d.px(14), Color(230, 241, 243, 255), full);
            self.label(
                canvas,
                b,
                shell.chrome_badge(),
                12. * d.scale(),
                ACCENT,
                true,
                budget,
            );
        }
        canvas.fill(
            Rect {
                x: 0,
                y: g.content_top - 1,
                width: g.size.width,
                height: 1,
            },
            DIVIDER,
            full,
        );
        // Quiet light status strip; page geometry and debug counters belong in
        // the smoke log, not the primary visual hierarchy.
        let sr = Rect {
            x: 0,
            y: g.content_bottom,
            width: g.size.width,
            height: g.size.height - g.content_bottom as u32,
        };
        canvas.fill(sr, Color(247, 249, 251, 255), full);
        canvas.fill(
            Rect {
                x: 0,
                y: g.content_bottom,
                width: g.size.width,
                height: 1,
            },
            DIVIDER,
            sr,
        );
        let ss = 11. * d.scale();
        let pad = d.px(10);
        let right = format!("{}%   |   {}", g.zoom_percent, shell.chrome_badge());
        let right_w = self.font.measure(&right, ss).ceil() as u32 + d.px(20) as u32;
        let left = Rect {
            x: pad,
            y: sr.y,
            width: sr.width.saturating_sub(right_w + pad as u32),
            height: sr.height,
        };
        self.label(canvas, left, &shell.status, ss, MUTED, false, budget);
        let right_r = Rect {
            x: (sr.width - right_w.min(sr.width)) as i32,
            y: sr.y,
            width: right_w.min(sr.width),
            height: sr.height,
        };
        self.label(canvas, right_r, &right, ss, MUTED, true, budget);
    }
}

#[cfg(test)]
mod shaped_native_tests {
    use super::*;
    use crate::PageId;
    use space_browser::layout::TextMeasure;

    #[test]
    fn actual_rounded_solid_pixels_match_reference_clip_and_budget() {
        use space_browser::rounded_geometry::Radii;
        let mut canvas = Canvas::new(SurfaceSize {
            width: 400,
            height: 200,
        })
        .unwrap();
        let css = Rect {
            x: 10,
            y: 10,
            width: 10,
            height: 10,
        };
        let owner = space_browser::html::NodeId::from_index(1).unwrap();
        let shape = Radii::parse("5px").unwrap().resolve(10, 10).unwrap();
        for (physical, radius) in [(10, "5px"), (20, "10px")] {
            let rect = Rect {
                width: physical,
                height: physical,
                ..css
            };
            let reference = Radii::parse(radius)
                .unwrap()
                .resolve(physical, physical)
                .unwrap();
            for alpha in [255u8, 128] {
                canvas.clear(Color::WHITE);
                let rounded = RoundedBackground {
                    owner,
                    rect: css,
                    color: Color(255, 0, 0, alpha),
                    shape,
                };
                let mut budget = MAX_ROUNDED_SAMPLES;
                assert!(canvas.rounded_solid_background(rect, rect, &rounded, &mut budget));
                // All pixels are checked, not just corner/center landmarks.
                // Integer alpha rounding is the existing Canvas blend policy.
                for y in 0..physical {
                    for x in 0..physical {
                        let count = reference.coverage_4x4(x, y);
                        let a = (u32::from(alpha) * u32::from(count) + 8) / 16;
                        let under = 255 - a;
                        assert_eq!(
                            canvas.pixel(10 + x, 10 + y),
                            Some(0xff0000 | (under << 8) | under),
                        );
                    }
                }
                assert_eq!(
                    MAX_ROUNDED_SAMPLES - budget,
                    u64::from(physical) * u64::from(physical) * 16
                );
            }
        }
        let rounded = RoundedBackground {
            owner,
            rect: css,
            color: Color(255, 0, 0, 255),
            shape,
        };
        canvas.clear(Color::WHITE);
        let mut budget = 1599;
        assert!(!canvas.rounded_solid_background(css, css, &rounded, &mut budget));
        assert_eq!(budget, 1599);
        assert!(canvas.pixels().iter().all(|&pixel| pixel == 0xffffff));
        let clip = Rect {
            x: 11,
            y: 11,
            width: 2,
            height: 2,
        };
        let mut budget = 64;
        assert!(canvas.rounded_solid_background(css, clip, &rounded, &mut budget));
        assert_eq!(budget, 0);
        assert_eq!(canvas.pixel(11, 11), Some(0xff6060));
        assert_eq!(canvas.pixel(10, 11), Some(0xffffff));
        assert_eq!(canvas.pixel(13, 11), Some(0xffffff));
        assert_eq!(canvas.pixel(11, 13), Some(0xffffff));
    }

    #[test]
    fn actual_rounded_asymmetric_fractional_clipped_pixels_match_reference() {
        use space_browser::rounded_geometry::Radii;
        let mut canvas = Canvas::new(SurfaceSize {
            width: 400,
            height: 200,
        })
        .unwrap();
        let css = Rect {
            x: 0,
            y: 0,
            width: 20,
            height: 12,
        };
        let rect = Rect {
            x: -4,
            y: 9,
            width: 29,
            height: 17,
        };
        let clip = Rect {
            x: 2,
            y: 11,
            width: 21,
            height: 14,
        };
        let shape = Radii::parse("80% 10% 70% 5%")
            .unwrap()
            .resolve(20, 12)
            .unwrap();
        let rounded = RoundedBackground {
            owner: space_browser::html::NodeId::from_index(1).unwrap(),
            rect: css,
            color: Color(255, 0, 0, 128),
            shape,
        };
        canvas.clear(Color::WHITE);
        // Visible top-left candidate is 18×12, bottom-right 19×11.
        // Their diagonal bounding boxes overlap; charge both conservatively,
        // but each underlying visible pixel must blend only once.
        let charge = (18 * 12 + 19 * 11) * 16;
        let mut budget = charge - 1;
        assert!(!canvas.rounded_solid_background(rect, clip, &rounded, &mut budget));
        assert_eq!(budget, charge - 1);
        assert!(canvas.pixels().iter().all(|&pixel| pixel == 0xffffff));
        let mut budget = charge;
        assert!(canvas.rounded_solid_background(rect, clip, &rounded, &mut budget));
        assert_eq!(budget, 0);
        let mut counts = [0; 17];
        for y in 0..canvas.size().height {
            for x in 0..canvas.size().width {
                let mut expected = 0xffffff;
                if (2..23).contains(&x) && (11..25).contains(&y) {
                    // Exhaustive unsplit reference, including overlapping
                    // corner boxes, fractional unequal axes and clip offset.
                    let mut count = 0usize;
                    for dy in [32, 96, 160, 224] {
                        for dx in [32, 96, 160, 224] {
                            let sx = ((x + 4) * 256 + dx) * 20 / 29;
                            let sy = ((y - 9) * 256 + dy) * 12 / 17;
                            count += usize::from(shape.contains_subpixel(sx, sy));
                        }
                    }
                    counts[count] += 1;
                    let under = 255 - (128 * count as u32 + 8) / 16;
                    expected = 0xff0000 | (under << 8) | under;
                }
                assert_eq!(canvas.pixel(x, y), Some(expected), "pixel {x},{y}");
            }
        }
        assert_eq!(counts[0], 21);
        assert_eq!(counts[16], 257);
        assert_eq!(counts[1..16].iter().sum::<usize>(), 16);
    }

    #[test]
    fn actual_native_raster_fit_preserves_clip_background_and_fill_sampling() {
        let image = space_browser_raster::decode(
            space_browser_raster::Format::Png,
            include_bytes!("../../raster/fixtures/rgba.png"),
            space_browser_raster::Limits::default(),
        )
        .unwrap();
        assert_eq!((image.width(), image.height()), (2, 2));
        let mut canvas = Canvas::new(SurfaceSize {
            width: 400,
            height: 200,
        })
        .unwrap();
        let rect = Rect {
            x: 10,
            y: 10,
            width: 8,
            height: 4,
        };
        let background = Color(17, 34, 51, 255);
        let bg = rgb(background);
        let mut budget = 32;
        canvas.clear(background);
        assert!(canvas.raster_image(
            rect,
            rect,
            &image,
            Fit::Contain,
            Position::default(),
            &mut budget,
        ));
        assert_eq!(budget, 0);
        // 4x4 centered image; the 2px letterboxes stay untouched.
        assert_eq!(canvas.pixel(11, 10), Some(bg));
        assert_eq!(canvas.pixel(12, 10), Some(0xff0000));
        assert_eq!(canvas.pixel(15, 13), Some(0xffffff));
        assert_eq!(canvas.pixel(16, 13), Some(bg));

        let top = Position::parse("top left").unwrap();
        let bottom = Position::parse("bottom left").unwrap();
        for (position, expected) in [(top, 0xff0000), (bottom, bg)] {
            canvas.clear(background);
            let mut budget = 32;
            assert!(canvas.raster_image(rect, rect, &image, Fit::Cover, position, &mut budget));
            assert_eq!(budget, 0);
            assert_eq!(canvas.pixel(10, 10), Some(expected));
            assert_eq!(canvas.pixel(10, 13), Some(expected));
            assert_eq!(canvas.pixel(9, 10), Some(bg));
        }
        let clip = Rect {
            x: 13,
            y: 11,
            width: 2,
            height: 2,
        };
        canvas.clear(background);
        let mut budget = 4;
        assert!(canvas.raster_image(rect, clip, &image, Fit::Cover, top, &mut budget));
        assert_eq!(budget, 0);
        assert_eq!(canvas.pixel(13, 11), Some(0xff0000));
        assert_eq!(canvas.pixel(12, 11), Some(bg));
        assert_eq!(canvas.pixel(13, 10), Some(bg));
        assert_eq!(canvas.pixel(15, 11), Some(bg));

        canvas.clear(background);
        let mut budget = 31;
        assert!(!canvas.raster_image(rect, rect, &image, Fit::Contain, top, &mut budget));
        assert_eq!(budget, 31);
        assert_eq!(canvas.pixel(12, 10), Some(bg));

        let mut budget = 32;
        assert!(canvas.raster_image(rect, rect, &image, Fit::Fill, bottom, &mut budget));
        assert_eq!(budget, 0);
        // Compare every pixel against the legacy integer source coordinate,
        // including actual decoded transparent and partially opaque pixels.
        for y in 0..4 {
            for x in 0..8 {
                let at = ((y * 2 / 4) * image.stride_bytes() as u32 + (x * 2 / 8) * 4) as usize;
                let [r, g, b, a] = image.rgba()[at..at + 4].try_into().unwrap();
                let a = u32::from(a);
                let mix = |c: u8, under: u8| {
                    (u32::from(c) * a + u32::from(under) * (255 - a) + 127) / 255
                };
                let expected = mix(r, 17) << 16 | mix(g, 34) << 8 | mix(b, 51);
                assert_eq!(canvas.pixel(10 + x, 10 + y), Some(expected));
            }
        }
    }


    // Exact previous per-pixel source-coordinate path, retained only as a
    // differential oracle for the optimized separable X sampling.
    fn legacy_raster_reference(
        canvas: &mut Canvas,
        rect: Rect,
        clip: Rect,
        image: &space_browser_raster::Image,
        fit: Fit,
        position: Position,
        budget: &mut u64,
    ) -> bool {
        let Some(clip) = intersect(rect, clip).and_then(|r| intersect(r, canvas.rect())) else {
            return true;
        };
        if rect.width == 0 || rect.height == 0 || image.width() == 0 || image.height() == 0 {
            return false;
        }
        let cost = u64::from(clip.width) * u64::from(clip.height);
        if cost > *budget {
            return false;
        }
        *budget -= cost;
        // The entire original visible box is still charged. A contain
        // letterbox is transparent to the already painted background.
        // Preserve the established integer Fill path exactly.
        let mapping = if fit == Fit::Fill {
            None
        } else {
            match image_fit::map(image.width(), image.height(), rect, clip, fit, position) {
                Ok(Some(mapping)) => Some(mapping),
                Ok(None) => return true,
                Err(_) => return false,
            }
        };
        let src = image.rgba();
        let stride = image.stride_bytes();
        for y in clip.y..clip.y + clip.height as i32 {
            let sy = if let Some(m) = mapping {
                let Some(sy) = fitted_sample(
                    y,
                    m.destination.top,
                    m.destination.bottom,
                    m.source.top,
                    m.source.bottom,
                    image.height(),
                ) else {
                    continue;
                };
                sy
            } else {
                ((i64::from(y) - i64::from(rect.y)) as u64 * u64::from(image.height())
                    / u64::from(rect.height)) as usize
            };
            for x in clip.x..clip.x + clip.width as i32 {
                let sx = if let Some(m) = mapping {
                    let Some(sx) = fitted_sample(
                        x,
                        m.destination.left,
                        m.destination.right,
                        m.source.left,
                        m.source.right,
                        image.width(),
                    ) else {
                        continue;
                    };
                    sx
                } else {
                    ((i64::from(x) - i64::from(rect.x)) as u64 * u64::from(image.width())
                        / u64::from(rect.width)) as usize
                };
                let at = sy * stride + sx * 4;
                let c = Color(src[at], src[at + 1], src[at + 2], src[at + 3]);
                canvas.blend(x, y, c, 1., clip)
            }
        }
        true
    }

    #[test]
    fn actual_native_cached_x_samples_match_legacy_pixels_across_clips() {
        let image = space_browser_raster::decode(
            space_browser_raster::Format::Png,
            include_bytes!("../../raster/fixtures/rgba.png"),
            space_browser_raster::Limits::default(),
        )
        .unwrap();
        let size = SurfaceSize {
            width: 400,
            height: 200,
        };
        let mut optimized = Canvas::new(size).unwrap();
        let mut reference = Canvas::new(size).unwrap();
        let background = Color(17, 34, 51, 255);
        let full = optimized.rect();
        let cases = [
            (
                Rect {
                    x: -3,
                    y: 4,
                    width: 13,
                    height: 7,
                },
                Rect {
                    x: 1,
                    y: 6,
                    width: 9,
                    height: 5,
                },
            ),
            (
                Rect {
                    x: 7,
                    y: -4,
                    width: 9,
                    height: 15,
                },
                Rect {
                    x: 5,
                    y: 0,
                    width: 10,
                    height: 9,
                },
            ),
            (
                Rect {
                    x: 398,
                    y: 198,
                    width: 10,
                    height: 8,
                },
                full,
            ),
            (
                Rect {
                    x: 12,
                    y: 13,
                    width: 11,
                    height: 1,
                },
                full,
            ),
            (
                Rect {
                    x: 20,
                    y: 20,
                    width: 13,
                    height: 8,
                },
                Rect {
                    x: 100,
                    y: 100,
                    width: 2,
                    height: 2,
                },
            ),
        ];
        for fit in [Fit::Fill, Fit::Contain, Fit::Cover] {
            for position in [
                Position::default(),
                Position::parse("27.5% 68.25%").unwrap(),
                Position::parse("bottom right").unwrap(),
            ] {
                for (rect, clip) in cases {
                    let cost = intersect(rect, clip)
                        .and_then(|r| intersect(r, full))
                        .map_or(0, |r| u64::from(r.width) * u64::from(r.height));
                    for allowed in [cost.saturating_sub(1), cost] {
                        optimized.clear(background);
                        reference.clear(background);
                        let mut actual_budget = allowed;
                        let mut expected_budget = allowed;
                        assert_eq!(
                            optimized.raster_image(
                                rect,
                                clip,
                                &image,
                                fit,
                                position,
                                &mut actual_budget
                            ),
                            legacy_raster_reference(
                                &mut reference,
                                rect,
                                clip,
                                &image,
                                fit,
                                position,
                                &mut expected_budget
                            ),
                        );
                        assert_eq!(actual_budget, expected_budget);
                        assert_eq!(
                            optimized.pixels(),
                            reference.pixels(),
                            "{fit:?} {position:?} {rect:?} {clip:?}"
                        );
                    }
                }
            }
        }
        // The scratch is genuinely populated once per visible X, not each Y.
        // Repeated smaller images reuse owned capacity, a single-row clip
        // needs no cache, and none of these paths changes the pixel budget.
        let rect = Rect {
            x: 0,
            y: 0,
            width: 31,
            height: 11,
        };
        let mut budget = 341;
        assert!(optimized.raster_image(
            rect,
            full,
            &image,
            Fit::Fill,
            Position::default(),
            &mut budget
        ));
        assert_eq!(budget, 0);
        assert_eq!(optimized.image_x_samples.len(), 31);
        let capacity = optimized.image_x_samples.capacity();
        let rect = Rect { width: 7, ..rect };
        let mut budget = 77;
        assert!(optimized.raster_image(
            rect,
            full,
            &image,
            Fit::Fill,
            Position::default(),
            &mut budget
        ));
        assert_eq!(budget, 0);
        assert_eq!(optimized.image_x_samples.len(), 7);
        assert_eq!(optimized.image_x_samples.capacity(), capacity);
        let rect = Rect { height: 1, ..rect };
        let mut budget = 7;
        assert!(optimized.raster_image(
            rect,
            full,
            &image,
            Fit::Fill,
            Position::default(),
            &mut budget
        ));
        assert_eq!(budget, 0);
        assert!(optimized.image_x_samples.is_empty());
    }

    #[test]
    fn actual_native_gradient_glyph_mask_contains_distinct_ramp_colors_only_on_glyphs() {
        let painter = Painter::system().expect("trusted installed system font");
        let face = painter.page_font();
        let size = SurfaceSize {
            width: 400,
            height: 200,
        };
        let mut canvas = Canvas::new(size).unwrap();
        canvas.clear(Color::WHITE);
        let clip = canvas.rect();
        let ramp =
            space_browser::css::gradient::parse("linear-gradient(90deg,#ff0000 0%,#0000ff 100%)")
                .unwrap();
        let text = "Gradient";
        let font = 32;
        let width = face.width(text, font).unwrap();
        let owner = space_browser::html::NodeId::from_index(1).unwrap();
        let gradient = space_browser::layout::GradientPaint {
            owner,
            ramp,
            line: ramp.line(10., 10., f64::from(width), 40.).unwrap(),
        };
        let mut budget = RasterBudget {
            glyphs: 100,
            coverage_pixels: 1_000_000,
        };
        face.draw(
            text,
            font,
            1.0,
            (10.0, 10.0),
            clip,
            &mut budget,
            |x, y, coverage| {
                if let Some(color) =
                    gradient_color_at(&gradient, f64::from(x) + 0.5, f64::from(y) + 0.5)
                {
                    canvas.blend(x, y, color, coverage, clip)
                }
            },
        )
        .unwrap();
        let mut red = false;
        let mut blue = false;
        let mut white = false;
        for y in 10..50 {
            for x in 10..10 + width {
                let p = canvas.pixel(x, y).unwrap();
                let r = (p >> 16) & 255;
                let b = p & 255;
                red |= r > b + 20;
                blue |= b > r + 20;
                white |= p == 0xffffff;
            }
        }
        assert!(
            red && blue && white,
            "actual glyph ramp must show both colors with unpainted background"
        );
        assert!(budget.glyphs < 100);
    }
    #[test]
    fn actual_native_tabs_share_measured_page_font_and_paint_real_masks() {
        let painter = Painter::system().expect("trusted installed system font");
        let face = painter.page_font();
        let size = SurfaceSize {
            width: 1180,
            height: 760,
        };
        let mut shell = BrowserShell::with_font(size, Dpi::from_scale(1.), face.clone()).unwrap();
        assert_eq!(shell.geometry().content_top, 56);
        let mut canvas = Canvas::new(size).unwrap();
        for page in [PageId::Home, PageId::Guide, PageId::Layout] {
            if page != PageId::Home {
                assert!(shell.open_tab(page).unwrap());
            }
            assert!(Rc::ptr_eq(shell.page_font().unwrap(), &face));
            let out = shell.display();
            let mut text_count = 0;
            for command in out.commands() {
                if let DrawKind::Text {
                    content, font_px, ..
                } = command.kind
                {
                    let text = out.text(content).unwrap();
                    assert_eq!(command.rect.width, face.width(text, font_px).unwrap());
                    text_count += 1;
                }
            }
            assert!(text_count > 0);
            let before = face.cache_stats();
            let stats = painter.paint(&shell, &mut canvas).unwrap();
            assert!(stats.commands > 0 && stats.glyphs > 0);
            assert!(canvas.pixels().iter().any(|&p| p != 0xffffff));
            let after = face.cache_stats();
            assert!(after.hits > before.hits || after.misses > before.misses);
        }
        assert!(
            shell
                .tabs()
                .iter()
                .all(|t| Rc::ptr_eq(t.page_font().unwrap(), &face))
        );
        let old = shell.display().viewport();
        shell
            .resize(
                SurfaceSize {
                    width: 900,
                    height: 700,
                },
                Dpi::from_scale(1.),
            )
            .unwrap();
        assert_ne!(shell.display().viewport(), old);
        assert!(Rc::ptr_eq(shell.page_font().unwrap(), &face));
        let mut resized = Canvas::new(shell.geometry().size).unwrap();
        assert!(painter.paint(&shell, &mut resized).unwrap().glyphs > 0);
    }
}
