//! Same explicitly approved face for measured layout and actual glyph outlines.
use crate::{CacheStats, Limits, ShapedParagraph, layout_adapter::LayoutMeasurer};
use ab_glyph::{Font, FontArc, GlyphId, PxScale, point};
use space_browser::layout::{Error as LayoutError, Rect, TextMeasure};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RasterError {
    Font,
    Shape,
    Geometry,
    Budget,
}
impl std::fmt::Display for RasterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "shaped raster: {self:?}")
    }
}
impl std::error::Error for RasterError {}

/// Same font bytes, face zero, loaded explicitly by the trusted host. The
/// bounded font-copy cost is deliberate: both engines own their font data.
pub struct RasterFace {
    measure: LayoutMeasurer,
    outlines: FontArc,
}
impl RasterFace {
    pub fn new(approved_font_bytes: Vec<u8>, limits: Limits) -> Result<Self, RasterError> {
        if approved_font_bytes.len() > crate::HARD_MAX_FONT_BYTES
            || approved_font_bytes.len() > limits.font_bytes
            || approved_font_bytes.capacity() > limits.font_bytes
        {
            return Err(RasterError::Font);
        }
        let outlines =
            FontArc::try_from_vec(approved_font_bytes.clone()).map_err(|_| RasterError::Font)?;
        let measure =
            LayoutMeasurer::new(approved_font_bytes, 0, limits).map_err(|_| RasterError::Font)?;
        Ok(Self { measure, outlines })
    }
    /// Same face for the existing host-only chrome fallback.
    pub fn outlines(&self) -> &FontArc {
        &self.outlines
    }
    pub fn shape(&self, text: &str, font_px: u32) -> Result<Arc<ShapedParagraph>, RasterError> {
        self.measure
            .shape(text, font_px)
            .map_err(|_| RasterError::Shape)
    }
    pub fn cache_stats(&self) -> CacheStats {
        self.measure.cache_stats()
    }
    /// Paint real shaped glyph outlines using CSS size and device scaling.
    /// No horizontal squeezing, no codepoint-to-glyph fallback. Coordinates
    /// are physical pixels; signed HarfRust y-up positions are inverted.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        text: &str,
        font_px: u32,
        scale: f32,
        origin: (f32, f32),
        clip: Rect,
        budget: &mut RasterBudget,
        mut pixel: impl FnMut(i32, i32, f32),
    ) -> Result<usize, RasterError> {
        if !scale.is_finite()
            || !(0.25..=8.0).contains(&scale)
            || !origin.0.is_finite()
            || !origin.1.is_finite()
            || origin.0.abs() > 32_000_000.0
            || origin.1.abs() > 32_000_000.0
            || clip.width > 16_384
            || clip.height > 16_384
        {
            return Err(RasterError::Geometry);
        }
        let right = clip
            .x
            .checked_add(clip.width as i32)
            .ok_or(RasterError::Geometry)?;
        let bottom = clip
            .y
            .checked_add(clip.height as i32)
            .ok_or(RasterError::Geometry)?;
        let p = self.shape(text, font_px)?;
        if p.glyphs.len() > budget.glyphs {
            return Err(RasterError::Budget);
        }
        budget.glyphs -= p.glyphs.len();
        // ab_glyph's PxScale is ascender-to-descender height, not em size.
        let upem = self.outlines.units_per_em().ok_or(RasterError::Font)?;
        let device_em = font_px as f32 * scale;
        let size = device_em * self.outlines.height_unscaled() / upem;
        if !size.is_finite() || !(0.0..=8192.0).contains(&size) {
            return Err(RasterError::Geometry);
        }
        let glyph_scale = PxScale::from(size);
        let unit = scale / 64.0;
        let mut pen_x = 0i64;
        let mut pen_y = 0i64;
        let baseline = origin.1 + p.metrics.ascent_64 as f32 * unit;
        for g in &p.glyphs {
            let id = GlyphId(u16::try_from(g.id).map_err(|_| RasterError::Font)?);
            let x = origin.0 + (pen_x + i64::from(g.px_64.x_offset)) as f32 * unit;
            let y = baseline - (pen_y + i64::from(g.px_64.y_offset)) as f32 * unit;
            pen_x += i64::from(g.px_64.x_advance);
            pen_y += i64::from(g.px_64.y_advance);
            let glyph = id.with_scale_and_position(glyph_scale, point(x, y));
            let Some(outlined) = self.outlines.outline_glyph(glyph) else {
                continue;
            };
            let b = outlined.px_bounds();
            if ![b.min.x, b.min.y, b.max.x, b.max.y]
                .iter()
                .all(|n| n.is_finite() && n.abs() <= 64_000_000.)
                || b.max.x < b.min.x
                || b.max.y < b.min.y
            {
                return Err(RasterError::Geometry);
            }
            let x0 = b.min.x.floor() as i32;
            let y0 = b.min.y.floor() as i32;
            let x1 = b.max.x.ceil() as i32;
            let y1 = b.max.y.ceil() as i32;
            if x1 <= clip.x || x0 >= right || y1 <= clip.y || y0 >= bottom {
                continue;
            }
            let w = x1.checked_sub(x0).ok_or(RasterError::Geometry)? as u64;
            let h = y1.checked_sub(y0).ok_or(RasterError::Geometry)? as u64;
            let pixels = w.checked_mul(h).ok_or(RasterError::Budget)?;
            if pixels > budget.coverage_pixels || pixels > 4_194_304 {
                return Err(RasterError::Budget);
            }
            budget.coverage_pixels -= pixels;
            outlined.draw(|dx, dy, coverage| {
                let x = x0.saturating_add(dx as i32);
                let y = y0.saturating_add(dy as i32);
                if x >= clip.x && x < right && y >= clip.y && y < bottom && coverage > 0. {
                    pixel(x, y, coverage);
                }
            });
        }
        Ok(p.glyphs.len())
    }
}
impl TextMeasure for RasterFace {
    fn width(&self, text: &str, font_px: u32) -> Result<u32, LayoutError> {
        self.measure.width(text, font_px)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RasterBudget {
    pub glyphs: usize,
    pub coverage_pixels: u64,
}
