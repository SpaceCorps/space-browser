use space_browser_raster::*;

const PNG: &[u8] = include_bytes!("../fixtures/rgba.png");
const WEBP: &[u8] = include_bytes!("../fixtures/rgba.webp");
const JPEG: &[u8] = include_bytes!("../fixtures/baseline.jpg");
const RGBA: [u8; 16] = [
    255, 0, 0, 255, 0, 128, 255, 128, 0, 0, 0, 0, 255, 255, 255, 255,
];
fn default_limits() -> Limits {
    Limits::default()
}

#[test]
fn actual_png_and_webp_lossless_pixels_and_metadata() {
    for (format, bytes) in [(Format::Png, PNG), (Format::Webp, WEBP)] {
        let image = decode(format, bytes, default_limits()).unwrap();
        assert_eq!(
            (image.width(), image.height(), image.stride_bytes()),
            (2, 2, 8)
        );
        assert_eq!(image.rgba(), RGBA);
        assert_eq!(image.metadata().format, format);
        assert!(image.metadata().source_alpha && image.metadata().contains_transparency);
    }
    let palette = decode_mime(
        "image/png",
        include_bytes!("../fixtures/palette.png"),
        default_limits(),
    )
    .unwrap();
    assert_eq!(palette.rgba(), [255, 0, 0, 255, 0, 255, 0, 0]);
    assert!(palette.metadata().source_alpha);
    let gray = decode(
        Format::Png,
        include_bytes!("../fixtures/grayscale-alpha.png"),
        default_limits(),
    )
    .unwrap();
    assert_eq!(gray.rgba(), [123, 123, 123, 77]);
    let gray16 = decode(
        Format::Png,
        include_bytes!("../fixtures/gray16.png"),
        default_limits(),
    )
    .unwrap();
    assert_eq!(gray16.rgba(), [0xab, 0xab, 0xab, 255]);
}
#[test]
fn actual_baseline_progressive_grayscale_jpeg_and_lossy_webp() {
    for (format, bytes) in [
        (Format::Jpeg, JPEG),
        (
            Format::Jpeg,
            include_bytes!("../fixtures/progressive.jpg").as_slice(),
        ),
        (
            Format::Webp,
            include_bytes!("../fixtures/lossy.webp").as_slice(),
        ),
    ] {
        let img = decode(format, bytes, default_limits()).unwrap();
        assert_eq!((img.width(), img.height()), (8, 8));
        assert_eq!(img.rgba().len(), 8 * 8 * 4);
        for p in img.rgba().chunks_exact(4) {
            assert!(
                p[0].abs_diff(220) <= 8 && p[1].abs_diff(90) <= 8 && p[2].abs_diff(35) <= 8,
                "{format:?} {p:?}"
            );
            assert_eq!(p[3], 255);
        }
        assert!(!img.metadata().source_alpha && !img.metadata().contains_transparency);
    }
    let gray = decode(
        Format::Jpeg,
        include_bytes!("../fixtures/grayscale.jpg"),
        default_limits(),
    )
    .unwrap();
    for p in gray.rgba().chunks_exact(4) {
        assert!(p[0].abs_diff(144) <= 3);
        assert_eq!(p[0], p[1]);
        assert_eq!(p[0], p[2]);
        assert_eq!(p[3], 255);
    }
}
#[test]
fn rejects_unsupported_animated_mismatched_truncated_and_malformed() {
    assert_eq!(
        decode_mime(
            "image/svg+xml",
            b"<svg><script>alert(1)</script></svg>",
            default_limits()
        )
        .unwrap_err(),
        DecodeError::UnsupportedFormat
    );
    assert_eq!(
        decode_mime("image/gif", b"GIF89a", default_limits()).unwrap_err(),
        DecodeError::UnsupportedFormat
    );
    assert_eq!(
        decode(Format::Jpeg, PNG, default_limits()).unwrap_err(),
        DecodeError::FormatMismatch
    );
    for (format, bytes) in [
        (Format::Png, PNG),
        (Format::Webp, WEBP),
        (Format::Jpeg, JPEG),
    ] {
        assert!(decode(format, &bytes[..bytes.len() - 1], default_limits()).is_err());
        assert!(decode(format, b"garbage", default_limits()).is_err());
    }
    assert_eq!(
        decode(
            Format::Png,
            include_bytes!("../fixtures/animated.png"),
            default_limits()
        )
        .unwrap_err(),
        DecodeError::UnsupportedFeature
    );
    assert_eq!(
        decode(
            Format::Webp,
            include_bytes!("../fixtures/animated.webp"),
            default_limits()
        )
        .unwrap_err(),
        DecodeError::UnsupportedFeature
    );
    let mut broken = PNG.to_vec();
    broken[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        decode(Format::Png, &broken, default_limits()).unwrap_err(),
        DecodeError::InvalidData
    );
}
#[test]
fn bomb_headers_and_budgets_are_rejected_before_full_decode() {
    let mut png = PNG.to_vec();
    png[16..20].copy_from_slice(&10000u32.to_be_bytes());
    assert_eq!(
        decode(Format::Png, &png, default_limits()).unwrap_err(),
        DecodeError::Dimensions
    );
    png[16..20].copy_from_slice(&4096u32.to_be_bytes());
    png[20..24].copy_from_slice(&4096u32.to_be_bytes());
    assert_eq!(
        decode(Format::Png, &png, default_limits()).unwrap_err(),
        DecodeError::PixelLimit
    );
    let mut jpeg = JPEG.to_vec();
    let i = jpeg.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    jpeg[i + 7..i + 9].copy_from_slice(&10000u16.to_be_bytes());
    assert_eq!(
        decode(Format::Jpeg, &jpeg, default_limits()).unwrap_err(),
        DecodeError::Dimensions
    );
    // Synthetic RIFF/VP8X claims a huge canvas with no frame. Reject the declared dimensions first.
    let mut webp = Vec::new();
    webp.extend_from_slice(b"RIFF");
    webp.extend_from_slice(&22u32.to_le_bytes());
    webp.extend_from_slice(b"WEBPVP8X");
    webp.extend_from_slice(&10u32.to_le_bytes());
    webp.extend_from_slice(&[0, 0, 0, 0, 0xff, 0xff, 0x01, 0, 0, 0]);
    assert_eq!(
        decode(Format::Webp, &webp, default_limits()).unwrap_err(),
        DecodeError::Dimensions
    );
    assert_eq!(
        decode(
            Format::Png,
            PNG,
            Limits {
                input_bytes: PNG.len() - 1,
                ..default_limits()
            }
        )
        .unwrap_err(),
        DecodeError::InputLimit
    );
    assert_eq!(
        decode(
            Format::Png,
            PNG,
            Limits {
                rgba_bytes: 15,
                ..default_limits()
            }
        )
        .unwrap_err(),
        DecodeError::OutputLimit
    );
    assert_eq!(
        decode(
            Format::Png,
            PNG,
            Limits {
                working_bytes: PNG.len() + 16,
                ..default_limits()
            }
        )
        .unwrap_err(),
        DecodeError::WorkingLimit
    );
    assert_eq!(
        decode(
            Format::Jpeg,
            JPEG,
            Limits {
                working_bytes: 1000,
                ..default_limits()
            }
        )
        .unwrap_err(),
        DecodeError::WorkingLimit
    );
    assert_eq!(
        decode(
            Format::Webp,
            WEBP,
            Limits {
                working_bytes: 1000,
                ..default_limits()
            }
        )
        .unwrap_err(),
        DecodeError::WorkingLimit
    );
    assert_eq!(
        decode(
            Format::Png,
            PNG,
            Limits {
                max_width: HARD_MAX_DIMENSION + 1,
                ..default_limits()
            }
        )
        .unwrap_err(),
        DecodeError::InvalidLimits
    );
}
#[test]
fn deterministic_alpha_aware_bilinear_and_nearest_scaling() {
    let edge = decode(
        Format::Png,
        include_bytes!("../fixtures/alpha-edge.png"),
        default_limits(),
    )
    .unwrap();
    let shrunk = scale(&edge, 1, 1, Filter::Bilinear, default_limits()).unwrap();
    assert_eq!(shrunk.rgba(), [255, 0, 0, 128]); // hidden transparent blue never contaminates red
    assert_eq!(
        (
            shrunk.metadata().source_width,
            shrunk.metadata().source_height
        ),
        (2, 1)
    );
    let nearest = scale(&edge, 4, 1, Filter::Nearest, default_limits()).unwrap();
    assert_eq!(
        nearest.rgba(),
        [255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 0]
    );
    let first = scale(&edge, 7, 3, Filter::Bilinear, default_limits()).unwrap();
    let second = scale(&edge, 7, 3, Filter::Bilinear, default_limits()).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        scale(&edge, 0, 1, Filter::Nearest, default_limits()).unwrap_err(),
        DecodeError::Dimensions
    );
    assert_eq!(
        scale(
            &edge,
            4,
            1,
            Filter::Nearest,
            Limits {
                working_bytes: 23,
                ..default_limits()
            }
        )
        .unwrap_err(),
        DecodeError::WorkingLimit
    );
}
