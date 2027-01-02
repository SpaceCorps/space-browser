//! Fixed offline core layout and SVG-command serialization benchmark.
//! No native window, network, JavaScript, or pixel painting.
use space_browser::{
    css::{self, AuthorSheetCache, CacheLimits, CacheOptions, CacheScope, MediaViewport, Property},
    html::{self, Document, NodeId, ScanMode},
    layout::{self, DisplayList, DrawKind, Scroll, Viewport},
};
use std::hint::black_box;
use std::io::{self, Write};
use std::time::Instant;

const ITERATIONS: usize = 64;
const SVG_MAX_BYTES: usize = 4 * 1024 * 1024;
const FIXTURES: [(&str, &[u8]); 4] = [
    ("home", include_bytes!("../native_shell/fixtures/home.html")),
    ("layout", include_bytes!("../native_shell/fixtures/layout.html")),
    ("guide", include_bytes!("../native_shell/fixtures/guide.html")),
    ("layout-pilot", include_bytes!("../fixtures/layout-pilot.html")),
];
const VIEWPORTS: [(u32, u32); 3] = [(411, 587), (731, 587), (1180, 680)];

fn repeat_styles(doc: &Document, expected: &css::StyleTable, actual: &css::StyleTable) {
    assert_eq!(expected.stats(), actual.stats());
    assert_eq!(expected.style_record_bytes(), actual.style_record_bytes());
    assert_eq!(
        expected.node_style_index_bytes(),
        actual.node_style_index_bytes()
    );
    assert_eq!(expected.value_payload_bytes(), actual.value_payload_bytes());
    for i in 0..doc.nodes().len() {
        let id = NodeId::from_index(i as u32).unwrap();
        assert_eq!(expected.style_id(id), actual.style_id(id));
        for &property in Property::ALL {
            assert_eq!(
                expected.get(id, property),
                actual.get(id, property),
                "node={i} property={property:?}"
            );
        }
    }
}

fn repeat_layout(expected: &DisplayList, actual: &DisplayList) {
    assert_eq!(expected.viewport(), actual.viewport());
    assert_eq!(expected.page_size(), actual.page_size());
    assert_eq!(expected.stats(), actual.stats());
    assert_eq!(expected.commands(), actual.commands());
    for command in expected.commands() {
        let range = match command.kind {
            DrawKind::Text { content, .. } => Some(content),
            DrawKind::GradientText { content, owner, .. } => {
                assert_eq!(expected.gradient(owner), actual.gradient(owner));
                Some(content)
            }
            DrawKind::ImagePlaceholder { alt, .. } => Some(alt),
            DrawKind::Fill(_) => {
                assert_eq!(
                    expected.rounded_background(command),
                    actual.rounded_background(command),
                );
                None
            }
        };
        if let Some(range) = range {
            assert_eq!(expected.text(range), actual.text(range));
        }
    }
}

// Limit serialized logical bytes per view. This is not an allocator or RSS cap.
#[derive(Default)]
struct SvgBuffer(Vec<u8>);
impl Write for SvgBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self
            .0
            .len()
            .checked_add(bytes.len())
            .is_none_or(|n| n > SVG_MAX_BYTES)
        {
            return Err(io::Error::other("benchmark SVG byte cap"));
        }
        self.0
            .try_reserve(bytes.len())
            .map_err(|_| io::Error::other("benchmark SVG allocation"))?;
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn svg_pair(list: &DisplayList) -> (Vec<u8>, Vec<u8>) {
    let mut top = SvgBuffer::default();
    let mut bottom = SvgBuffer::default();
    list.write_svg(&mut top, Scroll::default()).unwrap();
    let bottom_scroll = list.clamp_scroll(Scroll { x: 0, y: u32::MAX });
    list.write_svg(&mut bottom, bottom_scroll).unwrap();
    (top.0, bottom.0)
}

// Noncryptographic repeatability receipt for the exact SVG byte stream.
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn timings(label: &str, values: &mut [u128; ITERATIONS]) {
    values.sort_unstable();
    println!(
        "  phase={label} min_ns={} median_ns={} max_ns={}",
        values[0],
        (values[ITERATIONS / 2 - 1] + values[ITERATIONS / 2]) / 2,
        values[ITERATIONS - 1]
    );
}

fn main() {
    println!("benchmark=offline-core-layout-v2 iterations={ITERATIONS} measurer=deterministic-fallback");
    let style_limits = css::Limits::default();
    let cache_limits = CacheLimits::default();
    let layout_limits = layout::Limits::default();
    println!("style_limits={style_limits:?} cache_limits={cache_limits:?} layout_limits={layout_limits:?} svg_max_bytes_per_view={SVG_MAX_BYTES}");
    for (name, bytes) in FIXTURES {
        let doc = html::parse(bytes, html::Limits::default(), ScanMode::Auto).unwrap();
        assert!(doc.validate_links());
        let scope = CacheScope::new("local:static-layout-bench", name, "offline-v2").unwrap();
        let mut cache = AuthorSheetCache::new(cache_limits).unwrap();
        for (case_index, (width, height)) in VIEWPORTS.into_iter().enumerate() {
            let viewport = Viewport { width, height };
            let media = MediaViewport { width, height };
            let base_style =
                css::compute_with_viewport(&doc, &[], style_limits, media).unwrap();
            let compute_cached = |cache: &mut AuthorSheetCache| {
                cache
                    .compute_linked_with_options(
                        &scope,
                        black_box(&doc),
                        &[],
                        &[],
                        CacheOptions {
                            limits: style_limits,
                            viewport: Some(media),
                            cancel: None,
                        },
                    )
                    .unwrap()
            };
            let primed = compute_cached(&mut cache);
            repeat_styles(&doc, &base_style, &primed);
            let baseline = layout::layout(&doc, &base_style, viewport, layout_limits).unwrap();
            let primed_layout = layout::layout(&doc, &primed, viewport, layout_limits).unwrap();
            repeat_layout(&baseline, &primed_layout);
            drop(primed_layout);
            drop(primed);
            let original_svg = svg_pair(&baseline);
            assert!(!baseline.commands().is_empty());
            assert!(baseline.stats().retained_bytes <= layout_limits.max_retained_bytes);
            let mut uncached_ns = [0; ITERATIONS];
            let mut cached_ns = [0; ITERATIONS];
            let mut layout_ns = [0; ITERATIONS];
            let mut svg_ns = [0; ITERATIONS];
            for index in 0..ITERATIONS {
                // Alternate order; equality checks and destruction are outside
                // measured intervals. A cache hit still performs actual DOM cascade.
                for cached in [index % 2 == 0, index % 2 != 0] {
                    let start = Instant::now();
                    let style = if cached {
                        black_box(compute_cached(&mut cache))
                    } else {
                        black_box(
                            css::compute_with_viewport(
                                black_box(&doc),
                                &[],
                                style_limits,
                                media,
                            )
                            .unwrap(),
                        )
                    };
                    let elapsed = start.elapsed().as_nanos();
                    if cached {
                        cached_ns[index] = elapsed;
                    } else {
                        uncached_ns[index] = elapsed;
                    }
                    repeat_styles(&doc, &base_style, &style);
                }
                let start = Instant::now();
                let result = black_box(
                    layout::layout(
                        black_box(&doc),
                        black_box(&base_style),
                        viewport,
                        layout_limits,
                    )
                    .unwrap(),
                );
                layout_ns[index] = start.elapsed().as_nanos();
                repeat_layout(&baseline, &result);
                drop(result);
                let start = Instant::now();
                let svg = black_box(svg_pair(black_box(&baseline)));
                svg_ns[index] = start.elapsed().as_nanos();
                assert_eq!(svg, original_svg);
            }
            let stats = baseline.stats();
            let page = baseline.page_size();
            let style_stats = base_style.stats();
            let cache_stats = cache.stats();
            // The same scope/raw source but new viewport must never reuse the
            // previous viewport's sheet; each fixture retains three exact keys.
            assert_eq!(cache_stats.misses, (case_index + 1) as u64);
            assert_eq!(cache_stats.hits, ((case_index + 1) * ITERATIONS) as u64);
            assert_eq!(cache_stats.bypasses, 0);
            assert_eq!(cache_stats.evictions, 0);
            assert_eq!(cache_stats.entries, case_index + 1);
            assert!(cache_stats.entries <= cache_limits.entries);
            assert!(cache_stats.retained_source_bytes <= cache_limits.max_source_bytes);
            assert!(cache_stats.retained_cost <= cache_limits.max_retained_cost);
            println!(
                "fixture={name} fixture_bytes={} fixture_fnv={:016x} viewport={}x{} page={}x{} commands={} text_bytes={} output_arena_retained_bytes={} visited_nodes={} visible_top={} visible_bottom={} svg_top_bytes={} svg_top_fnv={:016x} svg_bottom_bytes={} svg_bottom_fnv={:016x}",
                bytes.len(),
                fnv1a64(bytes),
                width,
                height,
                page.width,
                page.height,
                baseline.commands().len(),
                stats.text_bytes,
                stats.retained_bytes,
                stats.visited_nodes,
                baseline.visible(Scroll::default()).count(),
                baseline.visible(Scroll { x: 0, y: u32::MAX }).count(),
                original_svg.0.len(),
                fnv1a64(&original_svg.0),
                original_svg.1.len(),
                fnv1a64(&original_svg.1),
            );
            println!(
                "  dom_nodes={} dom_payload_bytes={} style_record_bytes={} style_index_bytes={} style_value_payload_bytes={} style_match_work={} cache_hits={} cache_misses={} cache_entries={} cache_retained_source_bytes={} cache_retained_cost={} cache_parsed_source_bytes={} cache_reused_source_bytes={}",
                doc.nodes().len(),
                doc.payload_bytes(),
                base_style.style_record_bytes(),
                base_style.node_style_index_bytes(),
                base_style.value_payload_bytes(),
                style_stats.match_work,
                cache_stats.hits,
                cache_stats.misses,
                cache_stats.entries,
                cache_stats.retained_source_bytes,
                cache_stats.retained_cost,
                cache_stats.parsed_source_bytes,
                cache_stats.reused_source_bytes,
            );
            timings("cascade_uncached", &mut uncached_ns);
            timings("cascade_prepared_sheet_hit", &mut cached_ns);
            timings("layout_from_precomputed_styles", &mut layout_ns);
            timings("svg_serialization_top_bottom", &mut svg_ns);
        }
    }
}
