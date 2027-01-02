#!/usr/bin/env bash
# Linux build host with pinned official Android SDK/NDK, JDK 17+ and Rust 1.101.0.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
: "${ANDROID_HOME:?Android SDK root required}"
SDK_PLATFORM=35
BUILD_TOOLS=35.0.0
NDK_VERSION=29.0.14206865
MIN_API=26
BT="$ANDROID_HOME/build-tools/$BUILD_TOOLS"
NDK="$ANDROID_HOME/ndk/$NDK_VERSION"
TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
JAR="$ANDROID_HOME/platforms/android-$SDK_PLATFORM/android.jar"
for f in "$BT/aapt2" "$BT/d8" "$BT/zipalign" "$BT/apksigner" "$TOOLCHAIN/aarch64-linux-android${MIN_API}-clang" "$TOOLCHAIN/x86_64-linux-android${MIN_API}-clang" "$JAR"; do test -f "$f" || { echo "Missing pinned SDK component: $(basename "$f")" >&2; exit 1; }; done
read -r VERSION CODE < <(python3 android/version.py "$@")
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$CODE" =~ ^[0-9]+$ ]]
OUT="${ANDROID_OUT:-$ROOT/android/out}"
mkdir -p "$OUT"
OUT="$(realpath "$OUT")"
STAGE="$(mktemp -d)"
trap 'rm -rf -- "$STAGE"' EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$STAGE/target}"
mkdir -p "$STAGE/lib/arm64-v8a" "$STAGE/lib/x86_64" "$STAGE/classes" "$STAGE/dex" "$STAGE/assets/notices"
# Preview metadata is explicit opt-in, never inferred from ambient GitHub
# environment. The tagged release lane refuses any preview request.
preview_checked=""
if [[ -v SPACE_BROWSER_PREVIEW_SHA || -v SPACE_BROWSER_PREVIEW_RUN || -v SPACE_BROWSER_PREVIEW_ATTEMPT ]]; then
  preview_checked="$(git rev-parse HEAD)"
fi
python3 android/preview_identity.py stage "$VERSION" "$#" "$preview_checked" "$STAGE/assets/ci-preview.txt"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/aarch64-linux-android${MIN_API}-clang"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$TOOLCHAIN/x86_64-linux-android${MIN_API}-clang"
for config in 'aarch64-linux-android arm64-v8a aarch64-linux-android' 'x86_64-linux-android x86_64 x86_64-linux-android'; do
  read -r target abi triple <<< "$config"
  cargo build --offline --locked --release --manifest-path android/Cargo.toml --target "$target" --lib -j 2
  "$TOOLCHAIN/$triple${MIN_API}-clang" -std=c17 -O2 -Wall -Wextra -Werror -fPIC -fvisibility=hidden -shared -o "$STAGE/lib/$abi/libspace_browser_android.so" android/jni/bridge.c "$CARGO_TARGET_DIR/$target/release/libspace_browser_android.a" -Wl,--exclude-libs,ALL -Wl,--gc-sections -Wl,--no-undefined -Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384 -Wl,-z,relro,-z,now -ldl -llog -lm -latomic
  "$TOOLCHAIN/llvm-strip" --strip-unneeded "$STAGE/lib/$abi/libspace_browser_android.so"
  "$TOOLCHAIN/llvm-readelf" -lW "$STAGE/lib/$abi/libspace_browser_android.so" | awk '$1=="LOAD"{n++;if($NF!="0x4000"&&$NF!="0x10000")bad++}END{if(n==0||bad)exit 1}'
done
python3 android/stage_notices.py "$STAGE/assets/notices" "$NDK"
"$BT/aapt2" compile --dir android/res -o "$STAGE/resources.zip"
"$BT/aapt2" link -I "$JAR" --manifest android/AndroidManifest.xml --min-sdk-version "$MIN_API" --target-sdk-version "$SDK_PLATFORM" --version-code "$CODE" --version-name "$VERSION" -o "$STAGE/unaligned.apk" "$STAGE/resources.zip"
javac --release 8 -encoding UTF-8 -classpath "$JAR" -d "$STAGE/classes" android/java/tech/spacecorps/browser/*.java
jar cf "$STAGE/classes.jar" -C "$STAGE/classes" .
"$BT/d8" --release --min-api "$MIN_API" --lib "$JAR" --output "$STAGE/dex" "$STAGE/classes.jar"
cp "$STAGE/dex/classes.dex" "$STAGE/classes.dex"
(cd "$STAGE" && zip -q unaligned.apk classes.dex && zip -q -0 -r unaligned.apk lib && zip -q -r unaligned.apk assets)
FILE="space-browser-v$VERSION-android-unsigned.apk"
"$BT/zipalign" -f -P 16 4 "$STAGE/unaligned.apk" "$OUT/$FILE"
"$BT/zipalign" -c -P 16 4 "$OUT/$FILE"
python3 android/preview_identity.py verify "$OUT/$FILE" "$VERSION" "$#" "$preview_checked"
"$BT/aapt2" dump badging "$OUT/$FILE" | tee "$OUT/badging.txt"
grep -Fq "package: name='tech.spacecorps.browser' versionCode='$CODE' versionName='$VERSION'" "$OUT/badging.txt"
grep -Fq "launchable-activity: name='tech.spacecorps.browser.MainActivity'" "$OUT/badging.txt"
"$BT/aapt2" dump permissions "$OUT/$FILE" | tee "$OUT/permissions.txt"
[[ "$(grep '^uses-permission:' "$OUT/permissions.txt")" == "uses-permission: name='android.permission.INTERNET'" ]]
! grep -q '^uses-permission-sdk-' "$OUT/permissions.txt"
"$BT/aapt2" dump xmltree "$OUT/$FILE" --file AndroidManifest.xml > "$OUT/manifest-tree.txt"
# The packaged manifest (not just source) must retain a single, private,
# permission-isolated codec service before any APK can be distributed.
python3 - "$OUT/manifest-tree.txt" <<'PY'
import re,sys
lines=open(sys.argv[1], encoding="utf-8").read().splitlines()
sections=[]
for i,line in enumerate(lines):
    match=re.match(r"^( +)E: service \(line=",line)
    if not match:
        continue
    depth=len(match.group(1))
    end=i+1
    while end<len(lines):
        next_element=re.match(r"^( +)E: ", lines[end])
        if next_element and len(next_element.group(1))<=depth:
            break
        end+=1
    sections.append("\n".join(lines[i:end]))
required=('android:name(0x01010003)=".DecodeService"', 'android:exported(0x01010010)=false',
          'android:process(0x01010011)=":raster"', 'android:isolatedProcess(0x010103a9)=true')
if len(sections)!=1 or not all(item in sections[0] for item in required):
    raise SystemExit("Packaged isolated decoder manifest mismatch")
PY
python3 - "$OUT/$FILE" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    names=set(z.namelist())
    for name in ('AndroidManifest.xml','classes.dex','lib/arm64-v8a/libspace_browser_android.so','lib/x86_64/libspace_browser_android.so','assets/notices/RUST_STDLIB_COPYRIGHT.html','assets/notices/NDK_NOTICE.txt','assets/notices/ANDROID_AARCH64_NOTICES.md','assets/notices/ANDROID_X86_64_NOTICES.md'):
        assert name in names, name
    assert {n for n in names if n.startswith('lib/') and n.endswith('.so')} == {'lib/arm64-v8a/libspace_browser_android.so','lib/x86_64/libspace_browser_android.so'}
    assert z.testzip() is None
PY
(cd "$OUT" && sha256sum "$FILE" > "$FILE.sha256")
printf 'Aligned unsigned candidate only: %s\n' "$OUT/$FILE"
