#!/usr/bin/env python3
"""Deterministic, target-specific distribution notices from actual locked Cargo sources.

No network, build, legal license choice, or first-party license grant. The caller must fetch
locked package sources and review the resulting notice set before packaging a binary.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from collections import defaultdict
from dataclasses import dataclass

ROOT = Path(__file__).resolve().parents[1]
TOOLCHAIN_COPYRIGHT = "RUST_STDLIB_COPYRIGHT.html"
MAX_NOTICE_BYTES = 2 * 1024 * 1024
MAX_TOTAL_BYTES = 16 * 1024 * 1024


class NoticeError(Exception):
    pass


def require(condition, reason):
    if not condition:
        raise NoticeError(reason)


def sha(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def checked_text(raw: bytes, label: str) -> str:
    require(0 < len(raw) <= MAX_NOTICE_BYTES, f"missing or oversized notice: {label}")
    try:
        result = raw.decode("utf-8-sig")
    except UnicodeDecodeError as exc:
        raise NoticeError(f"non-UTF-8 notice needs review: {label}") from exc
    require("\x00" not in result, f"non-text notice needs review: {label}")
    return result.replace("\r\n", "\n").replace("\r", "\n")


def run(args: list[str], failure: str) -> bytes:
    # Cargo diagnostics can contain machine paths. Never emit raw stderr in public release checks.
    result = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    require(result.returncode == 0, failure)
    return result.stdout


def cargo_metadata(manifest: Path, target: str, features: list[str], no_default: bool) -> dict:
    require(manifest.is_file(), "manifest path is missing")
    args = ["cargo", "metadata", "--format-version", "1", "--locked", "--offline",
            "--manifest-path", str(manifest), "--filter-platform", target]
    if no_default:
        args.append("--no-default-features")
    if features:
        args.extend(["--features", ",".join(features)])
    raw = run(args, "locked target metadata unavailable; fetch exact package sources first (no build required)")
    try:
        return json.loads(raw)
    except ValueError as exc:
        raise NoticeError("Cargo metadata was not valid JSON") from exc


def package_label(package: dict) -> str:
    label = f"{package['name']} {package['version']}"
    require(bool(re.fullmatch(r"[A-Za-z0-9_.+ -]+", label)), "unrecognized package identity")
    return label


def dependency_scopes(metadata: dict) -> dict[str, set[str]]:
    """Target-filtered graph, normal edges and build/proc-macro edges, never dev-only edges."""
    packages = {p["id"]: p for p in metadata["packages"]}
    resolved = metadata.get("resolve") or {}
    nodes = {n["id"]: n for n in resolved.get("nodes", [])}
    root = resolved.get("root")
    require(root in packages and root in nodes, "select a single application package manifest (no virtual workspace root)")
    scopes: dict[str, set[str]] = defaultdict(set)
    pending = [(root, "runtime")]
    while pending:
        pid, scope = pending.pop()
        require(pid in nodes and pid in packages, "incomplete Cargo dependency graph")
        if scope in scopes[pid]:
            continue
        scopes[pid].add(scope)
        for dep in nodes[pid].get("deps", []):
            sub = dep["pkg"]
            require(sub in packages, "unresolved package in target graph")
            proc_macro = any("proc-macro" in t.get("kind", []) for t in packages[sub].get("targets", []))
            for edge in dep.get("dep_kinds", []):
                kind = edge.get("kind")
                if kind == "dev":
                    continue
                require(kind in (None, "normal", "build"), "unknown Cargo dependency kind")
                new_scope = "build" if scope == "build" or kind == "build" or proc_macro else "runtime"
                pending.append((sub, new_scope))
    return scopes


@dataclass(frozen=True)
class Text:
    relative_name: str
    digest: str
    content: str


def is_notice_file(path: Path) -> bool:
    name = path.name.upper()
    return path.is_file() and any(name == p or name.startswith(p + ".") or name.startswith(p + "-") or name.startswith(p + "_") for p in ("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"))


def collect_package_notices(package: dict) -> list[Text]:
    label = package_label(package)
    require(bool(package.get("license") or package.get("license_file")), f"license declaration missing: {label}")
    root = Path(package["manifest_path"]).resolve().parent
    require(root.is_dir(), f"crate source not available: {label}")
    candidates = set()
    # Cargo crates can contain separately licensed vendored source, generated code or polyfills.
    # Walk filenames only, never follow directory symlinks, and read only actual notice files.
    for directory, subdirs, names in os.walk(root, followlinks=False):
        subdirs[:] = [n for n in subdirs if not (Path(directory) / n).is_symlink()]
        for name in names:
            path = Path(directory) / name
            if is_notice_file(path) or Path(directory).name.upper() == "LICENSES":
                candidates.add(path)
    require(len(candidates)<=256,f"unexpectedly large crate notice inventory: {label}")
    if package.get("license_file"):
        # Avoid following a manifest or symlink outside the package source. No private file reads.
        candidates.add(root / package["license_file"])
    # REUSE-style consolidated licenses, and known vendored QuickJS C engine (if delivered).
    license_dir = root / "LICENSES"
    if license_dir.is_dir() and not license_dir.is_symlink():
        candidates.update(p for p in license_dir.iterdir() if p.is_file())
    if package["name"] == "rquickjs-sys":
        candidates.add(root / "quickjs" / "LICENSE")
    if package["name"] == "aws-lc-sys":
        # AWS-LC native backend contains its own upstream license, plus fiat generated crypto
        # source under a separate license. Preserve every nested notice of the actual vendor
        # tree, including these known files; missing/moved expected files need review.
        vendor = root / "aws-lc"
        require(vendor.is_dir() and not vendor.is_symlink(), f"AWS-LC vendor tree missing: {label}")
        candidates.add(vendor / "LICENSE")
        candidates.add(vendor / "third_party" / "fiat" / "LICENSE")
    if package["name"] == "ring":
        candidates.update({root / "src" / "polyfill" / "once_cell" / "LICENSE-APACHE",
                           root / "src" / "polyfill" / "once_cell" / "LICENSE-MIT",
                           root / "third_party" / "fiat" / "LICENSE"})
    if package["name"] == "tracing-core":
        candidates.add(root / "src" / "spin" / "LICENSE")
    result = []
    for path in sorted(candidates):
        resolved = path.resolve()
        require(resolved.is_relative_to(root) and resolved.is_file(), f"missing/unsafe notice file: {label}")
        # Preserve distribution text and per-file attribution instead of guessing an SPDX template.
        relative = resolved.relative_to(root).as_posix()
        require(bool(re.fullmatch(r"[A-Za-z0-9_./+ -]+",relative)),f"unexpected notice filename: {label}")
        raw = resolved.read_bytes()
        result.append(Text(relative, sha(raw), checked_text(raw, label)))
    require(bool(result), f"crate contains no actual license/notice text; manual provenance review needed: {label}")
    return sorted(set(result), key=lambda t: (t.relative_name, t.digest))


def fence(text: str) -> str:
    longest = max((len(x) for x in re.findall(r"~+", text)), default=0)
    marker = "~" * max(4, longest + 1)
    end = "" if text.endswith("\n") else "\n"
    return f"{marker}text\n{text}{end}{marker}\n"


def toolchain_notice() -> tuple[str, bytes]:
    version = run(["rustc", "--version"], "Rust compiler unavailable").decode("utf-8").strip()
    require(version.startswith("rustc ") and len(version) < 150, "unexpected compiler version")
    sysroot = Path(run(["rustc", "--print", "sysroot"], "Rust compiler sysroot unavailable").decode("utf-8").strip()).resolve()
    path = sysroot / "share" / "doc" / "rust" / "COPYRIGHT-library.html"
    require(path.is_file() and path.resolve().is_relative_to(sysroot), "installed Rust standard-library COPYRIGHT-library.html missing; use the complete matching Rust toolchain notice")
    raw = path.read_bytes()
    require(0 < len(raw) < 8 * 1024 * 1024 and b"copyright" in raw[:10000].lower(), "unexpected Rust standard-library notice")
    return version, raw


def render(metadata: dict, target: str, features: list[str], no_default: bool,
           whatwg: list[Text], compiler: str, stdlib: bytes, repository_root: Path | None = None) -> str:
    packages = {p["id"]: p for p in metadata["packages"]}
    scopes = dependency_scopes(metadata)
    root_package = packages[metadata["resolve"]["root"]]
    root_label = package_label(root_package)
    workspace = Path(metadata["workspace_root"]).resolve()
    repo = repository_root.resolve() if repository_root else workspace
    require(workspace.is_relative_to(repo), "resolved workspace outside reviewed repository")
    lock = workspace / "Cargo.lock"
    require(lock.is_file() and lock.resolve().is_relative_to(repo), "resolved workspace lockfile missing/unsafe")
    # Known first-party path packages only; do not silently treat an unlicensed local dependency
    # as a SpaceCorps work or assign a first-party license.
    local = []
    third_party = []
    unique_texts: dict[str, Text] = {}
    grouped: dict[str, list[str]] = defaultdict(list)
    for pid, scope in scopes.items():
        package = packages[pid]
        label = package_label(package)
        if package.get("source") is None:
            require((package["name"] == "space-browser" or package["name"].startswith("space-browser-")) and Path(package["manifest_path"]).resolve().is_relative_to(repo), f"unclassified local/external path dependency: {label}")
            local.append(label)
            continue
        notices = collect_package_notices(package)
        license_expression = package.get("license") or "See declared license file"
        require(len(license_expression) <= 250 and "\n" not in license_expression, f"invalid license expression: {label}")
        scope_label = "runtime" if "runtime" in scope else "build/proc-macro"
        third_party.append((label, scope_label, license_expression, notices, sha(package["source"].encode())[:12]))
        for t in notices:
            unique_texts.setdefault(t.digest, t)
            grouped[t.digest].append(f"{label} / {t.relative_name}")
    require(bool(third_party), "no third-party dependencies found; verify correct application manifest")
    for t in whatwg:
        unique_texts.setdefault(t.digest, t)
        grouped[t.digest].append(f"WHATWG / {t.relative_name}")
    require(sum(len(t.content.encode("utf-8")) for t in unique_texts.values()) <= MAX_TOTAL_BYTES, "notice bundle exceeds review size limit")
    identifiers = {digest: f"N{n:03}" for n, digest in enumerate(sorted(unique_texts), 1)}
    options = ("no default features" if no_default else "default features") + (", extra features: " + ", ".join(sorted(features)) if features else "")
    rows = ["# Third-party notices", "", "Generated from locked package source notices for the indicated application/target. This document applies to third-party material only. It does not declare or grant a license for Space Browser's first-party source code.",
            "", f"- Application: `{root_label}`", f"- Cargo target: `{target}`", f"- Resolved features: {options}", f"- Workspace Cargo.lock canonical LF SHA-256: `{sha(lock.read_bytes().replace(bytes([13,10]), bytes([10])))}`", f"- Rust toolchain: `{compiler}`", f"- Rust standard-library notices: `{TOOLCHAIN_COPYRIGHT}` (SHA-256 `{sha(stdlib)}`), the unchanged library copyright report from this compiler's installed distribution. This companion is generated into the binary staging directory rather than tracked in this source repository; ship it alongside this notice.",
            f"- Target-reachable third-party crate packages: {len(third_party)} ({sum(s=='runtime' for _,s,*_ in third_party)} normal/runtime graph; {sum(s=='build/proc-macro' for _,s,*_ in third_party)} build/proc-macro only, conservatively included; dev-only and off-target graph excluded).",
            "- First-party path packages (not licensed by this document): " + ", ".join(sorted(local)) + ".", "", "The declared licenses below are Cargo package facts, not a new license choice. All actual root and nested package license/notice files, including explicit known native backend and polyfill notices, are reproduced; identical source files are grouped by SHA-256 without dropping package attribution. The graph is the enabled Cargo target dependency graph, not a claim that every source file is linked into a particular binary. Review additional native assets, fonts, OS redistributables or other bundled binaries separately.", "", "## WHATWG HTML named character reference data", ""]
    for t in whatwg:
        rows.append(f"- `{t.relative_name}`: [{identifiers[t.digest]}](#{identifiers[t.digest].lower()})")
    rows.extend(["", "## Cargo packages", "", "| Package | Scope | Declared license | Exact notice file(s) |", "|---|---|---|---|"])
    for label, scope, lic, notices, source in sorted(third_party, key=lambda x:(x[0],x[4])):
        files = "<br>".join(f"`{t.relative_name}` [{identifiers[t.digest]}](#{identifiers[t.digest].lower()})" for t in notices)
        rows.append(f"| {label} | {scope} | {lic.replace('|',chr(92)+'|')} | {files} |")
    rows.extend(["", "## Exact notice texts", ""])
    for digest, t in sorted(unique_texts.items()):
        ident = identifiers[digest]
        rows.extend([f"### {ident}", "", f"Source digest SHA-256 (crate raw bytes; repository notice text canonical LF): `{digest}`", "", "Applies to:"])
        rows.extend(f"- `{label}`" for label in sorted(set(grouped[digest])))
        rows.extend(["", fence(t.content)])
    return "\n".join(rows).rstrip() + "\n"


def whatwg_notices() -> list[Text]:
    out = []
    for rel in ("data/NOTICE.md", "data/BSD-3-Clause.txt"):
        path = ROOT / rel
        require(path.is_file(), f"required WHATWG notice missing: {rel}")
        raw = path.read_bytes()
        canonical = checked_text(raw, rel)
        out.append(Text(rel, sha(canonical.encode("utf-8")), canonical))
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest-path", type=Path, required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--features", action="append", default=[])
    parser.add_argument("--no-default-features", action="store_true")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--check", action="store_true", help="compare reviewed notice bytes, no writes")
    args = parser.parse_args()
    try:
        require(bool(re.fullmatch(r"[A-Za-z0-9_\-]+", args.target)), "invalid target triple")
        require(all(re.fullmatch(r"[A-Za-z0-9_./+,\-]+", s) for s in args.features), "invalid feature selector")
        metadata = cargo_metadata(args.manifest_path, args.target, args.features, args.no_default_features)
        compiler, stdlib = toolchain_notice()
        repo = Path(run(["git", "-C", str(args.manifest_path.resolve().parent), "rev-parse", "--show-toplevel"], "application repository root unavailable").decode("utf-8").strip())
        result = render(metadata, args.target, args.features, args.no_default_features, whatwg_notices(), compiler, stdlib, repo).encode("utf-8")
        companion = args.output.with_name(TOOLCHAIN_COPYRIGHT)
        if args.check:
            require(args.output.is_file() and args.output.read_bytes() == result, "reviewed notice out of date for exact lock, features, target, toolchain or crate notices")
            if companion.exists():
                require(companion.read_bytes() == stdlib, "standard-library companion differs from installed compiler notice")
            print(f"Notice verified: {sha(result)}; standard-library companion {sha(stdlib)}")
        else:
            require(args.output.parent.is_dir(), "output directory must already exist")
            companion.write_bytes(stdlib)
            args.output.write_bytes(result)
            print(f"Notice generated: {sha(result)}; standard-library companion {sha(stdlib)}")
    except (NoticeError, OSError, ValueError, KeyError) as exc:
        # OSError messages may contain host paths. Print only our explicit, sanitized failures.
        print(f"Notice generation refused: {exc if isinstance(exc, NoticeError) else 'missing/unreadable or invalid local input'}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
