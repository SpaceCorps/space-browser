# Signed desktop release process (developer preview)

**First supported lane: Windows x64 only, and only after the actual build, native application tests, code signing, packaged install/entrypoint/uninstall and independent draft verification pass.** Public source availability is not a binary release or an open-source license declaration. Do not advertise web security, benchmark superiority, or unsupported OS installers. Do not use this preview for personal logins, financial accounts or hostile/general browsing until OS-level isolation, origin policy and credential separation are verified end to end. Code signing confirms publisher and integrity, not browser security. The agent client remains opt-in local stdio, not a public HTTP service.

## 1. Build on a selected immutable tag

A release operator first reviews the exact merged commit and third-party dependency/data notices (`THIRD_PARTY_NOTICES.md`, `data/NOTICE.md`, `data/BSD-3-Clause.txt`). Keep first-party licensing a separate owner decision. Reject an absent/outdated notice file and lockfile. Native shell and root Cargo versions must match the stable `vMAJOR.MINOR.PATCH` tag; the MSIX identity uses `SpaceCorps.SpaceBrowser`, `MAJOR.MINOR.PATCH.0`, x64. Do not reuse the same version for different builds.

Only after authorization, create an exact release tag at the reviewed commit and explicitly dispatch **Build desktop release candidate** on that tag with `expected_commit=<full 40-hex commit>` (`gh workflow run release-build.yml --ref $tag -f expected_commit=$commit`). The standard hosted Windows runner pins Rust 1.101.0, checks the exact resolved Windows x64 dependency/stdlib notices against the reviewed file, stages the compiler's actual standard-library copyright report, builds `native_shell` with `--locked`, embeds the exact source commit, verifies `--version` and actual headless CPU framebuffer export, and stores a single unsigned build archive. A separate non-executing hosted job with minimal OIDC/attestation permission checks the exact archive checksum and attests it. The workflow never creates or uploads a GitHub Release. It stores `space-browser-unsigned-windows-x64` for 14 days. Download the particular successful workflow artifact by run ID, not a floating branch:

```powershell
$tag = 'vX.Y.Z' # substitute approved exact tag
$commit = '<40-hex audited commit>'
$run = '<official successful build run ID>'
gh run download $run --repo SpaceCorps/space-browser --name space-browser-unsigned-windows-x64 --dir unsigned-build
```

The numbered build run, `space-browser-$tag-windows-x64-unsigned.zip`, SHA-256 sidecar and official `release-build.yml@refs/tags/$tag` attestation bind it to the native source. The build archive is not a public download. On the approved signing host, verify with `gh attestation verify` and exact source digest before extraction or signing; the signing script enforces this, and also checks the actual unsigned executable and build/document manifest. Never sign a build merely because it has the correct file name.

## 2. External native signing and package assembly

Use the existing authorized **Azure Artifact Signing Public Trust** release host with its existing authenticated profile, SDK `Azure.CodeSigning.Dlib.dll`, and local metadata path. No new grants, passwords, service principal, certificate copies or stored GitHub secrets are required by this workflow. Confirm signing permission and applicable costs with the release owner. Signing cannot be replaced with self-signed/test-signed artifacts or an unsigned fallback.

On Windows PowerShell 7, with Python 3.11+, GitHub CLI and Windows SDK `SignTool.exe`/`MakeAppx.exe` installed, run the verified source's script. The public expected X.500 certificate subject must come from the already-approved publisher identity; do not infer it from an arbitrary certificate or print private profile/metadata contents.

```powershell
# Variables are supplied by the approved release operator, never committed.
./scripts/release/Sign-WindowsRelease.ps1 `
  -Tag $tag -Commit $commit -UnsignedArchive $unsignedArchive `
  -UnsignedSha256 $unsignedSha256 -Publisher $expectedPublicPublisherSubject `
  -SigningDlib $existingSdkDlib -SigningMetadata $existingLocalMetadataFile `
  -OutputDirectory $newEmptyStagingPath
```

The script performs native SHA-256/RFC3161 signing and validates trust, publisher and timestamp. Normalized PE comparison verifies that the exact original pre-signing image remains unchanged except the PE checksum/certificate directory and the final aligned certificate table. This is a conservative byte-continuity check, not a replacement for Authenticode validation. It creates an actual MSIX manifest and original programmatic icon files, packs the **signed** app plus reviewed notices with `MakeAppx`, signs the MSIX, checks the package signature and exact publisher/identity/entrypoint, unpacks it with bounded preflight validation and verifies identical signed payload in portable ZIP and MSIX. It does **not** execute the candidate on the signing workstation, where the publisher’s existing credentials and local caches may be present. Functional executable/package tests happen on the disposable verification runner. The final directory contains only two candidate assets and local `SHA256SUMS`. There is no upload or install in this script. If any step fails, stop; use a new clean staging path after solving the issue.

Official references: [Microsoft Artifact Signing integration](https://learn.microsoft.com/en-us/azure/trusted-signing/how-to-signing-integrations), [PE format and certificate directory](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format/), [native desktop MSIX manifest](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-manual-conversion), [MakeAppx](https://learn.microsoft.com/en-us/windows/uwp/packaging/create-app-package-with-makeappx-tool), [MSIX SignTool signing](https://learn.microsoft.com/en-us/windows/msix/package/sign-app-package-using-signtool).

## 3. Draft-only seal, verify and publish by explicit approval

Only the release owner may authorize creating the draft and attaching the two signed candidate files:

- `space-browser-$tag-windows-x64.msix`
- `space-browser-$tag-windows-x64.zip`

After owner approval, from the verified signed output directory, the operator can create the draft and upload only these two exact files (substitute the approved tag and paths):

```powershell
gh release create $tag --repo SpaceCorps/space-browser --draft --verify-tag --title "Space Browser $tag"
gh release upload $tag $signedMsix $signedPortableZip --repo SpaceCorps/space-browser
```

Keep unsigned builds, profile metadata, signing working files and certificates out of the release. The portable ZIP contains `space-browser.exe`, `BUILDINFO.json`, `SIGNING.json`, README, reviewed dependency/data notices and actual `RUST_STDLIB_COPYRIGHT.html` from the pinned compiler. The MSIX contains identical binary and notice content; Windows validates its AppxManifest publisher against its signature. The full-trust desktop declaration is **not** a browser sandbox.

Dispatch **Seal signed Windows desktop draft** on that exact tag with audited commit, original build run ID, unsigned archive SHA-256, local final `SHA256SUMS` SHA-256, and expected public publisher. For an explicitly approved draft, equivalent dispatch is `gh workflow run release-seal.yml --ref $tag -f expected_commit=$commit -f build_run_id=$run -f unsigned_archive_sha256=$unsignedSha256 -f manifest_sha256=$manifestSha256 -f publisher=$expectedPublicPublisherSubject`. The Windows hosted verification job scopes the API token only to download/live-attestation verification; the next token-free step independently re-verifies the public attestation bundle against trusted roots before executing candidate code. Candidate stdout/stderr are bounded and monitored for timeout; native processes and the AUMID activation broker get an explicitly cleared environment containing only Windows root and fresh temporary directories, not runner/OIDC/Azure variables. This is not an OS sandbox. The job proves official build provenance, reconstructs the exact signed PE payload, verifies signatures and checksums, validates package contents, executes portable version/render, and installs the signed MSIX **only on that clean disposable GitHub-hosted Windows runner**. It checks exact package identity, source revision, installed executable digest, version and offscreen rendering; verifies the registered Start menu AppUserModelID and invokes that actual packaged application through Windows activation with a second required framebuffer; then uninstalls only that package. No installer is run on a developer's real desktop by this workflow. A failed gate leaves the draft unpublished; no skipped verification or force-publish path exists.

After the Windows checks, a separate sealing job re-downloads the same two immutable candidate files, recomputes/checks the operator-provided manifest digest, attests the final signed archives, signs the manifest using Sigstore keyless signing and verifies issuer, workflow identity and source digest. It attaches `SHA256SUMS` and `SHA256SUMS.sigstore.json` to the existing draft without replacing prior assets. **It never publishes.** Before explicit publication approval, independently download the sealed draft into a fresh staging directory, verify both files and signed manifest, inspect exact assets and Windows install/render/uninstall result, and confirm the native desktop smoke on a genuinely interactive Windows target. Any changes require a fresh exact build and signing review, not silently replacing artifacts in a published release. Publication is a separate manual owner-authorized action, not part of either workflow.

## User download verification

Use a published tag and its three download items (one desired binary archive, `SHA256SUMS`, `SHA256SUMS.sigstore.json`). Verify the manifest with Cosign 3 and the exact workflow identity, then check the desired archive's SHA-256; verify the archive's official build provenance against the sealed release commit. On Windows check the native installer/executable publisher and timestamp via SignTool, or the Windows digital signature dialog. Never bypass Windows trust warnings.

```bash
tag=vX.Y.Z  # replace with an actual published release tag
file=space-browser-$tag-windows-x64.msix  # or the portable ZIP
identity="https://github.com/SpaceCorps/space-browser/.github/workflows/release-seal.yml@refs/tags/$tag"
cosign verify-blob --bundle SHA256SUMS.sigstore.json --certificate-identity "$identity" --certificate-oidc-issuer https://token.actions.githubusercontent.com SHA256SUMS
sha256sum "$file" | grep -Fx -f - SHA256SUMS
gh attestation verify "$file" --repo SpaceCorps/space-browser --cert-identity "$identity" --source-digest '<published tag commit>'
```

After successful verification, double-click MSIX to install from supported Windows and open Space Browser from Start, or extract the portable ZIP and run the verified `space-browser.exe`. Uninstall the MSIX using Settings → Apps. On an OS not supported by this preview, do not install an alternative unsigned artifact. No published version should reuse a tag or package identity for a different build.

## Deferred platforms and verification limits

Linux and macOS binaries are not release assets in this lane. macOS distribution requires a real tested GUI `.app` bundle, verified Developer ID Application signature with hardened runtime and secure timestamp, successful notarization and stapling where supported, verification on a clean compatible macOS device, and a separately reviewed release manifest. No macOS signing or notarization credentials are requested or copied. See [Apple notarization guidance](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/). Linux requires native functional window/backend tests and reviewed packaging. Do not signal these lanes as supported just because Rust libraries can build on other OSes.

Run `python -m unittest discover -s scripts/release -p 'test_*.py' -v` to exercise the exact release helpers using synthetic fixtures. These tests are not evidence of real code-signing or installation; the actual sealing workflow and user-approved interactive native smoke are required. No paid runners or credential grants are requested by this design.

### Optional signed PE installer lane (NSIS, no MSIX substitution)

If the MSIX signing tooling is unavailable, an installer alternative is a
real per-user Setup.exe. NSIS 3.13 is pinned to the official publisher's
portable ZIP digest `ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8`
(see https://sourceforge.net/projects/nsis/files/NSIS%203/3.13/nsis-3.13.zip/download).
The compiler is unpacked in a fresh staging directory, not installed.
NSIS license terms permit commercial use (https://nsis.sourceforge.io/License);
the official distribution COPYING is bundled and verified. No paid compiler,
bundled offers, elevation, web downloads, or unrelated registry changes.

Use `Prepare-SetupRelease.ps1` with the separately approved clean recipe
commit and immutable release tag/source checkout, exact official attested
unsigned build, already signed canonical portable archive, expected public
publisher, and pinned compiler ZIP. First export the unsigned uninstaller
(`-Phase ExportUninstaller`); never run or publish the outer export. Use
the separately approved existing trusted PE signing procedure on a copy
of that exact uninstaller. Check public signature, publisher and timestamp.
Then `-Phase AssembleSetup` imports the exact independently signed
uninstaller after canonical PE continuity verification and assembles an
unsigned Setup.exe from the signed browser payload. Sign the exact Setup
through the same approved trusted PE signer; require exact native signature,
public publisher and timestamp. Never publish an unsigned executable or
rename an unsigned MSIX. Do not modify the source tag.

The separate reviewed `release-seal-setup.yml` workflow takes the exact
immutable browser source commit and exact packaging recipe commit. It verifies
the original official build attestation, final draft asset hashes, both
signed browser and Setup identities, installs on a clean disposable Windows
runner, verifies exact files, registry registration and Start menu shortcut,
launches the installed application, verifies the exact signed uninstaller,
and removes the installation. It never uses the actual signing profile.
A separate non-executing seal job signs the checksum and source/recipe
provenance records and attests the independently verified final files.
The installer was built and signed externally; this is a verification
attestation, not a claim that the hosted runner compiled the installer.
Publication still requires an independent final sealed-draft review.

For every subsequent signed Setup release, the hosted seal must install the exact
prior official signed Setup on its disposable Windows runner before attempting
an in-place upgrade. The reviewed `Get-PreviousSetupFixture` pins the prior tag,
source commit, Setup checksum and installed executable checksum. A new release
without an explicitly reviewed prior fixture fails before candidate execution.
The v0.1.2 readiness gate uses the official v0.1.1 predecessor, including the
prior updater-enabled preview identity and existing empty running-lock file;
unknown-file and held-lock refusal, profile preservation, successful normal
upgrade, registration, native launch and exact uninstall remain mandatory.
No installer is run on the signing workstation or a personal device.
