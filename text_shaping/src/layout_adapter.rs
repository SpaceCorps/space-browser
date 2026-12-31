//! Same-font adapter for the dependency-free browser layout engine.
use crate::{CacheStats, Error, Limits, Options, ShapedParagraph, Shaper};
use space_browser::layout::{Error as LayoutError, TextMeasure};
use std::{cell::RefCell, sync::Arc};

/// UI-thread owned, explicit font face. Layout and paint share this instance and
/// its existing bounded LRU; the adapter does not independently cache text.
pub struct LayoutMeasurer {
    inner: RefCell<Shaper>,
}
impl LayoutMeasurer {
    pub fn new(
        approved_font_bytes: Vec<u8>,
        face_index: u32,
        limits: Limits,
    ) -> Result<Self, Error> {
        Ok(Self {
            inner: RefCell::new(Shaper::new(approved_font_bytes, face_index, limits)?),
        })
    }
    pub fn shape(&self, text: &str, font_px: u32) -> Result<Arc<ShapedParagraph>, Error> {
        let size_64 = font_px.checked_mul(64).ok_or(Error::InvalidSize)?;
        self.inner.borrow_mut().shape(
            text,
            Options {
                size_64,
                ..Options::default()
            },
        )
    }
    pub fn cache_stats(&self) -> CacheStats {
        self.inner.borrow().cache_stats()
    }
}
impl TextMeasure for LayoutMeasurer {
    fn width(&self, text: &str, font_px: u32) -> Result<u32, LayoutError> {
        let shaped = self
            .shape(text, font_px)
            .map_err(|_| LayoutError::Limit("font shaping"))?;
        u32::try_from((shaped.advance_x_64.max(0) as u64).div_ceil(64))
            .map_err(|_| LayoutError::Limit("font advance"))
    }
}
