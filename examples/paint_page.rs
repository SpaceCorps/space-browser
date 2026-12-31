//! Local, deterministic SVG preview. No network, script or image loading.
use space_browser::{
    css, html,
    layout::{self, Scroll, Viewport},
};
use std::{
    fs::File,
    io::{self, Read},
    time::Instant,
};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .ok_or("usage: paint_page FILE [WIDTH HEIGHT [SCROLL_Y]]")?;
    let width = args
        .next()
        .map(|s| s.parse::<u32>())
        .transpose()?
        .unwrap_or(800);
    let height = args
        .next()
        .map(|s| s.parse::<u32>())
        .transpose()?
        .unwrap_or(600);
    let scroll = args
        .next()
        .map(|s| s.parse::<u32>())
        .transpose()?
        .unwrap_or(0);
    if args.next().is_some() {
        return Err("too many arguments".into());
    }
    let mut parser = html::Parser::new(html::Limits::default(), html::ScanMode::Auto)?;
    let mut file = File::open(path)?;
    let mut chunk = [0; 16 * 1024];
    let parse_start = Instant::now();
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        parser.push(&chunk[..n])?;
    }
    let doc = parser.finish()?;
    let parse_time = parse_start.elapsed();
    let style_start = Instant::now();
    let styles = css::compute(&doc, &[], css::Limits::default())?;
    let style_time = style_start.elapsed();
    let layout_start = Instant::now();
    let painting = layout::layout(
        &doc,
        &styles,
        Viewport { width, height },
        layout::Limits::default(),
    )?;
    let layout_time = layout_start.elapsed();
    let stats = painting.stats();
    let page = painting.page_size();
    let scroll = painting.clamp_scroll(Scroll { x: 0, y: scroll });
    eprintln!(
        "dom_nodes={} dom_payload_bytes={} parse_us={} style_us={} layout_us={} style_records_bytes={} style_index_bytes={} style_value_payload_bytes={} page={}x{} scroll_y={} visited={} blocks={} lines={} draw_items={} text_bytes={} retained_bytes={}",
        doc.nodes().len(),
        doc.payload_bytes(),
        parse_time.as_micros(),
        style_time.as_micros(),
        layout_time.as_micros(),
        styles.style_record_bytes(),
        styles.node_style_index_bytes(),
        styles.value_payload_bytes(),
        page.width,
        page.height,
        scroll.y,
        stats.visited_nodes,
        stats.blocks,
        stats.lines,
        stats.draw_items,
        stats.text_bytes,
        stats.retained_bytes
    );
    painting.write_svg(io::stdout().lock(), scroll)?;
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("paint_page: {error}");
        std::process::exit(1);
    }
}
