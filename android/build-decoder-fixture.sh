#!/usr/bin/env bash
# Build isolated-service fixture only, no signing, installation or publishing.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${ANDROID_HOME:?SDK required}"
OUT="$(realpath -m "$1")"
mkdir -p "$OUT"
stage="$(mktemp -d)"
trap 'rm -rf -- "$stage"' EXIT
jar="$ANDROID_HOME/platforms/android-35/android.jar"
bt="$ANDROID_HOME/build-tools/35.0.0"
mkdir -p "$stage/classes" "$stage/fixtureclasses" "$stage/dex"
javac --release 8 -encoding UTF-8 -classpath "$jar" -d "$stage/classes" android/java/tech/spacecorps/browser/*.java
javac --release 8 -encoding UTF-8 -classpath "$jar:$stage/classes" -d "$stage/fixtureclasses" android/instrumentation/tech/spacecorps/browser/DecoderInstrumentation.java
# Do not package the application classes into the fixture; the app being
# independently installed contains the actual broker and native service.
(cd "$stage/fixtureclasses" && jar cf "$stage/fixture.jar" tech/spacecorps/browser/DecoderInstrumentation*.class)
"$bt/d8" --release --min-api 26 --lib "$jar" --classpath "$stage/classes" --output "$stage/dex" "$stage/fixture.jar"
"$bt/aapt2" link -I "$jar" --manifest android/instrumentation/AndroidManifest.xml -A android/instrumentation/assets --min-sdk-version 26 --target-sdk-version 35 --version-code 1 --version-name 1 -o "$stage/fixture.apk"
(cd "$stage/dex" && zip -q "$stage/fixture.apk" classes.dex)
"$bt/zipalign" -f 4 "$stage/fixture.apk" "$OUT/decoder-fixture-unsigned.apk"
