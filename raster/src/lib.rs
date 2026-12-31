//! Static raster bytes to bounded, tightly packed straight-alpha RGBA8.
//! No file access, network, SVG, animation, script execution or embedded metadata delivery.
#![forbid(unsafe_code)]
use std::io::Cursor;
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

const MIB: usize = 1024 * 1024;
pub const HARD_MAX_INPUT: usize = 32 * MIB;
pub const HARD_MAX_DIMENSION: u32 = 8192;
pub const HARD_MAX_PIXELS: u64 = 16 * MIB as u64;
pub const HARD_MAX_RGBA: usize = 64 * MIB;
pub const HARD_MAX_WORKING: usize = 128 * MIB;
const MAX_CHUNKS: usize = 4096;
const MAX_JPEG_SCANS: usize = 32;
const JPEG_METADATA_CAP: usize = 64 * 1024;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
}
impl Format {
    /// MIME essence from the trusted fetch layer, not a document-controlled execution hint.
    pub fn from_mime(essence: &str) -> Option<Self> {
        if essence.eq_ignore_ascii_case("image/png") {
            Some(Self::Png)
        } else if essence.eq_ignore_ascii_case("image/jpeg") {
            Some(Self::Jpeg)
        } else if essence.eq_ignore_ascii_case("image/webp") {
            Some(Self::Webp)
        } else {
            None
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub input_bytes: usize,
    pub max_width: u32,
    pub max_height: u32,
    pub pixels: u64,
    pub rgba_bytes: usize,
    /// Policy budget covering input, our output and conservative codec scratch reserve.
    /// Third-party codec allocations are not a process-wide allocator sandbox.
    pub working_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            input_bytes: 8 * MIB,
            max_width: 4096,
            max_height: 4096,
            pixels: 4 * MIB as u64,
            rgba_bytes: 16 * MIB,
            working_bytes: 64 * MIB,
        }
    }
}
impl Limits {
    fn validate(self) -> Result<(), DecodeError> {
        if self.input_bytes == 0
            || self.input_bytes > HARD_MAX_INPUT
            || self.max_width == 0
            || self.max_width > HARD_MAX_DIMENSION
            || self.max_height == 0
            || self.max_height > HARD_MAX_DIMENSION
            || self.pixels == 0
            || self.pixels > HARD_MAX_PIXELS
            || self.rgba_bytes == 0
            || self.rgba_bytes > HARD_MAX_RGBA
            || self.working_bytes == 0
            || self.working_bytes > HARD_MAX_WORKING
        {
            return Err(DecodeError::InvalidLimits);
        }
        Ok(())
    }
    fn layout(self, width: u32, height: u32) -> Result<usize, DecodeError> {
        if width == 0 || height == 0 || width > self.max_width || height > self.max_height {
            return Err(DecodeError::Dimensions);
        }
        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or(DecodeError::PixelLimit)?;
        if pixels > self.pixels {
            return Err(DecodeError::PixelLimit);
        }
        let bytes = usize::try_from(pixels.checked_mul(4).ok_or(DecodeError::OutputLimit)?)
            .map_err(|_| DecodeError::OutputLimit)?;
        if bytes > self.rgba_bytes {
            return Err(DecodeError::OutputLimit);
        }
        Ok(bytes)
    }
    fn scratch(self, input: usize, output: usize) -> Result<usize, DecodeError> {
        self.working_bytes
            .checked_sub(input)
            .and_then(|n| n.checked_sub(output))
            .filter(|n| *n > 0)
            .ok_or(DecodeError::WorkingLimit)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeError {
    InvalidLimits,
    UnsupportedFormat,
    FormatMismatch,
    InputLimit,
    Dimensions,
    PixelLimit,
    OutputLimit,
    WorkingLimit,
    InvalidData,
    UnsupportedFeature,
    Allocation,
}
impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "raster decode: {self:?}")
    }
}
impl std::error::Error for DecodeError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Metadata {
    pub format: Format,
    pub source_width: u32,
    pub source_height: u32,
    /// Source had an encoded alpha/transparency channel; JPEG is always opaque.
    pub source_alpha: bool,
    pub contains_transparency: bool,
}
#[derive(Eq, PartialEq)]
pub struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    metadata: Metadata,
}
impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Image")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("rgba_bytes", &self.rgba.len())
            .field("metadata", &self.metadata)
            .finish_non_exhaustive()
    }
}
impl Image {
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn stride_bytes(&self) -> usize {
        self.width as usize * 4
    }
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }
    pub fn metadata(&self) -> Metadata {
        self.metadata
    }
}
fn image(format: Format, width: u32, height: u32, rgba: Vec<u8>, source_alpha: bool) -> Image {
    let contains_transparency = rgba.chunks_exact(4).any(|p| p[3] != 255);
    Image {
        width,
        height,
        rgba,
        metadata: Metadata {
            format,
            source_width: width,
            source_height: height,
            source_alpha,
            contains_transparency,
        },
    }
}
fn allocate(size: usize) -> Result<Vec<u8>, DecodeError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(size)
        .map_err(|_| DecodeError::Allocation)?;
    buffer.resize(size, 0);
    Ok(buffer)
}
fn detect(input: &[u8]) -> Option<Format> {
    if input.starts_with(PNG_MAGIC) {
        Some(Format::Png)
    } else if input.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Format::Jpeg)
    } else if input.starts_with(b"RIFF") && input.get(8..12) == Some(b"WEBP") {
        Some(Format::Webp)
    } else {
        None
    }
}
/// Decode only explicitly supported static raster MIME essences; SVG/GIF/unknown formats never enter a codec.
pub fn decode_mime(essence: &str, input: &[u8], limits: Limits) -> Result<Image, DecodeError> {
    decode(
        Format::from_mime(essence).ok_or(DecodeError::UnsupportedFormat)?,
        input,
        limits,
    )
}
/// The trusted caller supplies the approved raster MIME format. Signature mismatch is not sniffed into another type.
pub fn decode(format: Format, input: &[u8], limits: Limits) -> Result<Image, DecodeError> {
    limits.validate()?;
    if input.len() > limits.input_bytes {
        return Err(DecodeError::InputLimit);
    }
    match detect(input) {
        Some(detected) if detected != format => return Err(DecodeError::FormatMismatch),
        None => return Err(DecodeError::InvalidData),
        _ => {}
    }
    match format {
        Format::Png => decode_png(input, limits),
        Format::Jpeg => decode_jpeg(input, limits),
        Format::Webp => decode_webp(input, limits),
    }
}
fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}
fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}
fn le24(bytes: &[u8]) -> u32 {
    u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16
}
fn expand_in_place(bytes: &mut [u8], channels: usize, pixels: usize) -> Result<(), DecodeError> {
    if bytes.len() != pixels.checked_mul(4).ok_or(DecodeError::OutputLimit)?
        || !(1..=4).contains(&channels)
    {
        return Err(DecodeError::InvalidData);
    }
    if channels == 4 {
        return Ok(());
    }
    // Codec wrote packed grayscale/GA/RGB into the prefix of this same RGBA allocation.
    // Reverse expansion never overwrites unread input, and avoids a second full decoded buffer.
    for i in (0..pixels).rev() {
        let from = i * channels;
        let rgba = match channels {
            1 => [bytes[from], bytes[from], bytes[from], 255],
            2 => [bytes[from], bytes[from], bytes[from], bytes[from + 1]],
            3 => [bytes[from], bytes[from + 1], bytes[from + 2], 255],
            _ => return Err(DecodeError::InvalidData),
        };
        bytes[i * 4..i * 4 + 4].copy_from_slice(&rgba);
    }
    Ok(())
}
fn png_preflight(input: &[u8], limits: Limits) -> Result<(u32, u32, usize), DecodeError> {
    if input.len() < 33 || be32(&input[8..12]) != 13 || &input[12..16] != b"IHDR" {
        return Err(DecodeError::InvalidData);
    }
    let width = be32(&input[16..20]);
    let height = be32(&input[20..24]);
    let output = limits.layout(width, height)?;
    let mut pos = 8;
    let mut chunks = 0;
    let mut idat = false;
    while pos < input.len() {
        chunks += 1;
        if chunks > MAX_CHUNKS || input.len() - pos < 12 {
            return Err(DecodeError::InvalidData);
        }
        let length = be32(&input[pos..pos + 4]) as usize;
        let kind = &input[pos + 4..pos + 8];
        let end = pos
            .checked_add(12)
            .and_then(|n| n.checked_add(length))
            .filter(|n| *n <= input.len())
            .ok_or(DecodeError::InvalidData)?;
        match kind {
            b"acTL" | b"fcTL" | b"fdAT" => return Err(DecodeError::UnsupportedFeature),
            b"IHDR" if pos != 8 => return Err(DecodeError::InvalidData),
            b"IDAT" => idat = true,
            b"IEND" => {
                return if length == 0 && idat && end == input.len() {
                    Ok((width, height, output))
                } else {
                    Err(DecodeError::InvalidData)
                };
            }
            _ => {}
        }
        pos = end;
    }
    Err(DecodeError::InvalidData)
}
fn png_error(error: png::DecodingError) -> DecodeError {
    match error {
        png::DecodingError::LimitsExceeded => DecodeError::WorkingLimit,
        _ => DecodeError::InvalidData,
    }
}
fn decode_png(input: &[u8], limits: Limits) -> Result<Image, DecodeError> {
    let (width, height, output) = png_preflight(input, limits)?;
    let scratch = limits.scratch(input.len(), output)?;
    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(input), png::Limits { bytes: scratch });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(png_error)?;
    if reader.info().size() != (width, height) || reader.info().animation_control.is_some() {
        return Err(DecodeError::InvalidData);
    }
    let source_alpha = matches!(
        reader.info().color_type,
        png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
    ) || reader.info().trns.is_some();
    let raw = reader
        .output_buffer_size()
        .filter(|n| *n <= output)
        .ok_or(DecodeError::OutputLimit)?;
    let mut rgba = allocate(output)?;
    let info = reader.next_frame(&mut rgba[..raw]).map_err(png_error)?;
    reader.finish().map_err(png_error)?;
    if (info.width, info.height) != (width, height)
        || info.bit_depth != png::BitDepth::Eight
        || info.buffer_size() != raw
    {
        return Err(DecodeError::InvalidData);
    }
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        _ => return Err(DecodeError::InvalidData),
    };
    if raw != output / 4 * channels {
        return Err(DecodeError::InvalidData);
    }
    expand_in_place(&mut rgba, channels, output / 4)?;
    Ok(image(Format::Png, width, height, rgba, source_alpha))
}
#[derive(Clone, Copy)]
struct JpegHeader {
    width: u32,
    height: u32,
    output: usize,
    samples: usize,
    padded_pixels: usize,
    progressive: bool,
}
fn jpeg_preflight(input: &[u8], limits: Limits) -> Result<JpegHeader, DecodeError> {
    // Strict complete static JPEG, not arbitrary streaming/multipart/partial recovery.
    if input.len() < 4 || !input.ends_with(&[0xff, 0xd9]) {
        return Err(DecodeError::InvalidData);
    }
    let mut pos = 2;
    let mut segments = 0;
    let mut found = None;
    while pos < input.len() {
        segments += 1;
        if segments > MAX_CHUNKS || input[pos] != 0xff {
            return Err(DecodeError::InvalidData);
        }
        while input.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let marker = *input.get(pos).ok_or(DecodeError::InvalidData)?;
        pos += 1;
        if marker == 0xda {
            return found.ok_or(DecodeError::InvalidData);
        }
        if marker == 0xd9 || marker == 0xd8 || marker == 0 || (0xd0..=0xd7).contains(&marker) {
            return Err(DecodeError::InvalidData);
        }
        if marker == 1 {
            continue;
        }
        let len_bytes = input.get(pos..pos + 2).ok_or(DecodeError::InvalidData)?;
        let length = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
        if length < 2 {
            return Err(DecodeError::InvalidData);
        }
        let end = pos
            .checked_add(length)
            .filter(|n| *n <= input.len())
            .ok_or(DecodeError::InvalidData)?;
        let payload = &input[pos + 2..end];
        // SOF markers other than Huffman baseline/extended sequential/progressive are unsupported here.
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            if !matches!(marker, 0xc0..=0xc2) {
                return Err(DecodeError::UnsupportedFeature);
            }
            if found.is_some() || payload.len() < 6 || payload[0] != 8 {
                return Err(DecodeError::InvalidData);
            }
            let height = u32::from(u16::from_be_bytes([payload[1], payload[2]]));
            let width = u32::from(u16::from_be_bytes([payload[3], payload[4]]));
            let output = limits.layout(width, height)?;
            let n = usize::from(payload[5]);
            if !matches!(n, 1 | 3 | 4) || payload.len() != 6 + 3 * n {
                return Err(DecodeError::InvalidData);
            }
            let (mut max_h, mut max_v, mut blocks) = (0usize, 0usize, 0usize);
            for component in payload[6..].chunks_exact(3) {
                let h = usize::from(component[1] >> 4);
                let v = usize::from(component[1] & 15);
                if !(1..=4).contains(&h) || !(1..=4).contains(&v) {
                    return Err(DecodeError::InvalidData);
                }
                max_h = max_h.max(h);
                max_v = max_v.max(v);
                blocks += h * v;
            }
            if blocks > 10 {
                return Err(DecodeError::UnsupportedFeature);
            }
            let mcus_x = (width as usize).div_ceil(8 * max_h);
            let mcus_y = (height as usize).div_ceil(8 * max_v);
            let mcus = mcus_x
                .checked_mul(mcus_y)
                .ok_or(DecodeError::WorkingLimit)?;
            let samples = mcus
                .checked_mul(64 * blocks)
                .ok_or(DecodeError::WorkingLimit)?;
            let padded_pixels = mcus
                .checked_mul(64 * max_h * max_v)
                .ok_or(DecodeError::WorkingLimit)?;
            found = Some(JpegHeader {
                width,
                height,
                output,
                samples,
                padded_pixels,
                progressive: marker == 0xc2,
            });
        }
        pos = end;
    }
    Err(DecodeError::InvalidData)
}
fn codec_reserve(
    samples: usize,
    sample_factor: usize,
    padded_pixels: usize,
    pixel_factor: usize,
) -> Result<usize, DecodeError> {
    samples
        .checked_mul(sample_factor)
        .and_then(|n| {
            padded_pixels
                .checked_mul(pixel_factor)
                .and_then(|p| n.checked_add(p))
        })
        .and_then(|n| n.checked_add(2 * MIB))
        .ok_or(DecodeError::WorkingLimit)
}
fn decode_jpeg(input: &[u8], limits: Limits) -> Result<Image, DecodeError> {
    let h = jpeg_preflight(input, limits)?;
    let scratch = limits.scratch(input.len(), h.output)?;
    // Conservative checked policy estimate: padded component samples (coefficients + reconstructed
    // planes), conversion surface reserve, and fixed metadata/scratch. Not a global allocator limit.
    let estimate = codec_reserve(
        h.samples,
        if h.progressive { 12 } else { 8 },
        h.padded_pixels,
        4,
    )?;
    if estimate > scratch {
        return Err(DecodeError::WorkingLimit);
    }
    let options = DecoderOptions::new_safe()
        .set_use_unsafe(false)
        .set_strict_mode(true)
        .set_max_width(limits.max_width as usize)
        .set_max_height(limits.max_height as usize)
        .jpeg_set_max_scans(MAX_JPEG_SCANS)
        .jpeg_set_max_metadata_size(JPEG_METADATA_CAP)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(input), options);
    decoder
        .decode_headers()
        .map_err(|_| DecodeError::InvalidData)?;
    if decoder.output_dimensions() != Some((h.width as usize, h.height as usize)) {
        return Err(DecodeError::InvalidData);
    }
    let pixels = h.output / 4;
    let raw = decoder
        .output_buffer_size()
        .filter(|n| *n <= h.output && *n % pixels == 0)
        .ok_or(DecodeError::OutputLimit)?;
    let channels = raw / pixels;
    if !matches!(channels, 1 | 3 | 4) {
        return Err(DecodeError::InvalidData);
    }
    let mut rgba = allocate(h.output)?;
    decoder
        .decode_into(&mut rgba[..raw])
        .map_err(|_| DecodeError::InvalidData)?;
    expand_in_place(&mut rgba, channels, pixels)?;
    for p in rgba.chunks_exact_mut(4) {
        p[3] = 255;
    }
    Ok(image(Format::Jpeg, h.width, h.height, rgba, false))
}
fn webp_preflight(input: &[u8], limits: Limits) -> Result<(u32, u32, usize), DecodeError> {
    if input.len() < 12
        || usize::try_from(le32(&input[4..8]))
            .ok()
            .and_then(|n| n.checked_add(8))
            != Some(input.len())
    {
        return Err(DecodeError::InvalidData);
    }
    let mut pos = 12;
    let mut chunks = 0;
    let mut canvas = None;
    let mut frame = None;
    while pos < input.len() {
        chunks += 1;
        if chunks > MAX_CHUNKS || input.len() - pos < 8 {
            return Err(DecodeError::InvalidData);
        }
        let kind = &input[pos..pos + 4];
        let length = le32(&input[pos + 4..pos + 8]) as usize;
        let end = pos
            .checked_add(8)
            .and_then(|n| n.checked_add(length))
            .filter(|n| *n <= input.len())
            .ok_or(DecodeError::InvalidData)?;
        let payload = &input[pos + 8..end];
        let size = match kind {
            b"ANIM" | b"ANMF" => return Err(DecodeError::UnsupportedFeature),
            b"VP8X" => {
                if length != 10 || canvas.is_some() {
                    return Err(DecodeError::InvalidData);
                }
                if payload[0] & 2 != 0 {
                    return Err(DecodeError::UnsupportedFeature);
                }
                let w = le24(&payload[4..7]) + 1;
                let h = le24(&payload[7..10]) + 1;
                limits.layout(w, h)?;
                canvas = Some((w, h));
                None
            }
            b"VP8L" => {
                if length < 5 || payload[0] != 0x2f {
                    return Err(DecodeError::InvalidData);
                }
                let bits = le32(&payload[1..5]);
                if bits >> 29 != 0 {
                    return Err(DecodeError::InvalidData);
                }
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            b"VP8 " => {
                if length < 10 || payload[0] & 1 != 0 || payload[3..6] != [0x9d, 1, 0x2a] {
                    return Err(DecodeError::InvalidData);
                }
                Some((
                    u32::from(u16::from_le_bytes([payload[6], payload[7]]) & 0x3fff),
                    u32::from(u16::from_le_bytes([payload[8], payload[9]]) & 0x3fff),
                ))
            }
            _ => None,
        };
        if let Some((w, h)) = size {
            limits.layout(w, h)?;
            if frame.replace((w, h)).is_some() {
                return Err(DecodeError::InvalidData);
            }
        }
        pos = end
            .checked_add(length % 2)
            .filter(|n| *n <= input.len())
            .ok_or(DecodeError::InvalidData)?;
    }
    let (w, h) = frame.ok_or(DecodeError::InvalidData)?;
    if canvas.is_some_and(|c| c != (w, h)) {
        return Err(DecodeError::InvalidData);
    }
    Ok((w, h, limits.layout(w, h)?))
}
fn decode_webp(input: &[u8], limits: Limits) -> Result<Image, DecodeError> {
    let (w, h, output) = webp_preflight(input, limits)?;
    let scratch = limits.scratch(input.len(), output)?;
    // WebP's library limit is incomplete (documented upstream), also reserve a conservative
    // checked whole-pixel scratch allowance before constructing its decoder.
    let padded = (w as usize)
        .div_ceil(16)
        .checked_mul((h as usize).div_ceil(16))
        .and_then(|n| n.checked_mul(256))
        .ok_or(DecodeError::WorkingLimit)?;
    if codec_reserve(padded, 16, 0, 0)? > scratch {
        return Err(DecodeError::WorkingLimit);
    }
    let mut reader =
        image_webp::WebPDecoder::new(Cursor::new(input)).map_err(|_| DecodeError::InvalidData)?;
    reader.set_memory_limit(scratch);
    if reader.is_animated() {
        return Err(DecodeError::UnsupportedFeature);
    }
    if reader.dimensions() != (w, h) {
        return Err(DecodeError::InvalidData);
    }
    let alpha = reader.has_alpha();
    let channels = if alpha { 4 } else { 3 };
    let raw = reader
        .output_buffer_size()
        .filter(|n| *n == output / 4 * channels)
        .ok_or(DecodeError::OutputLimit)?;
    let mut rgba = allocate(output)?;
    reader
        .read_image(&mut rgba[..raw])
        .map_err(|_| DecodeError::InvalidData)?;
    expand_in_place(&mut rgba, channels, output / 4)?;
    Ok(image(Format::Webp, w, h, rgba, alpha))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Filter {
    Nearest,
    Bilinear,
}
/// Deterministic center-aligned integer scaling. Bilinear weights interpolate premultiplied
/// colours internally, then return straight RGBA, preventing hidden transparent colour halos.
/// No ICC/gamma conversion; samples are interpolated in encoded-byte space.
pub fn scale(
    source: &Image,
    width: u32,
    height: u32,
    filter: Filter,
    limits: Limits,
) -> Result<Image, DecodeError> {
    limits.validate()?;
    let bytes = limits.layout(width, height)?;
    if source
        .rgba
        .len()
        .checked_add(bytes)
        .is_none_or(|n| n > limits.working_bytes)
    {
        return Err(DecodeError::WorkingLimit);
    }
    let mut rgba = allocate(bytes)?;
    for y in 0..height {
        for x in 0..width {
            let dst = (y as usize * width as usize + x as usize) * 4;
            let pixel = match filter {
                Filter::Nearest => {
                    let sx = ((2 * u64::from(x) + 1) * u64::from(source.width)
                        / (2 * u64::from(width))) as u32;
                    let sy = ((2 * u64::from(y) + 1) * u64::from(source.height)
                        / (2 * u64::from(height))) as u32;
                    pixel(source, sx.min(source.width - 1), sy.min(source.height - 1))
                }
                Filter::Bilinear => bilinear(source, x, y, width, height),
            };
            rgba[dst..dst + 4].copy_from_slice(&pixel);
        }
    }
    let mut metadata = source.metadata;
    metadata.contains_transparency = rgba.chunks_exact(4).any(|p| p[3] != 255);
    Ok(Image {
        width,
        height,
        rgba,
        metadata,
    })
}
fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let i = (y as usize * image.width as usize + x as usize) * 4;
    [
        image.rgba[i],
        image.rgba[i + 1],
        image.rgba[i + 2],
        image.rgba[i + 3],
    ]
}
const ONE: u64 = 65536;
fn axis(i: u32, src: u32, dst: u32) -> (u32, u32, u64) {
    let coordinate = ((2 * i64::from(i) + 1) * i64::from(src) * ONE as i64 / (2 * i64::from(dst))
        - ONE as i64 / 2)
        .clamp(0, i64::from(src - 1) * ONE as i64) as u64;
    let base = (coordinate / ONE) as u32;
    (base, (base + 1).min(src - 1), coordinate % ONE)
}
fn bilinear(image: &Image, x: u32, y: u32, w: u32, h: u32) -> [u8; 4] {
    let (x0, x1, fx) = axis(x, image.width, w);
    let (y0, y1, fy) = axis(y, image.height, h);
    let weighted = [
        (pixel(image, x0, y0), (ONE - fx) * (ONE - fy)),
        (pixel(image, x1, y0), fx * (ONE - fy)),
        (pixel(image, x0, y1), (ONE - fx) * fy),
        (pixel(image, x1, y1), fx * fy),
    ];
    let mut alpha = 0u64;
    let mut rgb = [0u64; 3];
    for (p, weight) in weighted {
        let a = u64::from(p[3]) * weight;
        alpha += a;
        for c in 0..3 {
            rgb[c] += u64::from(p[c]) * a;
        }
    }
    let a = ((alpha + ONE * ONE / 2) / (ONE * ONE)) as u8;
    if a == 0 || alpha == 0 {
        return [0, 0, 0, 0];
    }
    [
        ((rgb[0] + alpha / 2) / alpha) as u8,
        ((rgb[1] + alpha / 2) / alpha) as u8,
        ((rgb[2] + alpha / 2) / alpha) as u8,
        a,
    ]
}
