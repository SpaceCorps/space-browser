//! Bounded horizontal Unicode paragraph shaping from an explicitly supplied SFNT font.
//! No file/network lookup, font discovery, rasterization, fallback or persistent text storage.
#![forbid(unsafe_code)]
use harfrust::{Buffer, BufferFlags, ClusterLevel, Font, ShapeOptions, ShaperFont};
use std::{collections::BTreeMap, mem::size_of, ops::Range, sync::Arc};
use unicode_bidi::{BidiInfo, Level};
use unicode_script::{Script as UnicodeScriptKind, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

const MIB: usize = 1024 * 1024;
pub const HARD_MAX_FONT_BYTES: usize = 16 * MIB;
pub const HARD_MAX_TEXT_BYTES: usize = 16 * 1024;
pub const HARD_MAX_SCALARS: usize = 8192;
pub const HARD_MAX_RUN_SCALARS: usize = 1024;
pub const HARD_MAX_GLYPHS: usize = 8192;
pub const HARD_MAX_RUNS: usize = 256;
pub const HARD_MAX_OUTPUT_BYTES: usize = MIB;
pub const HARD_MAX_CACHE_BYTES: usize = 4 * MIB;
pub const HARD_MAX_CACHE_ENTRIES: usize = 128;
const MAX_FONT_FACES: usize = 32;
const MAX_FONT_TABLES: usize = 128;
const MAX_SIZE_64: u32 = 512 * 64;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub font_bytes: usize,
    pub text_bytes: usize,
    pub scalars: usize,
    pub run_scalars: usize,
    pub glyphs: usize,
    pub runs: usize,
    pub output_bytes: usize,
    /// A zero entry/byte budget disables the wrapper cache.
    pub cache_entries: usize,
    pub cache_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            font_bytes: 8 * MIB,
            text_bytes: 4096,
            scalars: 2048,
            run_scalars: 512,
            glyphs: 4096,
            runs: 128,
            output_bytes: 256 * 1024,
            cache_entries: 32,
            cache_bytes: MIB,
        }
    }
}
impl Limits {
    fn validate(self) -> Result<(), Error> {
        if self.font_bytes == 0
            || self.font_bytes > HARD_MAX_FONT_BYTES
            || self.text_bytes == 0
            || self.text_bytes > HARD_MAX_TEXT_BYTES
            || self.scalars == 0
            || self.scalars > HARD_MAX_SCALARS
            || self.run_scalars == 0
            || self.run_scalars > HARD_MAX_RUN_SCALARS
            || self.glyphs == 0
            || self.glyphs > HARD_MAX_GLYPHS
            || self.runs == 0
            || self.runs > HARD_MAX_RUNS
            || self.output_bytes == 0
            || self.output_bytes > HARD_MAX_OUTPUT_BYTES
            || self.cache_entries > HARD_MAX_CACHE_ENTRIES
            || self.cache_bytes > HARD_MAX_CACHE_BYTES
        {
            return Err(Error::InvalidLimits);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidLimits,
    FontBytes,
    InvalidFont,
    FaceIndex,
    UnsupportedFont,
    TextBytes,
    ScalarLimit,
    ParagraphBreak,
    InvalidSize,
    InvalidLanguage,
    RunLimit,
    RunScalarLimit,
    GlyphLimit,
    OutputLimit,
    EngineLimit,
    EngineError,
    InvalidCluster,
    MetricOverflow,
    Allocation,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "text shaping: {self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum BaseDirection {
    Auto,
    Ltr,
    Rtl,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Ltr,
    Rtl,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Options {
    /// CSS pixel size in 1/64-pixel fixed-point units.
    pub size_64: u32,
    pub base: BaseDirection,
    pub language: Option<String>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            size_64: 16 * 64,
            base: BaseDirection::Auto,
            language: None,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Glyph {
    pub id: u32,
    /// Absolute byte offset at a UTF-8 character boundary in the original paragraph.
    pub cluster: u32,
    pub design: Position,
    pub px_64: Position,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Run {
    pub input_start: u32,
    pub input_end: u32,
    pub glyph_start: u32,
    pub glyph_end: u32,
    pub direction: Direction,
    pub bidi_level: u8,
    pub script: &'static str,
    /// Signed horizontal/vertical advances, not ink bounds or line layout.
    pub advance_x_64: i64,
    pub advance_y_64: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Metrics {
    pub units_per_em: u16,
    pub glyph_count: u16,
    /// Actual selected face horizontal hhea design metrics (not CSS line-height policy).
    pub ascent_design: i16,
    pub descent_design: i16,
    pub line_gap_design: i16,
    pub ascent_64: i32,
    pub descent_64: i32,
    pub line_gap_64: i32,
}
#[derive(Debug, Eq, PartialEq)]
pub struct ShapedParagraph {
    pub text_bytes: u32,
    pub direction: Direction,
    pub metrics: Metrics,
    /// Visual-order runs and their glyphs; logical global clusters remain available.
    pub runs: Vec<Run>,
    pub glyphs: Vec<Glyph>,
    pub advance_x_64: i64,
    pub advance_y_64: i64,
    pub missing_glyphs: u32,
}
#[derive(Clone, Copy)]
struct FontHeader {
    upem: u16,
    glyphs: u16,
    ascent: i16,
    descent: i16,
    gap: i16,
}
fn read_u16(bytes: &[u8], at: usize) -> Result<u16, Error> {
    let b = bytes
        .get(at..at.checked_add(2).ok_or(Error::InvalidFont)?)
        .ok_or(Error::InvalidFont)?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}
fn read_u32(bytes: &[u8], at: usize) -> Result<u32, Error> {
    let b = bytes
        .get(at..at.checked_add(4).ok_or(Error::InvalidFont)?)
        .ok_or(Error::InvalidFont)?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}
fn sfnt_header(bytes: &[u8], index: u32) -> Result<FontHeader, Error> {
    let offset = if bytes.starts_with(b"ttcf") {
        let count = read_u32(bytes, 8)? as usize;
        if count == 0 || count > MAX_FONT_FACES || bytes.len() < 12 + 4 * count {
            return Err(Error::InvalidFont);
        }
        if index as usize >= count {
            return Err(Error::FaceIndex);
        }
        read_u32(bytes, 12 + 4 * index as usize)? as usize
    } else {
        if index != 0 {
            return Err(Error::FaceIndex);
        }
        0
    };
    let signature = bytes
        .get(offset..offset.checked_add(4).ok_or(Error::InvalidFont)?)
        .ok_or(Error::InvalidFont)?;
    if signature != [0, 1, 0, 0] && signature != b"OTTO" {
        return Err(Error::UnsupportedFont);
    }
    let count = read_u16(bytes, offset.checked_add(4).ok_or(Error::InvalidFont)?)? as usize;
    let start = offset.checked_add(12).ok_or(Error::InvalidFont)?;
    if count == 0
        || count > MAX_FONT_TABLES
        || start
            .checked_add(16 * count)
            .is_none_or(|n| n > bytes.len())
    {
        return Err(Error::InvalidFont);
    }
    let mut tables = BTreeMap::<[u8; 4], Range<usize>>::new();
    for i in 0..count {
        let at = start + 16 * i;
        let tag = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        let begin = read_u32(bytes, at + 8)? as usize;
        let len = read_u32(bytes, at + 12)? as usize;
        let end = begin
            .checked_add(len)
            .filter(|n| *n <= bytes.len())
            .ok_or(Error::InvalidFont)?;
        if tables.insert(tag, begin..end).is_some() {
            return Err(Error::InvalidFont);
        }
    }
    let table = |tag: &[u8; 4], min: usize| {
        tables
            .get(tag)
            .and_then(|r| bytes.get(r.clone()))
            .filter(|v| v.len() >= min)
            .ok_or(Error::InvalidFont)
    };
    let head = table(b"head", 54)?;
    let hhea = table(b"hhea", 36)?;
    let maxp = table(b"maxp", 6)?;
    table(b"cmap", 4)?;
    table(b"hmtx", 4)?;
    let upem = read_u16(head, 18)?;
    let glyphs = read_u16(maxp, 4)?;
    if !(16..=16384).contains(&upem) || glyphs == 0 {
        return Err(Error::InvalidFont);
    }
    Ok(FontHeader {
        upem,
        glyphs,
        ascent: read_u16(hhea, 4)? as i16,
        descent: read_u16(hhea, 6)? as i16,
        gap: read_u16(hhea, 8)? as i16,
    })
}
fn scale_metric(value: i32, size: u32, upem: u16) -> Result<i32, Error> {
    let n = i64::from(value) * i64::from(size);
    let denom = u64::from(upem);
    let rounded = (n.unsigned_abs() + denom / 2) / denom;
    let signed = if n < 0 {
        -(rounded as i64)
    } else {
        rounded as i64
    };
    i32::try_from(signed).map_err(|_| Error::MetricOverflow)
}
fn scaled(position: Position, size: u32, upem: u16) -> Result<Position, Error> {
    Ok(Position {
        x_advance: scale_metric(position.x_advance, size, upem)?,
        y_advance: scale_metric(position.y_advance, size, upem)?,
        x_offset: scale_metric(position.x_offset, size, upem)?,
        y_offset: scale_metric(position.y_offset, size, upem)?,
    })
}
fn metrics(header: FontHeader, size: u32) -> Result<Metrics, Error> {
    Ok(Metrics {
        units_per_em: header.upem,
        glyph_count: header.glyphs,
        ascent_design: header.ascent,
        descent_design: header.descent,
        line_gap_design: header.gap,
        ascent_64: scale_metric(i32::from(header.ascent), size, header.upem)?,
        descent_64: scale_metric(i32::from(header.descent), size, header.upem)?,
        line_gap_64: scale_metric(i32::from(header.gap), size, header.upem)?,
    })
}
fn validate_input(text: &str, options: &Options, limits: Limits) -> Result<(), Error> {
    if text.len() > limits.text_bytes {
        return Err(Error::TextBytes);
    }
    if text.chars().count() > limits.scalars {
        return Err(Error::ScalarLimit);
    }
    if text.chars().any(|c| {
        matches!(
            c,
            '\n' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}' | '\u{000c}'
        )
    }) {
        return Err(Error::ParagraphBreak);
    }
    if !(1..=MAX_SIZE_64).contains(&options.size_64) {
        return Err(Error::InvalidSize);
    }
    if options.language.as_ref().is_some_and(|s| {
        s.is_empty()
            || s.len() > 32
            || s.split('-')
                .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_alphanumeric()))
    }) {
        return Err(Error::InvalidLanguage);
    }
    Ok(())
}
#[derive(Clone, Debug)]
struct Segment {
    range: Range<usize>,
    script: UnicodeScriptKind,
    level: Level,
}
fn strong(script: UnicodeScriptKind) -> bool {
    !matches!(
        script,
        UnicodeScriptKind::Common | UnicodeScriptKind::Inherited | UnicodeScriptKind::Unknown
    )
}
fn script_segments(
    text: &str,
    range: Range<usize>,
    level: Level,
    limit: usize,
) -> Result<Vec<Segment>, Error> {
    let slice = text.get(range.clone()).ok_or(Error::InvalidCluster)?;
    let mut segments = Vec::new();
    let mut start = range.start;
    let mut current = UnicodeScriptKind::Common;
    for (offset, grapheme) in slice.grapheme_indices(true) {
        let Some(script) = grapheme.chars().map(|c| c.script()).find(|s| strong(*s)) else {
            continue;
        };
        if !strong(current) {
            current = script;
            continue;
        }
        if script != current {
            if segments.len() >= limit {
                return Err(Error::RunLimit);
            }
            let end = range.start + offset;
            segments.push(Segment {
                range: start..end,
                script: current,
                level,
            });
            start = end;
            current = script;
        }
    }
    if start < range.end {
        if segments.len() >= limit {
            return Err(Error::RunLimit);
        }
        segments.push(Segment {
            range: start..range.end,
            script: current,
            level,
        });
    }
    // Bidi gives visual order between directional runs. Script segments inside an RTL run
    // must also reverse logical order; HarfRust shapes each run in that direction.
    if level.is_rtl() {
        segments.reverse();
    }
    Ok(segments)
}
fn paragraph_segments(
    text: &str,
    base: BaseDirection,
    limits: Limits,
) -> Result<(Direction, Vec<Segment>), Error> {
    let default = match base {
        BaseDirection::Auto => None,
        BaseDirection::Ltr => Some(Level::ltr()),
        BaseDirection::Rtl => Some(Level::rtl()),
    };
    if text.is_empty() {
        return Ok((
            if base == BaseDirection::Rtl {
                Direction::Rtl
            } else {
                Direction::Ltr
            },
            Vec::new(),
        ));
    }
    let info = BidiInfo::new(text, default);
    if info.paragraphs.len() != 1 || info.paragraphs[0].range != (0..text.len()) {
        return Err(Error::ParagraphBreak);
    }
    let para = &info.paragraphs[0];
    let direction = if para.level.is_rtl() {
        Direction::Rtl
    } else {
        Direction::Ltr
    };
    let (levels, runs) = info.visual_runs(para, para.range.clone());
    let mut result = Vec::new();
    for range in runs {
        let level = *levels.get(range.start).ok_or(Error::InvalidCluster)?;
        result.extend(script_segments(
            text,
            range,
            level,
            limits.runs - result.len(),
        )?);
    }
    Ok((direction, result))
}
fn output_charge(glyphs: usize, runs: usize) -> Option<usize> {
    glyphs
        .checked_mul(size_of::<Glyph>())
        .and_then(|n| {
            runs.checked_mul(size_of::<Run>())
                .and_then(|r| n.checked_add(r))
        })
        .and_then(|n| n.checked_add(size_of::<ShapedParagraph>()))
}
fn shape_impl(
    font: &Font,
    header: FontHeader,
    text: &str,
    options: &Options,
    limits: Limits,
) -> Result<ShapedParagraph, Error> {
    let (direction, segments) = paragraph_segments(text, options.base, limits)?;
    let mut result = ShapedParagraph {
        text_bytes: text.len() as u32,
        direction,
        metrics: metrics(header, options.size_64)?,
        runs: Vec::new(),
        glyphs: Vec::new(),
        advance_x_64: 0,
        advance_y_64: 0,
        missing_glyphs: 0,
    };
    if output_charge(0, 0).is_none_or(|n| n > limits.output_bytes) {
        return Err(Error::OutputLimit);
    }
    let font = ShaperFont::new(font).with_scale(i32::from(header.upem));
    let language = options
        .language
        .as_ref()
        .map(|s| {
            s.parse::<harfrust::Language>()
                .map_err(|_| Error::InvalidLanguage)
        })
        .transpose()?;
    for segment in segments {
        let slice = &text[segment.range.clone()];
        if slice.chars().count() > limits.run_scalars {
            return Err(Error::RunScalarLimit);
        }
        let rtl = segment.level.is_rtl();
        let run_direction = if rtl { Direction::Rtl } else { Direction::Ltr };
        let mut buffer = Buffer::new();
        buffer.push_str(slice);
        if !buffer.allocation_successful() {
            return Err(Error::EngineLimit);
        }
        buffer.set_direction(if rtl {
            harfrust::Direction::RightToLeft
        } else {
            harfrust::Direction::LeftToRight
        });
        buffer.set_script(Some(
            segment
                .script
                .short_name()
                .parse()
                .map_err(|_| Error::EngineError)?,
        ));
        buffer.set_language(language.clone());
        buffer.set_cluster_level(ClusterLevel::MonotoneGraphemes);
        let mut flags = BufferFlags::empty();
        if segment.range.start == 0 {
            flags |= BufferFlags::BEGINNING_OF_TEXT;
        }
        if segment.range.end == text.len() {
            flags |= BufferFlags::END_OF_TEXT;
        }
        buffer.set_flags(flags);
        buffer.set_pre_context(&text[..segment.range.start]);
        buffer.set_post_context(&text[segment.range.end..]);
        harfrust::shape(&font, &mut buffer, ShapeOptions::new()).map_err(|_| Error::EngineError)?;
        if !buffer.allocation_successful() {
            return Err(Error::EngineLimit);
        }
        let infos = buffer.glyph_infos();
        let positions = buffer.glyph_positions();
        if infos.len() != positions.len() {
            return Err(Error::EngineError);
        }
        let end = result
            .glyphs
            .len()
            .checked_add(infos.len())
            .ok_or(Error::GlyphLimit)?;
        if end > limits.glyphs {
            return Err(Error::GlyphLimit);
        }
        if output_charge(end, result.runs.len() + 1).is_none_or(|n| n > limits.output_bytes) {
            return Err(Error::OutputLimit);
        }
        result
            .glyphs
            .try_reserve_exact(infos.len())
            .map_err(|_| Error::Allocation)?;
        result
            .runs
            .try_reserve_exact(1)
            .map_err(|_| Error::Allocation)?;
        let glyph_start = result.glyphs.len() as u32;
        let (mut advance_x, mut advance_y) = (0i64, 0i64);
        for (info, pos) in infos.iter().zip(positions) {
            if info.glyph_id >= u32::from(header.glyphs) {
                return Err(Error::EngineError);
            }
            let cluster = segment
                .range
                .start
                .checked_add(info.cluster as usize)
                .filter(|n| *n < segment.range.end && text.is_char_boundary(*n))
                .ok_or(Error::InvalidCluster)?;
            let design = Position {
                x_advance: pos.x_advance,
                y_advance: pos.y_advance,
                x_offset: pos.x_offset,
                y_offset: pos.y_offset,
            };
            let px_64 = scaled(design, options.size_64, header.upem)?;
            advance_x = advance_x
                .checked_add(i64::from(px_64.x_advance))
                .ok_or(Error::MetricOverflow)?;
            advance_y = advance_y
                .checked_add(i64::from(px_64.y_advance))
                .ok_or(Error::MetricOverflow)?;
            result.missing_glyphs += u32::from(info.glyph_id == 0);
            result.glyphs.push(Glyph {
                id: info.glyph_id,
                cluster: cluster as u32,
                design,
                px_64,
            });
        }
        result.advance_x_64 = result
            .advance_x_64
            .checked_add(advance_x)
            .ok_or(Error::MetricOverflow)?;
        result.advance_y_64 = result
            .advance_y_64
            .checked_add(advance_y)
            .ok_or(Error::MetricOverflow)?;
        result.runs.push(Run {
            input_start: segment.range.start as u32,
            input_end: segment.range.end as u32,
            glyph_start,
            glyph_end: end as u32,
            direction: run_direction,
            bidi_level: segment.level.number(),
            script: segment.script.short_name(),
            advance_x_64: advance_x,
            advance_y_64: advance_y,
        });
    }
    if output_charge(result.glyphs.capacity(), result.runs.capacity())
        .is_none_or(|n| n > limits.output_bytes)
    {
        return Err(Error::OutputLimit);
    }
    Ok(result)
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub entries: usize,
    pub charged_bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}
#[derive(Eq, PartialEq, Ord, PartialOrd)]
struct CacheKey {
    text: String,
    options: Options,
}
struct Entry {
    result: Arc<ShapedParagraph>,
    stamp: u64,
    charge: usize,
}
/// One explicit font face and a bounded in-memory cache. Font bytes are moved into HarfRust's
/// owned Blob, no second full font copy, no OS font discovery. Cache keys never mix fonts.
pub struct Shaper {
    font: Font,
    header: FontHeader,
    limits: Limits,
    cache: BTreeMap<CacheKey, Entry>,
    stamp: u64,
    stats: CacheStats,
}
impl Shaper {
    pub fn new(bytes: Vec<u8>, face_index: u32, limits: Limits) -> Result<Self, Error> {
        limits.validate()?;
        if bytes.is_empty()
            || bytes.len() > limits.font_bytes
            || bytes.capacity() > limits.font_bytes
        {
            return Err(Error::FontBytes);
        }
        let header = sfnt_header(&bytes, face_index)?;
        let font = Font::new(bytes, face_index).ok_or(Error::InvalidFont)?;
        if font.units_per_em() != header.upem {
            return Err(Error::InvalidFont);
        }
        Ok(Self {
            font,
            header,
            limits,
            cache: BTreeMap::new(),
            stamp: 0,
            stats: CacheStats::default(),
        })
    }
    pub fn cache_stats(&self) -> CacheStats {
        self.stats
    }
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.stats.entries = 0;
        self.stats.charged_bytes = 0;
    }
    fn touch(&mut self) {
        if self.stamp == u64::MAX {
            self.clear_cache();
            self.stamp = 0;
        }
        self.stamp += 1;
    }
    pub fn shape(&mut self, text: &str, options: Options) -> Result<Arc<ShapedParagraph>, Error> {
        validate_input(text, &options, self.limits)?;
        self.touch();
        // Bounded linear search avoids copying input text on a cache hit.
        if let Some((_, entry)) = self
            .cache
            .iter_mut()
            .find(|(k, _)| k.text == text && k.options == options)
        {
            entry.stamp = self.stamp;
            self.stats.hits = self.stats.hits.saturating_add(1);
            return Ok(entry.result.clone());
        }
        self.stats.misses = self.stats.misses.saturating_add(1);
        let result = Arc::new(shape_impl(
            &self.font,
            self.header,
            text,
            &options,
            self.limits,
        )?);
        if self.limits.cache_entries == 0 || self.limits.cache_bytes == 0 {
            return Ok(result);
        }
        let key = CacheKey {
            text: text.to_owned(),
            options,
        };
        // Logical charged cache bytes include actual Vec/String capacities plus a fixed record
        // allowance. Caller-held Arcs and HarfRust's internal font caches are separate.
        let charge = output_charge(result.glyphs.capacity(), result.runs.capacity())
            .and_then(|n| n.checked_add(key.text.capacity()))
            .and_then(|n| n.checked_add(key.options.language.as_ref().map_or(0, String::capacity)))
            .and_then(|n| n.checked_add(128))
            .ok_or(Error::OutputLimit)?;
        if charge > self.limits.cache_bytes {
            return Ok(result);
        }
        while self.cache.len() >= self.limits.cache_entries
            || self
                .stats
                .charged_bytes
                .checked_add(charge)
                .is_none_or(|n| n > self.limits.cache_bytes)
        {
            let Some(old) =
                self.cache
                    .iter()
                    .min_by_key(|(_, entry)| entry.stamp)
                    .map(|(key, _)| CacheKey {
                        text: key.text.clone(),
                        options: key.options.clone(),
                    })
            else {
                break;
            };
            if let Some(entry) = self.cache.remove(&old) {
                self.stats.charged_bytes -= entry.charge;
                self.stats.evictions = self.stats.evictions.saturating_add(1);
            }
        }
        self.stats.charged_bytes += charge;
        self.cache.insert(
            key,
            Entry {
                result: result.clone(),
                stamp: self.stamp,
                charge,
            },
        );
        self.stats.entries = self.cache.len();
        Ok(result)
    }
}

pub mod layout_adapter;
pub mod raster_face;
