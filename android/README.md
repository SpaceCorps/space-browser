# Space Browser Android developer preview

An independent native Android Activity and Canvas host for the shared Rust HTML parser, author CSS cascade, and bounded normal-flow display list. This does not use a WebView. The Android Java UI provides touch scrolling, local and public HTTPS addresses, actual painted link activation, Back/Forward/Home, loading and error states, and bounded in-memory history. Enter `https://example.com/` (or tap the home example link) to fetch real static HTML and paint it using the shared Rust engine. Public HTTPS transport resolves and checks public IPs, directly connects the checked address, retains the original hostname for platform TLS SNI and HTTPS endpoint verification, and checks every redirect. No proxy, cookies, authorization headers, private/LAN/IP-literal addresses, HTTP, local files or certificate bypass. Header, compressed/decoded page, redirect and time budgets are bounded; a 25-second watchdog closes the actual TCP socket even during TLS. TLS 1.2/1.3 only. The only Android permission is INTERNET.

Default tracker protection uses the same small fixed measurement-host rules as the Rust network crate: `google-analytics.com` including subdomains and four exact Mixpanel API hosts (`api.mixpanel.com`, `api-js.mixpanel.com`, `api-eu.mixpanel.com`, `api-in.mixpanel.com`). They are refused before DNS or a socket for page, stylesheet and raster requests and redirect hops; existing origin, CSP and TLS rules are unchanged. Direct navigation to those collectors is also refused. This neither blocks all tracking nor removes advertisements, shared CDNs, URL identifiers or first-party measurement by arbitrary hosts. No remote filtering service, per-user lookup or telemetry. See [network policy](../network/README.md) for rule provenance.

This remains a static developer preview, not a fully compatible or security-reviewed browser. Inline/embedded CSS and supported normal-flow layout apply; excessive author CSS falls back explicitly to basic styles. At most two eligible head-linked same-origin HTTPS stylesheets can be fetched per new document, each capped at 64 KiB response body before and after decompression (128 KiB aggregate) and at most two same-origin redirect hops, with one six-second resource deadline. Any CSP header/meta, declared base URL, SRI/credentialed or unknown crossorigin/alternate/unsupported media or type is conservatively excluded. Empty or explicit anonymous crossorigin is eligible only on the same credential-free same-origin HTTPS lane. The source budget (including inline styles) remains 128 KiB, alongside fixed rule, match-work and retained-value limits; oversized or overly complex author CSS still falls back. CSS is anchored to the exact parsed DOM link order; no nested imports, images, fonts or other URL resources are fetched. Paint receipts distinguish fetched and actually accepted-by-cascade sheet counts; this does not imply full CSS feature support. Failed resources are skipped; successful CSS bytes are retained only with bounded in-memory history. Scripts/forms/cookies/downloads/extensions and sign-ins are not implemented. Relative links on pages declaring a base URL are disabled explicitly until base resolution is supported. Some JavaScript-dependent or oversized pages cannot render; the app reports errors instead of showing an unexplained blank page. Do not enter credentials or use hostile sites. Android's system font is measured in a bounded worker and painted on Canvas without stretching. The Rust bridge accepts only bounded UTF-8 bytes and emits a bounded binary display/link packet, never performs I/O. No remote page content persists across process death; Back/Forward uses at most 1.5 MiB cached history plus current document.

The Android host keeps the responsive CSS viewport equal to the outer measured
window and separately accepts bounded actual page width/height from paint
packet v6 (v5 accepted as legacy Fill; each extent at most 32,000 CSS pixels).
Horizontal overflow is reachable
through native touch panning in addition to vertical scrolling; this is not
zoom or wider CSS reflow. Back/Forward, local configuration state and resize
restore/clamp both physical scroll offsets, and fresh navigation resets them.
Link hit tests require the same positive topmost link at press and release, use page-local coordinates, and reject canceled or moved scroll
gestures, any multi-touch or over-slop excursion (including batched samples), even if later coordinates return to the press point. Visible link and image eligibility is clipped against both live host
scroll axes; the existing isolated image and HTTPS policies are unchanged.
Only an already retained isolated bitmap can use typed fill/contain/cover and
bounded keyword/percentage position. Packet v6 carries three validated words
before the inert image URL; v5 keeps the legacy Fill path. Shared Rust geometry
uses actual retained bitmap dimensions once at the generation-checked commit;
Canvas clips the fitted destination without changing resource admission or
the retained bitmap budget.
The disposable emulator smoke verifies the offscreen wide-panel link is absent
initially, appears after real touch panning, navigates only on tap, and is
reachable again after Back restores the horizontal offset. The disposable emulator then rotates to landscape and back to portrait, checks actual screenshot orientation, a fresh Rust paint receipt, bounded viewport/page geometry and the still-visible restored link before continuing the original smoke.

## Build and smoke

Use a Linux x86_64 build host with the official Android SDK command line tools, JDK 17+, Android platform 35, build-tools 35.0.0, NDK 29.0.14206865, zip, Python 3 and Rust 1.101.0 with `aarch64-linux-android` and `x86_64-linux-android` targets. The Android Cargo package locks the shared core and the static raster decoder dependencies. Fetch the exact locked graph once; subsequent build/test and notice checks run offline. Run:

```sh
cargo fetch --locked --manifest-path android/Cargo.toml
cargo test --locked --offline --manifest-path android/Cargo.toml
python3 -B -m unittest discover -s android -p 'test_version.py'
bash android/build-apk.sh
```

This produces an **unsigned candidate**, never an official release download, under `android/out/`. It contains native ARM64 and x86_64 libraries with 16 KiB ELF load alignment, is zipaligned, includes the actual Rust stdlib/WHATWG/NDK and both reviewed Android-target Cargo graph notices, and requests INTERNET only (the isolated decoder has no own permissions). The standard PR CI signs a separate disposable **test-only** APK and installs it into a fresh x86_64 Android emulator. A successful smoke must observe the real launcher, actual Rust paint receipts, local and public HTTPS navigation, Back/Forward, unsafe-address rejection and uninstall. It captures screenshots and XML receipts. This tests the x86_64 runtime, not a physical ARM64 device. No private device or profile is used. Same-repository CI runs retain a clearly labeled test-only APK, its SHA-256, certificate and packaging receipt before emulator execution, so a developer can choose to try it on an Android phone when the test infrastructure is slow. The separate emulator evidence must refer to the same APK hash; until that smoke completes successfully, installation/launch remains unverified. An ephemeral CI signature is not the official identity: uninstall this test app before installing another test build or the eventual official release.

Official Android SDK references: [AAPT2](https://developer.android.com/tools/aapt2), [command-line builds](https://developer.android.com/build/building-cmdline), [APK signing](https://developer.android.com/tools/apksigner), [16 KiB alignment](https://developer.android.com/guide/practices/page-sizes).

## Release identity and pipeline

The persistent app ID is `tech.spacecorps.browser`, min API 26, target API 35. The Android version matches the root and native-shell manifests. A release must bump all three manifests and every affected standalone Cargo lockfile (including all existing root-dependent crates and Android) in a reviewed commit; `versionCode = major*1000000+minor*1000+patch` with minor/patch in 0..999 and a positive Android-range result. Never modify or re-tag an existing published Windows version to retroactively add an Android target.

Before the first official Android release, an authorized SpaceCorps release administrator must provision a **durable Android APK signing identity**, backed up according to the organization's key-management policy. The same key must be retained for later updates. No Android signing key was available to this implementation. Do not reuse the Windows PE signer, generate a throwaway release key, or post credentials in chat. Configure the GitHub Actions environment `android-release` with required reviewers, trusted release tag restrictions, and these environment-scoped values through the organization's approved secret-management process:

- Secrets `ANDROID_RELEASE_KEYSTORE_BASE64`, `ANDROID_RELEASE_STORE_PASSWORD`, `ANDROID_RELEASE_KEY_PASSWORD`, `ANDROID_RELEASE_KEY_ALIAS`.
- Environment variable `ANDROID_RELEASE_CERT_SHA256`: exact lowercase 64-hex SHA-256 public certificate fingerprint, independently checked against the durable keystore.

The `Android signed release candidate` workflow must be dispatched **on a new reviewed release tag**, with the exact source commit and approved certificate fingerprint. The Android CI and SDK-dependent release jobs use the official Ubuntu 24.04 hosted image, whose Android command-line tools and these SDK components are preinstalled or licensed there. Build and tests occur without credentials; a separate protected signer job receives only the checked candidate. Missing/mismatched credentials or signer fingerprint fail closed. Another runner verifies and installs the exact signed APK, then a non-executing runner attests it. The optional `attach_to_existing_release` input remains false by default; enabling it attaches only the exact signed APK and its individually named `.sha256` file to the already-existing GitHub release for that exact tag, after smoke and attestation, with the six exact already-published and sealed Windows assets from the same new prerelease tag independently verified first. Never publish an Android-only numeric tag because installed Windows v0.1.1 cannot safely skip one. It does not replace Windows artifacts, alter existing release flags, create tags, or publish anything to a store. No debug/test signature or unsigned candidate is eligible for publication.

Before each subsequent Android release, verify the previous official APK certificate still matches the approved durable fingerprint. Do not rotate signing keys without a separately reviewed Android signing-lineage migration. No Android release is implied by source merge. A genuine official download requires successful candidate build, protected signing, signed APK smoke, attestation, and verified public assets. A future release must also review any newly introduced dependencies/native assets and update its distribution notices. The Android packager checks both exact reviewed target notice files against the locked graph and installed toolchain and rejects any drift until reviewed and regenerated.

### Isolated static raster foundation (no network image loading)

The decoder foundation uses a non-exported bound Android service,
`android:isolatedProcess="true"`, and the separately reviewed Rust static
PNG/JPEG/WebP raster decoder. The main process sends only a fixed-size
Messenger transaction with two pipe descriptors, an exact format, bounded
length, request token, document generation and monotonic deadline. Compressed
input is capped at 256 KiB; the isolated source is at most 1280 pixels on either
axis, 1,000,000 total pixels and 4,000,000 tightly packed RGBA bytes. Larger
permitted sources are aspect-scaled **inside the isolated worker**, never
exported at full size. Output remains at most 512×512 (1 MiB), exact expected
source/output dimensions and bytes are validated in the host. Native scratch
policy is 32 MiB, not a process-wide allocator limit. The worker observes
actual peak resident set (Linux/Android `getrusage(RUSAGE_SELF).ru_maxrss` in
KiB) before and after the native codec/scale, plus measured codec/scale wall
time and full pipe/output bytes. These observations are not memory quotas or
general browser performance claims. Nonblocking bounded
reads/writes, exact header and EOF, validated dimensions and byte length,
stale-generation rejection, one outstanding request, worker self-retirement,
and a separate broker deadline fail closed. No URL, arbitrary path, JS, fetch
callback or credential crosses the service. No network image rendering is
enabled by this increment. Android API 28+ additionally requires the platform
isolated-process flag; distinct UID and denied INTERNET are necessary on all
supported versions.

The separate CI-only instrumentation fixture is signed by the same ephemeral
emulator test identity and tests the actual installed app. It creates a fixed
synthetic canary in app-private storage (the worker attempts only opening this
known fixture, never reads content, and receives no arbitrary path), checks
distinct actual UID/permission and canary denial, requires exact Rust pixels,
tests malformed/MIME/encoded/source-dimension/source-pixel/stale/deadline rejection, exact original synthetic 1180×760 WebP→512×329 RGBA fingerprint and worker retirement/recovery. The larger source test reports actual isolated worker peak RSS and wall time, without public image loading. This is a containment foundation, not a complete hostile-site
sandbox or permission to enable remote script/image resources. Verify the
actual emulator fixture before relying on the service. The instrumentation
APK is not an official release artifact or user delivery.

### Visible same-origin static raster (bounded preview)

The native Rust paint packet marks at most 16 actual laid-out, eligible
`img` placeholders (at most 16 bounded candidate-policy walks) with an inert source string. The Android UI considers
only those intersecting its live visible rectangle, only on the current
committed remote document and author-style pass. Base URL / CSP meta or
response policy, hidden / opacity / picture / srcset / integrity / explicit
credential or referrer attributes, unsupported source types, and cross-origin
URLs deny automatic loading. Normal-flow clipping must be proved against
actual auto-height block padding bounds on clipped axes; ambiguous fixed
or max-height clipping, nested scroll containers, root clipping, unsupported
positioning on the candidate ancestry, unresolved clipping proof budget,
and any later intersecting paint deny resource eligibility. Relative zero
insets remain normal-flow. The host independently rejects later overlap
before viewport intersection. This conservative policy intentionally skips
some visible images and does not imply full CSS visibility/stacking support. Only explicit public HTTPS PNG/JPEG/WebP paths,
the existing pinned DNS/TLS transport, identity responses of matching raster
MIME, 256 KiB encoded maximum, same-origin redirects (at most two) and a
shared six-second network phase are accepted. No external images in CSS,
SVG decoding, cookies, credentials, scripts or background prefetch.

A single bounded worker submits at most two attempts per page generation to
the isolated Rust decoder. Decoded source stays in the isolated process;
only validated RGBA (up to 512 axes and 1 MiB) reaches the browser. The
current-view bitmap allocation sum is at most 1 MiB across at most two
slots. A second oversized result is skipped rather than increasing the
retention cap. Bitmap conversion uses a bounded single row; temporary
encoded/transport/decoded buffers have independent limits and are not
counted as retained bitmaps or represented as a process-wide RSS quota.
Navigation/reflow cancels work, checks generation and exact frame before
commit, and releases retained bitmaps; no decoded pixels in history or
persistent image cache. Unsupported/rejected images remain placeholders.
