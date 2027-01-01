"""Strict Android 15 emulator OS process-table witness for the decoder fixture.

ActivityManager names a non-shared isolated service as its declared process
name plus ':' plus its fully qualified service class. Only that exact process
and the exact installed host package are eligible. No generic prefix match.
"""
import re
import sys

PACKAGE = "tech.spacecorps.browser"
WORKER = PACKAGE + ":raster:" + PACKAGE + ".DecodeService"
MAX_TABLE = 1024 * 1024


def witness(raw: str, installed_uid: int) -> list[tuple[int, int, str]]:
    if len(raw.encode("utf-8")) > MAX_TABLE or not 0 < installed_uid < 2**31:
        raise ValueError("Invalid process witness input")
    found: dict[str, tuple[int, int, str]] = {}
    for line in raw.splitlines():
        fields = line.split()
        if len(fields) < 3 or fields[2] not in (PACKAGE, WORKER):
            continue
        if len(fields) != 3 or not all(re.fullmatch(r"[0-9]{1,10}", v) for v in fields[:2]):
            raise ValueError("Invalid exact process row")
        uid, pid, name = int(fields[0]), int(fields[1]), fields[2]
        if not (0 < uid < 2**31 and 0 < pid < 2**31) or name in found:
            raise ValueError("Invalid or duplicate process row")
        found[name] = (uid, pid, name)
    if set(found) != {PACKAGE, WORKER}:
        raise ValueError("Missing simultaneous exact host/isolated service rows")
    host, worker = found[PACKAGE], found[WORKER]
    if host[0] != installed_uid or worker[0] == host[0] or worker[1] == host[1]:
        raise ValueError("Independent process UID/PID witness mismatch")
    return [host, worker]


def main() -> int:
    try:
        if len(sys.argv) != 2 or not re.fullmatch(r"[0-9]{1,10}", sys.argv[1]):
            raise ValueError("Invalid installed package UID")
        rows = witness(sys.stdin.read(MAX_TABLE + 1), int(sys.argv[1]))
    except ValueError:
        # The caller retains only bounded app-name diagnostics on failure.
        return 1
    for uid, pid, name in rows:
        print(uid, pid, name)
    return 0


if __name__ == "__main__":
    sys.exit(main())
