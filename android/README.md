# Space Browser Android developer preview

An independent native Android Activity and Canvas host for the shared Rust HTML parser, author CSS cascade, and bounded normal-flow display list. This does not use a WebView. The Android Java UI provides touch scrolling, local addresses, link activation, Back/Home, a bounded 32-entry history, and rotation state. Android's system font is measured using the same Paint font and drawn on Canvas without stretching. The Rust bridge exposes only the three built-in local pages, a bounded binary display packet and a synchronous text measurement callback. The APK requests no permissions (including Internet). Public website fetching, JavaScript, cookies, extensions, general browsing security, desktop feature parity, updater and Play Store distribution are not implemented for Android.

## Build and smoke

Use a Linux x86_64 build host with the official Android SDK command line tools, JDK 17+, Android platform 35, build-tools 35.0.0, NDK 29.0.14206865, zip, Python 3 and Rust 1.101.0 with `aarch64-linux-android` and `x86_64-linux-android` targets. The dependency-free Android Cargo package locks the shared core. Run:

```sh
cargo test --locked --offline --manifest-path android/Cargo.toml
python3 -B -m unittest discover -s android -p 'test_version.py'
bash android/build-apk.sh
```

This produces an **unsigned candidate**, never an official release download, under `android/out/`. It contains native ARM64 and x86_64 libraries with 16 KiB ELF load alignment, is zipaligned, includes the actual Rust stdlib/WHATWG/NDK notices, and has no requested app permissions. The standard PR CI signs a separate disposable **test-only** APK and installs it into a fresh x86_64 Android emulator. A successful smoke must observe the real launcher, actual Rust paint receipts, local address navigation, Back, remote-address rejection and uninstall. It captures screenshots and XML receipts. This tests the x86_64 runtime, not a physical ARM64 device. No private device or profile is used.

Official Android SDK references: [AAPT2](https://developer.android.com/tools/aapt2), [command-line builds](https://developer.android.com/build/building-cmdline), [APK signing](https://developer.android.com/tools/apksigner), [16 KiB alignment](https://developer.android.com/guide/practices/page-sizes).

## Release identity and pipeline

The persistent app ID is `tech.spacecorps.browser`, min API 26, target API 35. The Android version matches the root and native-shell manifests. A release must bump all three manifests and every affected standalone Cargo lockfile (including all existing root-dependent crates and Android) in a reviewed commit; `versionCode = major*1000000+minor*1000+patch` with minor/patch in 0..999 and a positive Android-range result. Never modify or re-tag an existing published Windows version to retroactively add an Android target.

Before the first official Android release, an authorized SpaceCorps release administrator must provision a **durable Android APK signing identity**, backed up according to the organization's key-management policy. The same key must be retained for later updates. No Android signing key was available to this implementation. Do not reuse the Windows PE signer, generate a throwaway release key, or post credentials in chat. Configure the GitHub Actions environment `android-release` with required reviewers, trusted release tag restrictions, and these environment-scoped values through the organization's approved secret-management process:

- Secrets `ANDROID_RELEASE_KEYSTORE_BASE64`, `ANDROID_RELEASE_STORE_PASSWORD`, `ANDROID_RELEASE_KEY_PASSWORD`, `ANDROID_RELEASE_KEY_ALIAS`.
- Environment variable `ANDROID_RELEASE_CERT_SHA256`: exact lowercase 64-hex SHA-256 public certificate fingerprint, independently checked against the durable keystore.

The `Android signed release candidate` workflow must be dispatched **on a new reviewed release tag**, with the exact source commit and approved certificate fingerprint. The Android CI and SDK-dependent release jobs use the official Ubuntu 24.04 hosted image, whose Android command-line tools and these SDK components are preinstalled or licensed there. Build and tests occur without credentials; a separate protected signer job receives only the checked candidate. Missing/mismatched credentials or signer fingerprint fail closed. Another runner verifies and installs the exact signed APK, then a non-executing runner attests it. The optional `attach_to_existing_release` input remains false by default; enabling it attaches only the exact signed APK and its individually named `.sha256` file to the already-existing GitHub release for that exact tag, after smoke and attestation, with the six exact already-published and sealed Windows assets from the same new prerelease tag independently verified first. Never publish an Android-only numeric tag because installed Windows v0.1.1 cannot safely skip one. It does not replace Windows artifacts, alter existing release flags, create tags, or publish anything to a store. No debug/test signature or unsigned candidate is eligible for publication.

Before each subsequent Android release, verify the previous official APK certificate still matches the approved durable fingerprint. Do not rotate signing keys without a separately reviewed Android signing-lineage migration. No Android release is implied by source merge. A genuine official download requires successful candidate build, protected signing, signed APK smoke, attestation, and verified public assets. A future release must also review any newly introduced dependencies/native assets and update its distribution notices. The current Android packager rejects external Cargo dependencies until that review.
