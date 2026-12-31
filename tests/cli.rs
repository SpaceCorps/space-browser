use std::{path::PathBuf, process::Command};

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_space-browser"))
        .args(args)
        .current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")))
        .output()
        .expect("native CLI must launch")
}

#[test]
fn actual_cli_parses_local_fixture_identically_and_reports_missing_input() {
    let a = cli(&["--parse", "fixtures/parser-pilot.html", "--chunk", "1"]);
    let b = cli(&[
        "--parse",
        "fixtures/parser-pilot.html",
        "--chunk",
        "7",
        "--scalar",
    ]);
    assert!(a.status.success() && b.status.success());
    assert_eq!(a.stdout, b.stdout);
    let summary = String::from_utf8(a.stdout).unwrap();
    assert!(summary.contains("nodes=48") && summary.contains("invalid_utf8=0"));
    let bad = cli(&["--parse", "fixtures/nonexistent.html"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("nonexistent.html"));
    assert!(cli(&["--capabilities"]).status.success());
}
#[test]
fn benchmark_entry_point_reports_equal_dom_and_raw_samples() {
    let run = cli(&[
        "--benchmark",
        "--iterations",
        "1",
        "--sections",
        "3",
        "--chunk",
        "5",
    ]);
    assert!(run.status.success(), "{:?}", run.stderr);
    let out = String::from_utf8(run.stdout).unwrap();
    assert!(out.contains("identical_dom=true"));
    assert!(out.contains("auto_samples_ms=") && out.contains("scalar_samples_ms="));
    assert!(out.contains("No rendering, networking, scripting or complete-browser comparison."));
}

#[test]
fn actual_css_style_cli_inspects_important_inline_and_local_sheet() {
    let source =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/css-pilot.html"))
            .unwrap();
    let doc = space_browser::html::parse(
        &source,
        space_browser::html::Limits::default(),
        space_browser::html::ScanMode::Scalar,
    )
    .unwrap();
    let index=doc.nodes().iter().position(|node|matches!(&node.kind,space_browser::html::NodeKind::Element{attributes,..} if attributes.iter().any(|a|a.name=="id"&&a.value=="priority"))).unwrap().to_string();
    let a = cli(&[
        "--style",
        "fixtures/css-pilot.html",
        "--css",
        "fixtures/css-pilot.css",
        "--chunk",
        "1",
        "--node",
        &index,
    ]);
    let b = cli(&[
        "--style",
        "fixtures/css-pilot.html",
        "--css",
        "fixtures/css-pilot.css",
        "--chunk",
        "7",
        "--scalar",
        "--node",
        &index,
    ]);
    assert!(
        a.status.success() && b.status.success(),
        "{:?} {:?}",
        a.stderr,
        b.stderr
    );
    assert_eq!(a.stdout, b.stdout);
    let output = String::from_utf8(a.stdout).unwrap();
    assert!(output.contains("color=\"purple\""));
    assert!(output.contains("font-weight=\"bold\""));
    assert!(output.contains("margin-left=\"8px\""));
    assert!(output.contains("font-family=\"\\\"Space Sans\\\", serif\""));
    let bad = cli(&["--style", "fixtures/css-pilot.html", "--node", "0"]);
    assert!(!bad.status.success());
}
#[test]
fn style_benchmark_cli_reports_structural_index_and_shared_records() {
    let run = cli(&[
        "--style-benchmark",
        "--iterations",
        "1",
        "--sections",
        "3",
        "--irrelevant",
        "20",
    ]);
    assert!(run.status.success(), "{:?}", run.stderr);
    let output = String::from_utf8(run.stdout).unwrap();
    assert!(output.contains("identical_styles=true"));
    assert!(output.contains("candidate_checks="));
    assert!(output.contains("unshared_style_record_bytes="));
    assert!(output.contains("no layout, paint or browser comparison."));
}
