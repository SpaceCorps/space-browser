//! Decoder protocol used only by the Android isolated service. No URL or file
//! arguments, no process privileges; the host validates the returned RGBA again.
use space_browser_raster::{Format, Limits, decode};

pub const MAX_INPUT: usize = 256 * 1024;
pub const MAX_DIMENSION: u32 = 512;
pub const MAX_PIXELS: u64 = 512 * 512;
pub const MAX_RGBA: usize = 512 * 512 * 4;
pub const MAX_OUTPUT: usize = 8 + MAX_RGBA;

fn packet(format: u32, input: &[u8], output: &mut [u8]) -> Option<usize> {
    if input.is_empty() || input.len() > MAX_INPUT || output.len() != MAX_OUTPUT {
        return None;
    }
    let format = match format {
        1 => Format::Png,
        2 => Format::Jpeg,
        3 => Format::Webp,
        _ => return None,
    };
    let image = decode(
        format,
        input,
        Limits {
            input_bytes: MAX_INPUT,
            max_width: MAX_DIMENSION,
            max_height: MAX_DIMENSION,
            pixels: MAX_PIXELS,
            rgba_bytes: MAX_RGBA,
            working_bytes: 16 * 1024 * 1024,
        },
    )
    .ok()?;
    let size = 8usize.checked_add(image.rgba().len())?;
    if size > output.len() {
        return None;
    }
    output[0..4].copy_from_slice(&image.width().to_le_bytes());
    output[4..8].copy_from_slice(&image.height().to_le_bytes());
    output[8..size].copy_from_slice(image.rgba());
    Some(size)
}

/// C ABI for the isolated process only; buffers are owned by its bridge.
/// # Safety
/// Caller must provide nonoverlapping readable/writable buffers of the lengths
/// supplied, valid for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_android_isolated_decode(
    format: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> usize {
    if input.is_null()
        || output.is_null()
        || input_len == 0
        || input_len > MAX_INPUT
        || output_len != MAX_OUTPUT
    {
        return 0;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: checked sizes; actual JNI caller allocates separate buffers.
        let input = unsafe { std::slice::from_raw_parts(input, input_len) };
        let output = unsafe { std::slice::from_raw_parts_mut(output, output_len) };
        packet(format, input, output).unwrap_or(0)
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    // Original 1x1 opaque red RGB PNG, generated from fixed pixel bytes.
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    const WIDE: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 2, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 200, 27, 234, 31, 0, 0, 0, 22, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 48,
        138, 70, 209, 40, 26, 69, 163, 104, 100, 34, 0, 90, 46, 255, 15, 9, 30, 215, 71, 0, 0, 0,
        0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    #[test]
    fn exact_pixel_and_mime_or_truncated_denial() {
        let mut out = vec![0; MAX_OUTPUT];
        assert_eq!(packet(1, PNG, &mut out), Some(12));
        assert_eq!(&out[..12], &[1, 0, 0, 0, 1, 0, 0, 0, 255, 0, 0, 255]);
        assert_eq!(packet(2, PNG, &mut out), None);
        assert_eq!(packet(1, WIDE, &mut out), None);
        assert_eq!(packet(1, &PNG[..35], &mut out), None);
        assert_eq!(packet(0, PNG, &mut out), None);
        assert_eq!(packet(1, &vec![0; MAX_INPUT + 1], &mut out), None);
    }
}
