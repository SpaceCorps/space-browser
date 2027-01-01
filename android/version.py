"""Android versionCode and exact shared-release version validation, no side effects."""
import re, sys, tomllib
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]

def version_code(version):
    m = re.fullmatch(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", version)
    if not m:
        raise ValueError("bad Android release version")
    major, minor, patch = map(int, m.groups())
    if minor > 999 or patch > 999:
        raise ValueError("minor/patch exceed monotonic versionCode encoding")
    code = major * 1_000_000 + minor * 1000 + patch
    if not 1 <= code <= 2_100_000_000:
        raise ValueError("versionCode outside Android range")
    return code

def current_version():
    versions = [tomllib.loads((ROOT / manifest).read_text(encoding="utf-8"))["package"]["version"] for manifest in ("Cargo.toml", "native_shell/Cargo.toml", "android/Cargo.toml")]
    if len(set(versions)) != 1:
        raise ValueError("shared release manifests have different versions")
    return versions[0]

if __name__ == "__main__":
    version = current_version()
    if len(sys.argv) > 1 and sys.argv[1] != "v" + version:
        raise SystemExit("Android manifest version does not match exact release tag")
    print(version, version_code(version))
