//! CPU painting of the actual layout display list and native browser chrome.
//! No screenshots, external image/font URLs, GPU dependency or page execution.
use crate::{Shell, SurfaceSize, contains};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use space_browser::layout::{Color, DrawKind, Rect};
use std::{
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};
const BG: Color = Color(17, 30, 47, 255);
const BAR: Color = Color(24, 43, 65, 255);
const ACTIVE: Color = Color(48, 76, 105, 255);
const MUTED: Color = Color(150, 175, 196, 255);
const WHITE: Color = Color(249, 251, 253, 255);
const ACCENT: Color = Color(55, 207, 194, 255);
const MAX_GLYPHS: usize = 80_000;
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
pub struct Canvas {
    size: SurfaceSize,
    pixels: Vec<u32>,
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
        Ok(Self { size, pixels })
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
            if fs::metadata(&source).is_ok_and(|m| m.is_file() && m.len() <= 32 * 1024 * 1024)
                && let Ok(bytes) = fs::read(&source)
                && let Ok(font) = FontArc::try_from_vec(bytes)
            {
                return Ok(Self { font, source });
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
    pub fn font_source(&self) -> &Path {
        self.font.source()
    }
    pub fn paint(&self, shell: &Shell, canvas: &mut Canvas) -> io::Result<PaintStats> {
        let g = shell.geometry();
        if canvas.size() != g.size {
            return Err(io::Error::other("canvas and viewport size mismatch"));
        }
        canvas.clear(Color::WHITE);
        let full = canvas.rect();
        let content = g.content_rect();
        let mut budget = MAX_GLYPHS;
        let mut commands = 0;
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
                DrawKind::Fill(c) => canvas.fill(rect, c, clip),
                DrawKind::Text {
                    content: range,
                    color,
                    font_px,
                } => {
                    if let Some(text) = shell.display().text(range) {
                        let size = font_px as f32 * g.dpi.scale();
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
                DrawKind::ImagePlaceholder { alt } => {
                    canvas.fill(rect, Color(225, 229, 235, 255), clip);
                    let c = Color(135, 149, 167, 255);
                    let x = rect.x + rect.width as i32 - 1;
                    let y = rect.y + rect.height as i32 - 1;
                    canvas.line((rect.x, rect.y), (x, y), c, clip);
                    canvas.line((x, rect.y), (rect.x, y), c, clip);
                    if let Some(text) = shell.display().text(alt) {
                        let size = 12. * g.dpi.scale();
                        self.font.draw(
                            canvas,
                            text,
                            rect.x as f32 + 3.,
                            rect.y as f32 + size + 2.,
                            size,
                            None,
                            Color(30, 40, 55, 255),
                            clip,
                            &mut budget,
                        );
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
        // Fixed native chrome, independently drawn after the clipped document.
        canvas.fill(
            Rect {
                x: 0,
                y: 0,
                width: g.size.width,
                height: g.content_top as u32,
            },
            BAR,
            full,
        );
        canvas.fill(
            Rect {
                x: 0,
                y: g.content_top - 1,
                width: g.size.width,
                height: 1,
            },
            Color(57, 85, 109, 255),
            full,
        );
        let chrome = g.chrome();
        let rad = g.dpi.px(8);
        let button = |canvas: &mut Canvas, r: Rect, enabled: bool| {
            canvas.rounded(r, rad, if enabled { ACTIVE } else { BG }, full)
        };
        button(canvas, chrome.back, shell.can_back());
        button(canvas, chrome.forward, shell.can_forward());
        let arrow = |canvas: &mut Canvas, r: Rect, forward: bool, enabled: bool| {
            let cx = r.x + r.width as i32 / 2;
            let cy = r.y + r.height as i32 / 2;
            let d = g.dpi.px(7).max(4);
            let s = if forward { 1 } else { -1 };
            let c = if enabled { WHITE } else { MUTED };
            for dy in [0, 1] {
                canvas.line((cx - s * d, cy + dy), (cx + s * d, cy + dy), c, r);
                canvas.line(
                    (cx + s * d, cy + dy),
                    (cx + s * (d / 3), cy - d / 2 + dy),
                    c,
                    r,
                );
                canvas.line(
                    (cx + s * d, cy + dy),
                    (cx + s * (d / 3), cy + d / 2 + dy),
                    c,
                    r,
                );
            }
        };
        arrow(canvas, chrome.back, false, shell.can_back());
        arrow(canvas, chrome.forward, true, shell.can_forward());
        let size = 13. * g.dpi.scale();
        let label = |font: &RasterFont,
                     canvas: &mut Canvas,
                     r: Rect,
                     text: &str,
                     color: Color,
                     budget: &mut usize| {
            let w = font.measure(text, size);
            font.draw(
                canvas,
                text,
                r.x as f32 + (r.width as f32 - w) / 2.,
                r.y as f32 + (r.height as f32 + size) / 2. - 2.,
                size,
                None,
                color,
                r,
                budget,
            );
        };
        for (r, text) in [
            (Some(chrome.home), "Home"),
            (chrome.layout, "Layout"),
            (chrome.guide, "Guide"),
        ] {
            if let Some(r) = r {
                button(canvas, r, true);
                label(&self.font, canvas, r, text, WHITE, &mut budget);
            }
        }
        canvas.rounded(
            chrome.address,
            rad,
            if shell.address.focused {
                Color(250, 252, 254, 255)
            } else {
                Color(224, 234, 242, 255)
            },
            full,
        );
        if shell.address.focused {
            canvas.outline(chrome.address, ACCENT, full)
        }
        let pad = g.dpi.px(10);
        let ar = Rect {
            x: chrome.address.x + pad,
            y: chrome.address.y + 1,
            width: chrome.address.width.saturating_sub((pad * 2) as u32),
            height: chrome.address.height.saturating_sub(2),
        };
        let address_size = 15. * g.dpi.scale();
        let prefix = self.font.measure(
            &shell.address.draft[..shell.address.cursor.min(shell.address.draft.len())],
            address_size,
        );
        let offset = (prefix - ar.width as f32 + 4.).max(0.);
        let base = ar.y as f32 + (ar.height as f32 + address_size) / 2. - 2.;
        if shell.address.selected_all {
            canvas.fill(ar, Color(175, 223, 236, 255), ar)
        }
        self.font.draw(
            canvas,
            &shell.address.draft,
            ar.x as f32 - offset,
            base,
            address_size,
            None,
            Color(25, 45, 65, 255),
            ar,
            &mut budget,
        );
        if shell.address.focused && !shell.address.selected_all {
            let x = (ar.x as f32 - offset + prefix).round() as i32;
            canvas.line(
                (x, ar.y + g.dpi.px(8)),
                (x, ar.y + ar.height as i32 - g.dpi.px(8)),
                Color(25, 45, 65, 255),
                ar,
            )
        }
        if let Some(b) = chrome.badge {
            label(&self.font, canvas, b, "LOCAL PREVIEW", ACCENT, &mut budget)
        }
        // Status uses actual viewport and scroll measurements.
        let sr = Rect {
            x: 0,
            y: g.content_bottom,
            width: g.size.width,
            height: g.size.height - g.content_bottom as u32,
        };
        canvas.fill(sr, BG, full);
        canvas.fill(
            Rect {
                x: 0,
                y: g.content_bottom,
                width: g.size.width,
                height: 1,
            },
            Color(54, 80, 104, 255),
            sr,
        );
        let sz = 11. * g.dpi.scale();
        let detail = format!(
            "{}   |   {} x {} CSS px   y={}   |   {} paint commands",
            shell.status,
            g.viewport.width,
            g.viewport.height,
            shell.scroll().y,
            commands
        );
        self.font.draw(
            canvas,
            &detail,
            g.dpi.px(9) as f32,
            sr.y as f32 + (sr.height as f32 + sz) / 2. - 2.,
            sz,
            None,
            MUTED,
            sr,
            &mut budget,
        );
        Ok(PaintStats {
            commands,
            glyphs: MAX_GLYPHS - budget,
        })
    }
}
