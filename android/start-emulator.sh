#!/usr/bin/env bash
set -euo pipefail
: "${ANDROID_HOME:?Android SDK required}"
IMAGE='system-images;android-35;google_apis;x86_64'
[[ -c /dev/kvm ]] || { echo 'KVM is unavailable: actual emulator smoke cannot be certified' >&2; exit 1; }
sudo chmod a+rw /dev/kvm
sdkmanager --install emulator platform-tools "$IMAGE"
printf 'no\n' | avdmanager create avd --force --name sb-preview --package "$IMAGE" --device 'pixel_2'
"$ANDROID_HOME/emulator/emulator" -avd sb-preview -no-window -no-audio -no-snapshot -wipe-data -gpu swiftshader_indirect -accel on > "$RUNNER_TEMP/sb-emulator.log" 2>&1 &
for _ in {1..120}; do if [[ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" == 1 ]]; then adb shell input keyevent 82; exit 0; fi; sleep 5; done
cat "$RUNNER_TEMP/sb-emulator.log" >&2; exit 1
