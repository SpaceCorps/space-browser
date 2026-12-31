fn main() {
    let mut args = std::env::args_os();
    let _ = args.next();
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--trusted-fixture-worker"))
        || args.next().is_some()
    {
        std::process::exit(2)
    }
    if space_browser_renderer_process::worker::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
    )
    .is_err()
    {
        std::process::exit(1)
    }
}
