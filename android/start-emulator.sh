#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/sdk-env.sh"
IMAGE='system-images;android-35;google_apis;x86_64'
[[ -c /dev/kvm ]] || { echo 'KVM is unavailable: actual emulator smoke cannot be certified' >&2; exit 1; }
sudo chmod a+rw /dev/kvm
sdkmanager --install emulator platform-tools "$IMAGE"
# Same explicit private AVD location for avdmanager and emulator, regardless of
# the hosted image's inherited legacy Android SDK/home variables.
export HOME="$RUNNER_TEMP/sb-emulator-home"
export ANDROID_USER_HOME="$HOME/.android"
export ANDROID_SDK_HOME="$HOME"
export ANDROID_AVD_HOME="$ANDROID_USER_HOME/avd"
mkdir -p "$ANDROID_AVD_HOME"
printf 'no\n' | avdmanager create avd --force --name sb-preview --package "$IMAGE" --device 'pixel_2' --path "$ANDROID_AVD_HOME/sb-preview.avd"
test -f "$ANDROID_AVD_HOME/sb-preview.ini" || { echo 'AVD manager failed to register the exact disposable AVD' >&2; exit 1; }
"$ANDROID_HOME/emulator/emulator" -list-avds | grep -Fxq sb-preview || { echo 'Emulator could not resolve the exact disposable AVD' >&2; exit 1; }
"$ANDROID_HOME/emulator/emulator" -avd sb-preview -no-window -no-audio -no-snapshot -wipe-data -no-boot-anim -gpu swiftshader_indirect -accel on -cores 2 -memory 2048 > "$RUNNER_TEMP/sb-emulator.log" 2>&1 &
pid=$!
for _ in {1..120}; do
  if ! kill -0 "$pid" 2>/dev/null; then wait "$pid" || true; echo 'Emulator exited before Android boot'; cat "$RUNNER_TEMP/sb-emulator.log" >&2; exit 1; fi
  if [[ "$(timeout 5s adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" == 1 ]]; then timeout 10s adb shell input keyevent 82; exit 0; fi
  sleep 5
done
cat "$RUNNER_TEMP/sb-emulator.log" >&2; exit 1
