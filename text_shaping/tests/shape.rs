use space_browser_text_shaping::*;
use std::{path::PathBuf, sync::Arc};

// A real licensed test font is supplied explicitly by CI. No fallback to personal/installed
// proprietary fonts and no silent skip; a missing fixture means this integration test fails.
fn font() -> Vec<u8> {
    let path = PathBuf::from(
        std::env::var_os("SHAPING_TEST_FONT")
            .expect("set SHAPING_TEST_FONT to approved DejaVu Sans fixture"),
    );
    assert!(std::fs::metadata(&path).unwrap().len() <= HARD_MAX_FONT_BYTES as u64);
    std::fs::read(path).expect("approved test font readable")
}
fn face() -> Shaper {
    Shaper::new(font(), 0, Limits::default()).unwrap()
}
fn clusters_valid(text: &str, paragraph: &ShapedParagraph) {
    for glyph in &paragraph.glyphs {
        assert!((glyph.cluster as usize) < text.len());
        assert!(text.is_char_boundary(glyph.cluster as usize));
        assert!(glyph.id < u32::from(paragraph.metrics.glyph_count));
    }
    for run in &paragraph.runs {
        assert!(run.input_start < run.input_end);
        assert!(text.is_char_boundary(run.input_start as usize));
        assert!(text.is_char_boundary(run.input_end as usize));
        let glyphs = &paragraph.glyphs[run.glyph_start as usize..run.glyph_end as usize];
        assert!(
            glyphs
                .iter()
                .all(|g| g.cluster >= run.input_start && g.cluster < run.input_end)
        );
        assert!(
            glyphs
                .windows(2)
                .all(|pair| if run.direction == Direction::Ltr {
                    pair[0].cluster <= pair[1].cluster
                } else {
                    pair[0].cluster >= pair[1].cluster
                })
        );
    }
}
#[test]
fn actual_latin_glyphs_ligature_combining_marks_and_metrics() {
    let mut font = face();
    let latin = font.shape("office", Options::default()).unwrap();
    assert_eq!(latin.direction, Direction::Ltr);
    assert_eq!(latin.missing_glyphs, 0);
    assert!(
        latin.glyphs.len() < "office".chars().count(),
        "DejaVu Sans default ffi ligature must shape"
    );
    assert!(latin.advance_x_64 > 0);
    assert!(latin.metrics.ascent_64 > 0);
    assert!(latin.metrics.descent_64 < 0);
    assert!(latin.metrics.units_per_em > 0);
    clusters_valid("office", &latin);
    let combining = font.shape("x\u{0301}", Options::default()).unwrap();
    let plain = font.shape("x", Options::default()).unwrap();
    assert_eq!(combining.missing_glyphs, 0);
    assert!(combining.glyphs.iter().all(|g| g.cluster == 0));
    assert!(combining.glyphs.iter().any(|g| g.px_64.x_advance == 0));
    assert!(
        combining
            .glyphs
            .iter()
            .any(|g| g.design.x_offset != 0 || g.design.y_offset != 0)
    );
    assert_eq!(combining.advance_x_64, plain.advance_x_64);
    clusters_valid("x\u{0301}", &combining);
    let composed = font.shape("á", Options::default()).unwrap();
    let decomposed = font.shape("a\u{0301}", Options::default()).unwrap();
    assert_eq!(
        composed.glyphs.iter().map(|g| g.id).collect::<Vec<_>>(),
        decomposed.glyphs.iter().map(|g| g.id).collect::<Vec<_>>()
    );
}
#[test]
fn actual_arabic_hebrew_visual_order_and_mixed_script_clusters() {
    let mut font = face();
    let text = "سلام";
    let ar = font
        .shape(
            text,
            Options {
                language: Some("ar".into()),
                ..Options::default()
            },
        )
        .unwrap();
    assert_eq!(ar.direction, Direction::Rtl);
    assert_eq!(ar.missing_glyphs, 0);
    assert_ne!(ar.advance_x_64, 0);
    assert!(
        ar.runs
            .iter()
            .any(|r| r.direction == Direction::Rtl && r.script == "Arab")
    );
    assert!(
        ar.glyphs.len() < text.chars().count(),
        "Arabic lam-alef shaping is expected in the test font"
    );
    clusters_valid(text, &ar);
    let mixed_text = "abc אבג 123";
    let mixed = font.shape(mixed_text, Options::default()).unwrap();
    assert_eq!(mixed.direction, Direction::Ltr);
    assert_eq!(mixed.missing_glyphs, 0);
    assert!(mixed.runs.iter().any(|r| r.direction == Direction::Ltr));
    assert!(
        mixed
            .runs
            .iter()
            .any(|r| r.direction == Direction::Rtl && r.script == "Hebr")
    );
    assert!(
        mixed
            .runs
            .windows(2)
            .any(|p| p[0].input_start > p[1].input_start)
    );
    clusters_valid(mixed_text, &mixed);
    let scripts = "a\u{0301}ΩЖ";
    let shaped = font.shape(scripts, Options::default()).unwrap();
    assert_eq!(
        shaped.runs.iter().map(|r| r.script).collect::<Vec<_>>(),
        ["Latn", "Grek", "Cyrl"]
    );
    assert_eq!(shaped.runs[0].input_end, 3);
    clusters_valid(scripts, &shaped);
    let override_rtl = font
        .shape(
            "abc",
            Options {
                base: BaseDirection::Rtl,
                ..Options::default()
            },
        )
        .unwrap();
    assert_eq!(override_rtl.direction, Direction::Rtl);
}
#[test]
fn fixed_point_measurement_and_missing_glyphs_are_truthful() {
    let mut font = face();
    let a = font.shape("Hello", Options::default()).unwrap();
    let b = font
        .shape(
            "Hello",
            Options {
                size_64: 32 * 64,
                ..Options::default()
            },
        )
        .unwrap();
    assert_eq!(
        a.glyphs
            .iter()
            .map(|g| (g.id, g.design))
            .collect::<Vec<_>>(),
        b.glyphs
            .iter()
            .map(|g| (g.id, g.design))
            .collect::<Vec<_>>()
    );
    assert!((b.advance_x_64 - 2 * a.advance_x_64).abs() <= a.glyphs.len() as i64);
    let missing = font.shape("\u{10fffd}", Options::default()).unwrap();
    assert!(missing.missing_glyphs > 0);
    assert!(missing.glyphs.iter().any(|g| g.id == 0));
    let empty = font.shape("", Options::default()).unwrap();
    assert!(empty.glyphs.is_empty());
    assert_eq!(empty.advance_x_64, 0);
}
#[test]
fn bounded_cache_hit_eviction_and_clear_are_deterministic() {
    let mut font = Shaper::new(
        font(),
        0,
        Limits {
            cache_entries: 2,
            cache_bytes: 4096,
            ..Limits::default()
        },
    )
    .unwrap();
    let a = font.shape("a", Options::default()).unwrap();
    let b = font.shape("b", Options::default()).unwrap();
    assert!(Arc::ptr_eq(
        &a,
        &font.shape("a", Options::default()).unwrap()
    ));
    let c = font.shape("c", Options::default()).unwrap();
    assert!(!c.glyphs.is_empty());
    assert!(Arc::ptr_eq(
        &a,
        &font.shape("a", Options::default()).unwrap()
    ));
    let new_b = font.shape("b", Options::default()).unwrap();
    assert!(!Arc::ptr_eq(&b, &new_b));
    assert_eq!(*b, *new_b);
    let stats = font.cache_stats();
    assert!(stats.hits >= 2);
    assert!(stats.evictions >= 1);
    assert!(stats.entries <= 2 && stats.charged_bytes <= 4096);
    font.clear_cache();
    assert_eq!(font.cache_stats().entries, 0);
    assert_eq!(font.cache_stats().charged_bytes, 0);
    let mut uncached = Shaper::new(
        self::font(),
        0,
        Limits {
            cache_bytes: 1,
            ..Limits::default()
        },
    )
    .unwrap();
    let a = uncached.shape("a", Options::default()).unwrap();
    let b = uncached.shape("a", Options::default()).unwrap();
    assert_eq!(*a, *b);
    assert!(!Arc::ptr_eq(&a, &b));
    assert_eq!(uncached.cache_stats().entries, 0);
}
#[test]
fn byte_font_run_glyph_and_output_limits_fail_closed() {
    let bytes = font();
    let len = bytes.len();
    assert!(matches!(
        Shaper::new(
            bytes.clone(),
            0,
            Limits {
                font_bytes: len - 1,
                ..Limits::default()
            }
        ),
        Err(Error::FontBytes)
    ));
    assert!(matches!(
        Shaper::new(bytes.clone(), 1, Limits::default()),
        Err(Error::FaceIndex)
    ));
    let mut malformed = bytes.clone();
    malformed[4..6].copy_from_slice(&u16::MAX.to_be_bytes());
    assert!(matches!(
        Shaper::new(malformed, 0, Limits::default()),
        Err(Error::InvalidFont)
    ));
    let mut malformed = bytes.clone();
    malformed[20..24].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(matches!(
        Shaper::new(malformed, 0, Limits::default()),
        Err(Error::InvalidFont)
    ));
    for (limits, text, expected) in [
        (
            Limits {
                text_bytes: 3,
                ..Limits::default()
            },
            "abcd",
            Error::TextBytes,
        ),
        (
            Limits {
                scalars: 1,
                ..Limits::default()
            },
            "ab",
            Error::ScalarLimit,
        ),
        (
            Limits {
                run_scalars: 1,
                ..Limits::default()
            },
            "ab",
            Error::RunScalarLimit,
        ),
        (
            Limits {
                runs: 1,
                ..Limits::default()
            },
            "aΩ",
            Error::RunLimit,
        ),
        (
            Limits {
                glyphs: 1,
                ..Limits::default()
            },
            "ab",
            Error::GlyphLimit,
        ),
        (
            Limits {
                output_bytes: 1,
                ..Limits::default()
            },
            "a",
            Error::OutputLimit,
        ),
    ] {
        let mut shaper = Shaper::new(bytes.clone(), 0, limits).unwrap();
        assert_eq!(
            shaper.shape(text, Options::default()).unwrap_err(),
            expected
        );
    }
    let mut shaper = Shaper::new(bytes, 0, Limits::default()).unwrap();
    assert_eq!(
        shaper.shape("a\nb", Options::default()).unwrap_err(),
        Error::ParagraphBreak
    );
    assert_eq!(
        shaper
            .shape(
                "a",
                Options {
                    size_64: 0,
                    ..Options::default()
                }
            )
            .unwrap_err(),
        Error::InvalidSize
    );
    assert_eq!(
        shaper
            .shape(
                "a",
                Options {
                    language: Some("en us".into()),
                    ..Options::default()
                }
            )
            .unwrap_err(),
        Error::InvalidLanguage
    );
}

#[test]
fn actual_page_display_list_uses_same_shape_as_raster_coverage() {
    use space_browser::{
        html,
        layout::{self, DrawKind, Rect, TextMeasure, Unstyled, Viewport},
    };
    use space_browser_text_shaping::raster_face::{RasterBudget, RasterError, RasterFace};
    let face = RasterFace::new(font(), Limits::default()).unwrap();
    let text = "office x́ שלום سلام";
    let doc = html::parse(
        format!("<p>{text}</p>").as_bytes(),
        html::Limits::default(),
        html::ScanMode::Scalar,
    )
    .unwrap();
    let out = layout::layout_with_measurer(
        &doc,
        &Unstyled,
        Viewport {
            width: 500,
            height: 120,
        },
        layout::Limits::default(),
        &face,
    )
    .unwrap();
    let mut runs = out.commands().iter().filter_map(|c| match c.kind {
        DrawKind::Text {
            content, font_px, ..
        } => Some((out.text(content).unwrap(), font_px, c.rect)),
        _ => None,
    });
    let (render_text, font_px, rect) = runs.next().unwrap();
    assert_eq!(render_text, text);
    assert!(runs.next().is_none());
    assert_eq!(rect.width, face.width(text, font_px).unwrap());
    let shaped = face.shape(text, font_px).unwrap();
    assert!(shaped.runs.iter().any(|r| r.direction == Direction::Rtl));
    assert!(shaped.glyphs.len() < text.chars().count());
    assert!(shaped.glyphs.iter().any(|g| g.px_64.x_advance == 0));
    let before = face.cache_stats().hits;
    let clip = Rect {
        x: 0,
        y: 0,
        width: 500,
        height: 120,
    };
    let mut b = RasterBudget {
        glyphs: 4096,
        coverage_pixels: 1_000_000,
    };
    let mut pixels = std::collections::BTreeMap::new();
    let count = face
        .draw(
            text,
            font_px,
            1.,
            (rect.x as f32, rect.y as f32),
            clip,
            &mut b,
            |x, y, c| {
                assert!(x >= 0 && x < 500 && y >= 0 && y < 120);
                let c = (c.clamp(0., 1.) * 255.).round() as u16;
                *pixels.entry((x, y)).or_insert(0u16) += c;
            },
        )
        .unwrap();
    assert_eq!(count, shaped.glyphs.len());
    assert!(pixels.len() > 100);
    assert!(face.cache_stats().hits > before);
    assert_eq!(b.glyphs, 4096 - count);
    let mut again = std::collections::BTreeMap::new();
    face.draw(
        text,
        font_px,
        1.,
        (rect.x as f32, rect.y as f32),
        clip,
        &mut RasterBudget {
            glyphs: 4096,
            coverage_pixels: 1_000_000,
        },
        |x, y, c| {
            *again.entry((x, y)).or_insert(0u16) += (c.clamp(0., 1.) * 255.).round() as u16;
        },
    )
    .unwrap();
    assert_eq!(pixels, again);
    assert_eq!(
        face.draw(
            text,
            font_px,
            1.,
            (0., 0.),
            clip,
            &mut RasterBudget {
                glyphs: 1,
                coverage_pixels: 1_000_000
            },
            |_, _, _| panic!("over budget")
        ),
        Err(RasterError::Budget)
    );
    assert_eq!(
        face.draw(
            "office",
            font_px,
            1.,
            (0., 0.),
            clip,
            &mut RasterBudget {
                glyphs: 10,
                coverage_pixels: 0
            },
            |_, _, _| panic!("over budget")
        ),
        Err(RasterError::Budget)
    );
}

#[test]
fn actual_font_wrapping_does_not_split_combining_clusters_or_guess_width() {
    use space_browser::{
        html,
        layout::{self, DrawKind, TextMeasure, Unstyled, Viewport},
    };
    use space_browser_text_shaping::raster_face::RasterFace;
    let face = RasterFace::new(font(), Limits::default()).unwrap();
    let word = "office";
    let width = face.width(word, 16).unwrap();
    let markup = format!("<p>{word} {word} x́</p>");
    let doc = html::parse(
        markup.as_bytes(),
        html::Limits::default(),
        html::ScanMode::Scalar,
    )
    .unwrap();
    let display = layout::layout_with_measurer(
        &doc,
        &Unstyled,
        Viewport {
            width: width + 16,
            height: 150,
        },
        layout::Limits::default(),
        &face,
    )
    .unwrap();
    let runs = display
        .commands()
        .iter()
        .filter_map(|c| match c.kind {
            DrawKind::Text {
                content, font_px, ..
            } => Some((display.text(content).unwrap(), font_px, c.rect)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        runs.iter().map(|r| r.0).collect::<Vec<_>>(),
        [word, word, "x́"]
    );
    assert!(runs.windows(2).all(|pair| pair[0].2.y < pair[1].2.y));
    for (text, size, rect) in runs {
        assert_eq!(rect.width, face.width(text, size).unwrap());
    }
    let long = html::parse(
        format!("<p>{}</p>", "a".repeat(4097)).as_bytes(),
        html::Limits::default(),
        html::ScanMode::Scalar,
    )
    .unwrap();
    assert!(
        layout::layout_with_measurer(
            &long,
            &Unstyled,
            Viewport {
                width: 500,
                height: 150
            },
            layout::Limits::default(),
            &face
        )
        .is_err()
    );
}
