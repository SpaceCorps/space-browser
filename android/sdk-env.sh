#!/usr/bin/env bash
# Source this on the official Ubuntu 24.04 GitHub image or equivalent provisioned SDK host.
export ANDROID_HOME="${ANDROID_HOME:-/usr/local/lib/android/sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
if [[ ! -x "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" ]]; then echo 'Pinned Android SDK command line tools unavailable on this build host' >&2; return 1; fi
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
