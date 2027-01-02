#!/usr/bin/env python3
"""Offline verification of the owned tracker rule tables. No network or writes."""
import argparse
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
HEADER = "# Space Browser owned measurement-host rules v1: kind<TAB>host<TAB>evidence-id"
RULES = ROOT / "privacy/tracker-hosts.tsv"
RUST = ROOT / "network/src/lib.rs"
JAVA = ROOT / "android/java/tech/spacecorps/browser/SafeHttps.java"
MAX_DATA = 64 * 1024
MAX_SOURCE = 1024 * 1024
MAX_EXACT = 512
MAX_SUFFIX = 16
EVIDENCE = frozenset({"google", "mixpanel", "amplitude", "segment", "datadog"})
# Dedicated suffix zones need explicit review, not merely a syntactically valid host.
REVIEWED_SUFFIX = frozenset({"google-analytics.com"})
LABEL = re.compile(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\Z")


def bounded_read(path, cap):
    # Fixed checkout paths only. This is a trusted repository check, not a
    # sandbox for attacker-controlled paths or concurrent filesystem mutation.
    if path.is_symlink() or not path.is_file():
        raise ValueError("expected an ordinary checkout file")
    with path.open("rb") as stream:
        data = stream.read(cap + 1)
    if len(data) > cap:
        raise ValueError("file exceeds configured byte cap")
    return data


def valid_host(host):
    return (
        1 <= len(host) <= 253
        and "." in host
        and all(LABEL.fullmatch(label) for label in host.split("."))
        # Conservative reviewed DNS names only: a numeric or 0x... final
        # component can be interpreted as a noncanonical IPv4 address by URL
        # parsers. Require an ASCII letter at the start of the final label.
        and "a" <= host.rsplit(".", 1)[1][:1] <= "z"
        and host.rsplit(".", 1)[1] not in
        {"localhost", "local", "lan", "internal", "home", "onion", "test",
         "invalid", "example", "arpa"}
    )


def parse_rules(raw):
    if len(raw) > MAX_DATA:
        raise ValueError("rule data cap")
    # Do not accept CRLF, BOM, Unicode aliases, control bytes or noncanonical
    # whitespace. Exactly one header, no hidden comments or ignored bad rows.
    text = raw.decode("ascii")
    if not text.endswith("\n") or "\r" in text:
        raise ValueError("rule framing")
    lines = text[:-1].split("\n")
    if not lines or lines[0] != HEADER:
        raise ValueError("rule header")
    rows = []
    hosts = set()
    exact, suffix = [], []
    for line in lines[1:]:
        fields = line.split("\t")
        if len(fields) != 3:
            raise ValueError("expected three rule fields")
        kind, host, evidence = fields
        if kind not in {"exact", "suffix"} or not valid_host(host):
            raise ValueError("invalid rule")
        if evidence not in EVIDENCE:
            raise ValueError("unknown provenance ID")
        if host in hosts:
            raise ValueError("duplicate host")
        hosts.add(host)
        if kind == "suffix":
            if host not in REVIEWED_SUFFIX:
                raise ValueError("suffix not explicitly reviewed")
            suffix.append(host)
        else:
            exact.append(host)
        rows.append((kind, host, evidence))
        if len(exact) > MAX_EXACT or len(suffix) > MAX_SUFFIX:
            raise ValueError("rule count cap")
    if not rows or rows != sorted(rows):
        raise ValueError("unsorted or empty rule data")
    if not suffix or not exact:
        raise ValueError("required rule class absent")
    for zone in suffix:
        for host in hosts:
            if host != zone and host.endswith("." + zone):
                raise ValueError("overlapping suffix entry")
    return exact, suffix


def marker(language):
    indent = "" if language == "rust" else "    "
    return (
        indent + "// BEGIN GENERATED TRACKER HOSTS (privacy/tracker-hosts.tsv)",
        indent + "// END GENERATED TRACKER HOSTS",
    )


def render(language, exact, suffix):
    begin, end = marker(language)
    if language == "rust":
        body = [begin, "const TRACKER_EXACT: &[&str] = &["]
        body.extend(f'    "{host}",' for host in exact)
        body.append("];")
        # A reviewed single suffix is currently the only permitted zone.
        if len(suffix) == 1:
            body.append(f'const TRACKER_SUFFIX: &[&str] = &["{suffix[0]}"];')
        else:
            body.append("const TRACKER_SUFFIX: &[&str] = &[")
            body.extend(f'    "{host}",' for host in suffix)
            body.append("];")
        body.append(end)
    elif language == "java":
        body = [begin, "    private static final String[] TRACKER_EXACT = {"]
        body.extend(f'        "{host}",' for host in exact)
        body.extend(["    };", "    private static final String[] TRACKER_SUFFIX = {"])
        body.extend(f'        "{host}",' for host in suffix)
        body.extend(["    };", end])
    else:
        raise ValueError("unknown table language")
    return "\n".join(body) + "\n"


def check_source(raw, language, expected):
    text = raw.decode("utf-8")
    begin, end = marker(language)
    # Exact whole-line markers, exactly once, in order.
    lines = text.splitlines(keepends=True)
    starts = [i for i, line in enumerate(lines) if line == begin + "\n"]
    stops = [i for i, line in enumerate(lines) if line == end + "\n"]
    if len(starts) != 1 or len(stops) != 1 or starts[0] >= stops[0]:
        raise ValueError("missing, duplicated or reversed table marker")
    if "".join(lines[starts[0]:stops[0] + 1]) != expected:
        raise ValueError("generated tracker table mismatch")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="compare embedded tables (default)")
    mode.add_argument("--emit", choices=("rust", "java"), help="print exact generated table only")
    args = parser.parse_args()
    try:
        exact, suffix = parse_rules(bounded_read(RULES, MAX_DATA))
        if args.emit:
            sys.stdout.write(render(args.emit, exact, suffix))
            return 0
        check_source(bounded_read(RUST, MAX_SOURCE), "rust", render("rust", exact, suffix))
        check_source(bounded_read(JAVA, MAX_SOURCE), "java", render("java", exact, suffix))
    except (OSError, UnicodeError, ValueError):
        # Do not echo arbitrary malformed data or paths to logs.
        print("Tracker rule check refused invalid or inconsistent source.", file=sys.stderr)
        return 1
    print(f"Tracker policy parity: {len(exact)} exact + {len(suffix)} suffix rules")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
