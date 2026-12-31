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
