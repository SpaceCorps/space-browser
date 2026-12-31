fn main() -> std::process::ExitCode {
    if std::env::args().nth(1).as_deref() != Some("--capabilities") {
        println!(
            "Space Browser is an experimental Rust foundation, not a browsing application yet."
        );
        println!("Usage: space-browser --capabilities");
        return std::process::ExitCode::SUCCESS;
    }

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

    std::process::ExitCode::SUCCESS
}
