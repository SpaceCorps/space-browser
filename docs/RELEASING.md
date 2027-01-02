# Signed release process (developer preview)

**The current public release lane is Windows x64: signed NSIS Setup.exe and signed portable ZIP.** Android has a separate protected signing lane; it is not an official download until the designated company signing key, same-tag Windows seal, actual Android smoke, and all independent release reviews are complete. Public source availability is not a binary release or an open-source license declaration. Do not advertise web security, benchmark superiority, or unsupported OS installers. Do not use this preview for personal logins, financial accounts or hostile/general browsing until OS-level isolation, origin policy and credential separation are verified end to end. Code signing confirms publisher and integrity, not browser security. The agent client remains opt-in local stdio, not a public HTTP service.

The public [GitHub Releases](https://github.com/SpaceCorps/space-browser/releases) inventory is the source of truth for downloadable artifacts, not branch source or CI artifacts. At the 2027-01-02 documentation review, v0.1.1 and v0.1.0 were public Windows developer previews, each with a Setup.exe, a portable ZIP and four checksum/provenance files. No official Android APK was listed. Version 0.1.2 preparation and later source-only changes do not establish publication.

## 1. Build on a selected immutable tag

A release operator first reviews the exact merged commit and third-party dependency/data notices (`THIRD_PARTY_NOTICES.md`, `data/NOTICE.md`, `data/BSD-3-Clause.txt`). Keep first-party licensing a separate owner decision. Reject an absent/outdated notice file and lockfile. Native shell and root Cargo versions must match the stable `vMAJOR.MINOR.PATCH` tag. Do not reuse the same version for different builds.

Only after authorization, create an exact release tag at the reviewed commit and explicitly dispatch **Build desktop release candidate** on that tag with `expected_commit=<full 40-hex commit>` (`gh workflow run release-build.yml --ref $tag -f expected_commit=$commit`). The standard hosted Windows runner pins Rust 1.101.0, checks the exact resolved Windows x64 dependency/stdlib notices against the reviewed file, stages the compiler's actual standard-library copyright report, builds `native_shell` with `--locked`, embeds the exact source commit, verifies `--version` and actual headless CPU framebuffer export, and stores a single unsigned build archive. A separate non-executing hosted job with minimal OIDC/attestation permission checks the exact archive checksum and attests it. The workflow never creates or uploads a GitHub Release. It stores `space-browser-unsigned-windows-x64` for 14 days. Download the particular successful workflow artifact by run ID, not a floating branch:

```powershell
$tag = 'vX.Y.Z' # substitute approved exact tag
$commit = '<40-hex audited commit>'
$run = '<official successful build run ID>'
gh run download $run --repo SpaceCorps/space-browser --name space-browser-unsigned-windows-x64 --dir unsigned-build
```

The numbered build run, `space-browser-$tag-windows-x64-unsigned.zip`, SHA-256 sidecar and official `release-build.yml@refs/tags/$tag` attestation bind it to the native source. The build archive is not a public download. On the approved signing host, verify with `gh attestation verify` and exact source digest before extraction or signing; the signing script enforces this, and also checks the actual unsigned executable and build/document manifest. Never sign a build merely because it has the correct file name.


## 2. Current Windows package assembly and external signing

The supported public Windows x64 preview uses a real per-user Setup.exe. NSIS 3.13 is pinned to the official publisher's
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

The existing trusted Windows PE signing profile is used only by the separately authorized release operator. Bind the exact reviewed source/recipe, signed publisher and timestamp, file continuity, and actual uninstaller inputs to that release. A signer lease must be coordinated before signing; no signer credentials are transferred to GitHub. Missing trust, failed verification or unavailable approved signing leaves the candidate unpublished. The historical MSIX package instructions below are not the current release path.

## 3. Current Windows draft-only seal and user download verification

An independently approved Windows release begins as a draft containing exactly these two signed candidate assets:

- `space-browser-$tag-windows-x64-setup.exe`
- `space-browser-$tag-windows-x64.zip`

The current workflow is [`release-seal-setup.yml`](../.github/workflows/release-seal-setup.yml), **Seal signed Windows Setup draft**. It requires the exact release tag, source commit, reviewed packaging recipe commit, seal commit, original successful build run ID, unsigned archive SHA-256, expected manifest SHA-256, signed uninstaller SHA-256 and expected public publisher. Use the reviewed immutable workflow and exact inputs; never substitute a moving branch or silently skip a predecessor check. The workflow's credential-separated encrypted handoff keeps the private per-run decryption key local to the read-only Windows verification job; the separate sealing job does not execute candidate code. Candidate execution is on the disposable verification runner only, without the signing profile or release-write credentials. This is not a browser sandbox.

After all mandatory Windows checks, the non-executing seal produces the four verification assets alongside the Setup and ZIP: `SHA256SUMS`, `SHA256SUMS.sigstore.json`, `RELEASE-PROVENANCE.json`, and `RELEASE-PROVENANCE.json.sigstore.json`. Check the exact release tag, source/recipe/seal provenance, both signed native files, actual SHA-256 values, required build and final verification attestations, both signed checksum/provenance bundles, and the clean predecessor upgrade/native install/launch/uninstall result. Independently download and verify the exact sealed draft before separate explicit publication approval. The workflow never publishes. No unsigned fallback, draft overwrite, tag mutation or replacement of already published assets is allowed. No installer is run on a personal device or signing workstation by this process.

To download, choose the actual signed Setup.exe or portable ZIP in an officially published tag. Verify the checksum/provenance records and their Sigstore signatures against the exact approved seal workflow identity/source, official attestations and exact asset digest, then verify the Windows Authenticode publisher and trusted timestamp on the executable/installer. Never bypass Windows trust warnings. Use Windows Settings → Apps to remove the per-user Setup installation. Installed preview builds opt into bounded verified update discovery; portable copies do not install automatically. Stable builds do not opt into previews. The installed updater validates the official SHA-256 manifest and trusted native installer signature/product/version; it does not implement its own Sigstore verification.

## 4. Android official release prerequisites and verification

The protected Android process is defined by [`android-release.yml`](../.github/workflows/android-release.yml) (**Android signed release candidate**), not the ordinary [`android-ci.yml`](../.github/workflows/android-ci.yml) emulator test workflow. Ordinary CI uses a fresh ephemeral test certificate and must not be published as an official release or claimed to update a prior differently signed installation.

The remaining key-custodian handoff is tracked in [issue #67](https://github.com/SpaceCorps/space-browser/issues/67). Use the existing company-managed Android app-signing key designated for `tech.spacecorps.browser`. The authorized custodian must verify recoverable backups, the exact alias and the independently verified public certificate SHA-256 fingerprint. Do not substitute Windows signing, another application's Google Play upload key, an ephemeral test key or a replacement certificate without a separate explicit owner decision. Never put key material or passwords in chats, issues, source, artifacts or logs.

The existing [owner-only provisioning helper](../android/provision-owner-key.sh) requires an existing protected `android-release` environment with a nonempty required-reviewer rule, no administrator bypass and only the `v*` tag deployment rule. Independent review is an operator requirement: the current helper/workflow check a nonempty reviewer list but do not themselves verify the environment's prevent-self-review setting. It rejects repository-wide signing credential fallback, verifies the existing key/certificate and provisions only the protected environment's four signer-secret entries plus the public certificate fingerprint. Use that reviewed helper only from the authorized custodian's approved interactive terminal; do not generate or copy a new signing key, edit repository permissions, or manually upload secrets as an alternative. An unavailable or unverified environment or key blocks release; the issue is not proof that provisioning is complete.

The reviewed workflow requires an explicitly authorized exact version tag/source commit and public signer certificate SHA-256. It tests and builds the actual two-ABI unsigned candidate without signing credentials, checks certificate continuity with any previous official APK, verifies the exact candidate before exposing the scoped signing credentials in the protected approval job, and then performs ZIP alignment, `apksigner` certificate verification, native launch/render and security/lifecycle tests on a disposable Android emulator without signer credentials. The separate attestation job binds the exact signed APK and its checksum. Package ID, certificate continuity and monotonically increasing versionCode are mandatory for future in-place upgrades; v0.1.2's versionCode is 1002.

Publication is not automatic. An explicitly approved attachment requires the same-tag already sealed Windows prerelease: exact existing Setup/ZIP and all four checksum/provenance assets, both Sigstore signatures, exact official Windows attestations and unchanged asset ledger. The Android attachment gate additionally requires Windows provenance release_source_commit, setup_recipe_commit and seal_workflow_commit all equal the exact Android EXPECTED tag commit, plus the exact tag workflow certificate identity and expected source digest. A Windows-only seal using a distinct approved recipe/seal commit is not eligible for this Android attachment lane. The Android workflow then attaches only `space-browser-$tag-android.apk` and its `.sha256` sidecar, never replaces the Windows verification records or publishes an Android-only tag. Verify the actual resulting asset identities, APK signature/certificate, checksum, attestation and native test evidence. No official Android download is available until these exact gates pass.

## Deferred platforms and verification limits

Linux and macOS binaries are not release assets in this lane. macOS distribution requires a real tested GUI `.app` bundle, verified Developer ID Application signature with hardened runtime and secure timestamp, successful notarization and stapling where supported, verification on a clean compatible macOS device, and a separately reviewed release manifest. No macOS signing or notarization credentials are requested or copied. See [Apple notarization guidance](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/). Linux requires native functional window/backend tests and reviewed packaging. Do not signal these lanes as supported just because Rust libraries can build on other OSes.

Run `python -m unittest discover -s scripts/release -p 'test_*.py' -v` to exercise the exact release helpers using synthetic fixtures. These tests are not evidence of real code-signing or installation; the actual sealing workflow and user-approved interactive native smoke are required. No paid runners or credential grants are requested by this design.


## Historical MSIX lane (not the current public release path)

The earlier MSIX packaging and seal workflow are retained below as historical release engineering context. These instructions describe the distinct MSIX artifact contract, not the current signed Setup.exe route. Do not run these commands or choose MSIX artifacts for a current Setup release; any future revival of the MSIX lane requires separate owner authorization and fresh review of its exact source, packaging and verification gates. The current Android Windows-seal prerequisite is the Setup/ZIP contract above, not the historical MSIX contract.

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

