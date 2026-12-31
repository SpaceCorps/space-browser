//! Reproducible original CSS-heavy page fixture; measured prepared-sheet reuse only.
use space_browser::{
    css::{self, AuthorSheetCache, CacheScope},
    html::{self, ScanMode},
};
use std::{fmt::Write, hint::black_box, time::Instant};
fn main() {
    let mut stylesheet = String::new();
    for i in 0..1800 {
        writeln!(stylesheet,".theme-{i} .card[data-state='ready'] > .label {{ color: #{:06x}; margin: {}px {}px; font-size: {}px; background-color: currentColor; }}",(i*7919)%0xffffff, i%8+1, i%12+1,12+i%8).unwrap();
    }
    stylesheet.push_str("body{color:navy} .card{padding:10px;border:1px solid currentColor}.label{font-weight:bold}.active .label{color:green!important}");
    let docs:Vec<_>=(0..4).map(|id|{let mut markup=String::from("<main><h1>Original Space Browser catalog fixture</h1>");for i in 0..120{writeln!(markup,"<section class='theme-{} {}'><article class='card' data-state='ready' style='width:{}px'><span class='label'>Project {} edition {id}</span></article></section>",i%1800,if (i+id)%11==0{"active"}else{""},160+(i+id)%40,i).unwrap();}markup.push_str("</main>");html::parse(markup.as_bytes(),html::Limits::default(),ScanMode::Auto).unwrap()}).collect();
    let scope = CacheScope::new(
        "local:benchmark",
        "local:benchmark",
        "original-css-fixture-v1",
    )
    .unwrap();
    let limits = css::Limits::default();
    let extra = [stylesheet.as_str()];
    let mut cache = AuthorSheetCache::default();
    let first = cache
        .compute(&scope, &docs[0], &extra, limits, None)
        .unwrap();
    let n = 32usize;
    let start = Instant::now();
    let mut count = 0usize;
    for i in 0..n {
        let style =
            css::compute(black_box(&docs[i % docs.len()]), black_box(&extra), limits).unwrap();
        count += style.stats().styled_elements;
        black_box(style);
    }
    let baseline = start.elapsed();
    let start = Instant::now();
    let mut cached_count = 0usize;
    for i in 0..n {
        let style = cache
            .compute(
                &scope,
                black_box(&docs[i % docs.len()]),
                black_box(&extra),
                limits,
                None,
            )
            .unwrap();
        cached_count += style.stats().styled_elements;
        black_box(style);
    }
    let cached = start.elapsed();
    assert_eq!(count, cached_count);
    let s = cache.stats();
    assert_eq!(s.hits, n as u64);
    println!(
        "fixture_css_bytes={} rules={} selectors={} docs={} elements_per_doc={} iterations={} baseline_ms={:.3} cached_ms={:.3} hits={} misses={} parsed_author_bytes={} reused_author_bytes={} retained_cost={}",
        stylesheet.len(),
        first.stats().rules,
        first.stats().selectors,
        docs.len(),
        first.stats().styled_elements,
        n,
        baseline.as_secs_f64() * 1000.,
        cached.as_secs_f64() * 1000.,
        s.hits,
        s.misses,
        s.parsed_source_bytes,
        s.reused_source_bytes,
        s.retained_cost
    );
}
