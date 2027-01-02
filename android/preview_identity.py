"""Bounded identity for ephemeral Android CI previews, never release versions."""
import os
import re
import sys
import zipfile
from pathlib import Path
from version import version_code

ASSET = "assets/ci-preview.txt"
MAX_BYTES = 128
KEYS = ("SPACE_BROWSER_PREVIEW_SHA", "SPACE_BROWSER_PREVIEW_RUN", "SPACE_BROWSER_PREVIEW_ATTEMPT")


def identity(version, sha, run, attempt):
    # Reuse the actual version rules, cap before conversion/parsing.
    if len(version) > 16:
        raise ValueError("preview base version")
    version_code(version)
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError("preview source SHA")
    if not re.fullmatch(r"[1-9][0-9]{0,19}", run):
        raise ValueError("preview CI run")
    if not re.fullmatch(r"[1-9][0-9]{0,9}", attempt):
        raise ValueError("preview CI attempt")
    result = f"{version}\n{sha}\n{run}\n{attempt}\n".encode("ascii")
    if len(result) > MAX_BYTES:
        raise ValueError("preview identity size")
    return result


def requested(version, environ, tagged, checked_sha):
    present = [key in environ for key in KEYS]
    if not any(present):
        return None
    if tagged or not all(present):
        raise ValueError("preview identity forbidden for tagged or partial build")
    sha, run, attempt = (environ[key] for key in KEYS)
    if sha != checked_sha:
        raise ValueError("preview source does not match checked-out commit")
    return identity(version, sha, run, attempt)


def filename(version, sha, run, attempt):
    identity(version, sha, run, attempt)
    return f"space-browser-v{version}-android-ci-{sha[:12]}-run{run}-a{attempt}.apk"


def verify(apk, expected):
    with zipfile.ZipFile(apk) as archive:
        entries = [info for info in archive.infolist() if info.filename == ASSET]
        if expected is None:
            if entries:
                raise ValueError("preview asset in non-preview build")
            return
        if len(entries) != 1 or entries[0].file_size > MAX_BYTES:
            raise ValueError("missing, duplicate or oversized preview identity")
        if archive.read(entries[0]) != expected:
            raise ValueError("packaged preview identity mismatch")


def main(argv):
    mode, *args = argv
    if mode == "stage" and len(args) == 4:
        version, arg_count, checked_sha, path = args
        value = requested(version, os.environ, arg_count != "0", checked_sha)
        if value is not None:
            with Path(path).open("xb") as out:
                out.write(value)
        return
    if mode == "verify" and len(args) == 4:
        apk, version, arg_count, checked_sha = args
        # Recompute the expected channel from explicit inputs. A missing
        # staged asset cannot accidentally be accepted for a preview build.
        verify(apk, requested(version, os.environ, arg_count != "0", checked_sha))
        return
    if mode == "filename" and len(args) == 4:
        print(filename(*args))
        return
    raise ValueError("bad preview identity command")


if __name__ == "__main__":
    main(sys.argv[1:])
