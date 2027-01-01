use semver::Version;
use space_browser_updater::{Channel, GitHub, digest, parse_digest, parse_tag};

const BASELINE_TAG: &str = "v0.1.1";
const BASELINE_SETUP_SHA: &str = "976d71e8c438ff40967a7285db93408ca16e66817de0a21d99abad5815585d9e";

#[cfg(windows)]
fn native_verify_download(bytes: &[u8], version: &Version, expected: &[u8; 32]) {
    use std::{fs, io::Write};
    // This example only verifies bytes, never executes or installs. Create an
    // exclusive job-owned temporary directory; refuse any preexisting target.
    let directory = std::env::temp_dir().join(format!(
        "space-browser-verify-release-{}",
        std::process::id()
    ));
    fs::create_dir(&directory).expect("fresh verification directory");
    let path = directory.join("verified-setup.exe");
    let mut created = false;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        created = true;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        space_browser_updater::windows::verify_setup(&path, version, expected)?;
        Ok(())
    })();
    // Remove only the file this example actually created, never a conflicting
    // path; no recursive removal and no execution at any point.
    if created {
        fs::remove_file(&path).expect("remove verification file");
    }
    fs::remove_dir(&directory).expect("remove verification directory");
    result.expect("actual native publisher, timestamp, digest and signed Setup identity");
}

fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let gh = GitHub::new().expect("bounded official HTTPS");
        let installed = Version::parse("0.1.0").unwrap();
        let baseline = parse_tag(BASELINE_TAG).unwrap();
        let stable = gh
            .check(&installed, Channel::Stable, None)
            .await
            .expect("stable API");
        if let Some(release) = &stable {
            assert!(!release.preview, "stable must never receive a preview");
            release
                .validate(&installed, Channel::Stable)
                .expect("actual stable release identity and monotonic version");
        }

        let release = gh
            .check(&installed, Channel::DeveloperPreview, None)
            .await
            .expect("preview API")
            .expect("public developer release");
        release
            .validate(&installed, Channel::DeveloperPreview)
            .expect("matching official selected tag, Setup and manifest");
        assert!(
            release.version >= baseline && release.version > installed,
            "preview must be at least the published baseline and newer than installed"
        );
        assert_eq!(parse_tag(&release.tag).unwrap(), release.version);
        assert_eq!(
            release.setup.name,
            format!("space-browser-{}-windows-x64-setup.exe", release.tag)
        );
        // Preserve the known sealed v0.1.1 release anchor, without making
        // lawful newer official releases fail solely because the tag changed.
        if release.version == baseline {
            assert!(release.preview, "published baseline remains a preview");
            assert!(stable.is_none(), "the known baseline has no newer stable release");
            assert_eq!(release.setup.sha256, parse_digest(BASELINE_SETUP_SHA).unwrap());
        }
        let bytes = gh
            .download_verified_bytes(&release, &installed, Channel::DeveloperPreview)
            .await
            .expect("actual setup byte download, SHA manifest and reread release identity");
        assert_eq!(bytes.len(), release.setup.size);
        assert_eq!(digest(&bytes), release.setup.sha256);
        assert!(
            gh.check(&release.version, Channel::DeveloperPreview, None)
                .await
                .expect("actual no-equal-or-downgrade check")
                .is_none(),
            "selected newest release must not be offered again"
        );
        #[cfg(windows)]
        native_verify_download(&bytes, &release.version, &release.setup.sha256);

        println!(
            "Actual official {} lookup, stable channel policy, bounded HTTPS/CDN, SHA manifest and immutable Setup bytes verified; no installer executed.",
            release.tag
        );
    });
}
