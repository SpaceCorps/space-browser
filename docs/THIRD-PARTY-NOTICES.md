# Reproducible third-party distribution notices

The checked-in `THIRD_PARTY_NOTICES.md` is a review snapshot of the actual Windows x64 native-shell Cargo dependency graph. This is not a first-party project license, and public repository visibility is not an open-source license grant. Do not select or substitute a new project license in this workflow.

## Exact release gate

Use the same pinned compiler, manifest, Cargo.lock, target and features as the binaries in the installer. Current reviewed shell target is `native_shell/Cargo.toml` on `x86_64-pc-windows-msvc` with default manifest features and Rust `1.101.0`. After fetching locked crate sources (no full build needed), run from repo root:

```sh
cargo fetch --locked --manifest-path native_shell/Cargo.toml
python -B scripts/generate_third_party_notices.py --manifest-path native_shell/Cargo.toml --target x86_64-pc-windows-msvc --output THIRD_PARTY_NOTICES.md --check
```

`--check` changes no notice files. It resolves offline locked target metadata, compares exact reviewed Markdown bytes against the current graph, canonical LF lock hash, crate notice content, current Rust compiler and installed standard-library copyright report. If anything changes, regenerate and review the new notice set before release. If a package has no real notice file, a license declaration is missing, a referenced license path escapes the actual package, an unexpected local package appears, or the Rust standard-library report is unavailable, the gate refuses to proceed. No fabricated copyright template or unresolved package is accepted.

Generate during packaging into an existing isolated staging directory (quoted example path):

```sh
python -B scripts/generate_third_party_notices.py --manifest-path native_shell/Cargo.toml --target x86_64-pc-windows-msvc --output stage/THIRD_PARTY_NOTICES.md
```

Copy **both** `THIRD_PARTY_NOTICES.md` and `RUST_STDLIB_COPYRIGHT.html` from that staging directory into every binary distribution (portable archive and MSIX); compare the staged Markdown bytes with the reviewed root file and verify the companion SHA-256 printed in the Markdown. The companion is the exact `share/doc/rust/COPYRIGHT-library.html` from the compiler used to build the binaries. The Rust project's [COPYRIGHT notice](https://github.com/rust-lang/rust/blob/main/COPYRIGHT) explicitly describes the standard-library-only generated report; [Rust compiler licensing guidance](https://rustc-dev-guide.rust-lang.org/licenses.html) describes dual MIT/Apache licensing and exceptions. We do not invent, modify, or pick a license for the Rust source or its dependencies. The large companion is generated in staging, not tracked in the product repository.

`--no-default-features` and repeated `--features` switches are supported when an actual release uses those Cargo switches; they must match the build. Do not enable a dependency merely to generate its notice. For a different manifest/architecture, generate/review a separate notice snapshot, not the Windows x64 shell one. The separate QuickJS/renderer, WebMCP, and agent-control crates are not included in the shell's present runtime package. If a future installer includes another binary or vendored material, generate and review notices for that actual graph as well.

## Audit scope

The generator walks the resolved target-filtered normal transitive graph and conservatively includes reachable build/proc-macro dependencies; it excludes dev-only and off-target graph paths. These are declared/selected dependency edges, not a byte-level linker map. It collects actual packaged root and nested `LICENSE`, `LICENCE`, `COPYING`, `NOTICE`, `COPYRIGHT`, declared license files, consolidated `LICENSES/` files, and explicit known vendored QuickJS C license when that crate is present in the selected graph. The AWS-LC native TLS backend additionally requires the upstream `aws-lc/LICENSE`, `aws-lc/third_party/fiat/LICENSE`, and every actual nested vendor notice from the resolved crate source; missing expected vendor notices are refused. Ring requires its BoringSSL/once_cell/fiat notices, tracing-core its spin polyfill notice. The actual target-resolved network graph includes ring through rustls-webpki; retain those notices conservatively. Distinct original crate file SHA-256s are grouped without dropping attribution. Repository notice text and lock hashing normalize Git checkout newline differences; installed crate source license hashes use original bytes, exact text rendered with LF line endings. There are no machine paths or raw registry source URLs in generated output. Missing license/provenance needs review, not a guessed SPDX template.

WHATWG named-character reference JSON is pinned/attributed in `data/NOTICE.md` and generated source includes the correct BSD-3-Clause notice. Reproduce both existing WHATWG notices in distributable bundles (also included verbatim in the generated Markdown). The [WHATWG IPR policy §7.1.1](https://whatwg.org/ipr-policy) distinguishes Standard CC BY 4.0 and incorporated source BSD-3-Clause. The shell's font rasterization uses `ab_glyph`; current shell loads installed OS fonts at runtime rather than copying or shipping Segoe UI, Arial, Tahoma or other proprietary font files. Do not package OS fonts, Microsoft runtime DLLs, external icons, third-party imagery or other binaries without separate ownership/license audit.

## Verification

```sh
python -B scripts/test_generate_third_party_notices.py
```

Regression tests cover target graph traversal, dev exclusion, build/proc-macro scope, exact source notices and vendored engine, missing/out-of-package notice refusal, content dedup, determinism and absence of absolute machine paths. The actual Windows shell dependency metadata and compiler report are checked independently without compiling any project. The review snapshot is not a claim that packages or binaries are free of vulnerabilities or that any release is built, signed, installed, or published.
