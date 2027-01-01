"""Require reviewed notice bytes for both exact locked Android target graphs."""
import hashlib, shutil, subprocess, sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
out = Path(sys.argv[1]); ndk = Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
for target, filename in (
    ("aarch64-linux-android", "ANDROID_AARCH64_NOTICES.md"),
    ("x86_64-linux-android", "ANDROID_X86_64_NOTICES.md"),
):
    reviewed = ROOT / "android" / "notices" / filename
    subprocess.run([sys.executable, "-B", str(ROOT / "scripts/generate_third_party_notices.py"),
                    "--manifest-path", str(ROOT / "android/Cargo.toml"), "--target", target,
                    "--output", str(reviewed), "--check"], check=True)
    shutil.copyfile(reviewed, out / filename)
sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
stdlib = sysroot / "share/doc/rust/COPYRIGHT-library.html"
if not stdlib.is_file(): raise SystemExit("Rust standard library copyright report missing")
shutil.copyfile(stdlib, out / "RUST_STDLIB_COPYRIGHT.html")
shutil.copyfile(ROOT / "data/NOTICE.md", out / "WHATWG_NOTICE.md")
shutil.copyfile(ROOT / "data/BSD-3-Clause.txt", out / "WHATWG_BSD-3-Clause.txt")
notice = ndk / "NOTICE"
if not notice.is_file(): raise SystemExit("Android NDK distribution notice missing")
shutil.copyfile(notice, out / "NDK_NOTICE.txt")
for name in ("NOTICE.toolchain", "LICENSE"):
    path = ndk / name
    if path.is_file(): shutil.copyfile(path, out / ("NDK_" + name + ".txt"))
compiler = subprocess.check_output(["rustc", "--version"], text=True).strip()
(out / "README.txt").write_text("Space Browser Android preview distribution notices.\nRust first-party packages: space-browser, space-browser-android, space-browser-raster. Exact reviewed target graphs and dependency notices accompany this APK.\nCompiler: " + compiler + "\nActual compiler, WHATWG and Android NDK notices accompany the APK. This does not grant a first-party source license.\n", encoding="utf-8")
for path in sorted(out.iterdir()):
    print(path.name, hashlib.sha256(path.read_bytes()).hexdigest())
