use space_browser::html::{Document, Limits, NodeKind, Parser, ScanMode};
use std::{
    fs::File,
    hint::black_box,
    io::Read,
    process::ExitCode,
    time::{Duration, Instant},
};

fn capabilities() {
    println!("architecture={}", std::env::consts::ARCH);
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        println!("avx2={}", std::arch::is_x86_feature_detected!("avx2"));
        println!("avx512f={}", std::arch::is_x86_feature_detected!("avx512f"));
        println!(
            "scanner={}",
            if std::arch::is_x86_feature_detected!("avx2") {
                "avx2"
            } else {
                "scalar"
            }
        );
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    println!("scanner=scalar");
    println!("html_parser=streaming-subset");
}
fn usage() {
    println!("Space Browser: native Rust parsing foundation, not a browsing application yet.");
    println!("  space-browser --capabilities");
    println!("  space-browser --parse FILE [--chunk BYTES] [--scalar] [--tree]");
    println!("  space-browser --benchmark [--iterations N] [--sections N] [--chunk BYTES]");
}
fn number(
    args: &mut impl Iterator<Item = String>,
    flag: &str,
    min: usize,
    max: usize,
) -> Result<usize, String> {
    args.next()
        .ok_or_else(|| format!("{flag} requires a value"))?
        .parse::<usize>()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{flag} must be {min}..={max}"))
}
fn parse_reader(mut reader: impl Read, chunk: usize, mode: ScanMode) -> Result<Document, String> {
    let mut p = Parser::new(Limits::default(), mode).map_err(|e| e.to_string())?;
    let mut buffer = vec![0u8; chunk];
    loop {
        let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        p.push(&buffer[..n]).map_err(|e| e.to_string())?;
    }
    p.finish().map_err(|e| e.to_string())
}
fn summary(doc: &Document) {
    let s = doc.stats();
    println!(
        "input_bytes={} nodes={} tokens={} payload_bytes={} node_metadata_bytes={} tokenizer_recoveries={} tree_recoveries={} invalid_utf8={}",
        s.input_bytes,
        doc.nodes().len(),
        s.tokens,
        doc.payload_bytes(),
        std::mem::size_of_val(doc.nodes()),
        s.recoveries,
        doc.tree_recoveries(),
        s.invalid_utf8
    );
}
fn short(s: &str) -> String {
    let mut n = s.len().min(120);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    if n == s.len() {
        s.into()
    } else {
        format!("{}…", &s[..n])
    }
}
fn tree(doc: &Document) {
    for (i, node) in doc.nodes().iter().take(200).enumerate() {
        let value = match &node.kind {
            NodeKind::Document => "#document".into(),
            NodeKind::Doctype(d) => format!("<!doctype {}>", short(&d.name)),
            NodeKind::Element { name, attributes } => {
                format!("<{}> ({} attrs)", short(name), attributes.len())
            }
            NodeKind::Text(s) => format!("#text {:?}", short(s)),
            NodeKind::Comment(s) => format!("#comment {:?}", short(s)),
        };
        println!(
            "node={i} parent={:?} {value}",
            node.parent.map(|p| p.index())
        );
    }
    if doc.nodes().len() > 200 {
        println!("... {} additional nodes", doc.nodes().len() - 200);
    }
}
fn median(mut values: Vec<Duration>) -> Duration {
    values.sort();
    values[values.len() / 2]
}
fn throughput(bytes: usize, d: Duration) -> f64 {
    (bytes as f64 / 1048576.0) / d.as_secs_f64().max(1.0e-9)
}
fn fixture(sections: usize) -> Result<Vec<u8>, String> {
    let content = "<article class='card' data-status=\"ready\"><h2>Engine report &amp; data</h2><p>Unicode: Москва, 東京, 🛰️. A realistic paragraph with several ordinary words for the scanner and a longer section of contiguous text. </p><a href='?x=1&amp;y=2'>View &copy; report</a><!-- test --><ul><li>one<li>two</ul></article>\n";
    let size = sections
        .checked_mul(content.len())
        .and_then(|n| n.checked_add(160))
        .ok_or("fixture size overflow")?;
    if size > Limits::default().max_input_bytes {
        return Err("fixture exceeds parser input budget".into());
    }
    let mut html = String::with_capacity(size);
    html.push_str("<!doctype html><html><head><title>Space Browser &amp; measurements</title><style>.card { color: red; }</style></head><body>");
    for _ in 0..sections {
        html.push_str(content);
    }
    html.push_str("<script>if(a<3 && b>2){ /* raw text */ }</script></body></html>");
    Ok(html.into_bytes())
}
fn bench_run(bytes: &[u8], chunk: usize, mode: ScanMode) -> Result<(Document, Duration), String> {
    let start = Instant::now();
    let doc = parse_reader(black_box(bytes), chunk, mode)?;
    black_box(&doc);
    Ok((doc, start.elapsed()))
}
fn benchmark(iterations: usize, sections: usize, chunk: usize) -> Result<(), String> {
    let bytes = fixture(sections)?;
    let (a, _) = bench_run(&bytes, chunk, ScanMode::Auto)?;
    let (b, _) = bench_run(&bytes, chunk, ScanMode::Scalar)?;
    if a != b {
        return Err("automatic/scalar complete DOM mismatch".into());
    }
    println!(
        "benchmark=synthetic_streaming_html_parse_dom iterations={iterations} sections={sections} chunk_bytes={chunk}"
    );
    capabilities();
    summary(&a);
    let mut auto = Vec::with_capacity(iterations);
    let mut scalar = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let order = if i % 2 == 0 {
            [ScanMode::Auto, ScanMode::Scalar]
        } else {
            [ScanMode::Scalar, ScanMode::Auto]
        };
        for mode in order {
            let (doc, duration) = bench_run(&bytes, chunk, mode)?;
            if doc.nodes().len() != a.nodes().len() || doc.payload_bytes() != a.payload_bytes() {
                return Err("benchmark output changed".into());
            }
            match mode {
                ScanMode::Auto => auto.push(duration),
                ScanMode::Scalar => scalar.push(duration),
            }
        }
    }
    let samples = |times: &[Duration]| {
        times
            .iter()
            .map(|d| format!("{:.3}", d.as_secs_f64() * 1000.0))
            .collect::<Vec<_>>()
            .join(",")
    };
    println!("auto_samples_ms={}", samples(&auto));
    println!("scalar_samples_ms={}", samples(&scalar));
    let a = median(auto);
    let s = median(scalar);
    println!(
        "auto_median_ms={:.3} auto_mib_per_second={:.2}",
        a.as_secs_f64() * 1000.0,
        throughput(bytes.len(), a)
    );
    println!(
        "scalar_median_ms={:.3} scalar_mib_per_second={:.2}",
        s.as_secs_f64() * 1000.0,
        throughput(bytes.len(), s)
    );
    println!(
        "scalar_over_auto_ratio={:.3} identical_dom=true",
        s.as_secs_f64() / a.as_secs_f64().max(1.0e-9)
    );
    println!(
        "Measurement covers UTF-8 preprocessing, tokenization and DOM allocation; logical payload/metadata are not RSS. No rendering, networking, scripting or complete-browser comparison."
    );
    Ok(())
}
fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None | Some("--help") | Some("-h") => {
            usage();
            Ok(())
        }
        Some("--capabilities") => {
            if args.next().is_some() {
                return Err("unexpected capability argument".into());
            }
            capabilities();
            Ok(())
        }
        Some("--parse") => {
            let file = args.next().ok_or("--parse requires FILE")?;
            let mut chunk = 16 * 1024;
            let mut mode = ScanMode::Auto;
            let mut print_tree = false;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--chunk" => chunk = number(&mut args, &flag, 1, 1024 * 1024)?,
                    "--scalar" => mode = ScanMode::Scalar,
                    "--tree" => print_tree = true,
                    _ => return Err(format!("unknown parse option {flag}")),
                }
            }
            let doc = parse_reader(
                File::open(&file).map_err(|e| format!("{file}: {e}"))?,
                chunk,
                mode,
            )?;
            summary(&doc);
            if print_tree {
                tree(&doc);
            }
            Ok(())
        }
        Some("--benchmark") | Some("--bench") => {
            let mut iterations = 9;
            let mut sections = 2000;
            let mut chunk = 16 * 1024;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--iterations" => iterations = number(&mut args, &flag, 1, 100)?,
                    "--sections" => sections = number(&mut args, &flag, 1, 50_000)?,
                    "--chunk" => chunk = number(&mut args, &flag, 1, 1024 * 1024)?,
                    _ => return Err(format!("unknown benchmark option {flag}")),
                }
            }
            benchmark(iterations, sections, chunk)
        }
        Some(other) => Err(format!("unknown option {other}; use --help")),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("space-browser: {e}");
            ExitCode::FAILURE
        }
    }
}
