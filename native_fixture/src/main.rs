#[cfg(any(windows, test))]
mod input;
#[cfg(any(windows, test))]
mod viewport;
#[cfg(windows)]
mod window;

fn main() {
    #[cfg(windows)]
    if let Err(error) = window::run() {
        eprintln!("trusted fixture: {error}");
        std::process::exit(1);
    }
    #[cfg(not(windows))]
    {
        eprintln!("trusted native fixture demo is Windows-only");
        std::process::exit(2);
    }
}
