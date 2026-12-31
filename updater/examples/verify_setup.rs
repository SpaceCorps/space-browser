fn main() {
    #[cfg(windows)]
    {
        let a = std::env::args_os().skip(1).collect::<Vec<_>>();
        assert_eq!(a.len(), 3, "verify_setup <path> <version> <sha256>");
        let version = semver::Version::parse(a[1].to_str().unwrap()).unwrap();
        let sha = space_browser_updater::parse_digest(a[2].to_str().unwrap()).unwrap();
        match space_browser_updater::windows::verify_setup(
            std::path::Path::new(&a[0]),
            &version,
            &sha,
        ) {
            Ok(()) => println!(
                "Actual native trusted publisher, RFC3161 timestamp, signed Setup identity and digest verified; no execution."
            ),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
    }
}
