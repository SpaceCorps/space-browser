#!/usr/bin/env bash
set -euo pipefail
app="$(realpath "$1")"; fixture="$(realpath "$2")"; evidence="$(realpath -m "$3")"
mkdir -p "$evidence"
[[ "$(adb shell getprop ro.kernel.qemu | tr -d '\r')" == 1 ]] || { echo 'Refusing non-emulator'; exit 1; }
adb install --no-streaming "$app"
trap 'adb uninstall tech.spacecorps.browser.decodefixture >/dev/null 2>&1 || true; adb uninstall tech.spacecorps.browser >/dev/null 2>&1 || true' EXIT
adb install --no-streaming "$fixture"
timeout 90s adb shell am instrument -w -r tech.spacecorps.browser.decodefixture/tech.spacecorps.browser.DecoderInstrumentation > "$evidence/decoder-isolation.txt" 2>&1 &
instrument=$!
# Independent OS process-table witness from the disposable emulator; capture
# only the two actual app processes, not the general process list.
for _ in {1..300}; do
    rows="$(adb shell ps -A -o UID,PID,NAME | tr -d '\r' | awk '$3=="tech.spacecorps.browser"||$3=="tech.spacecorps.browser:raster" {print $1,$2,$3}')"
    if awk '$3=="tech.spacecorps.browser"{a=$1} $3=="tech.spacecorps.browser:raster"{b=$1} END{exit !(a!=""&&b!=""&&a!=b)}' <<<"$rows"; then
        printf '%s\n' "$rows" > "$evidence/decoder-process-uids.txt"
        break
    fi
    kill -0 "$instrument" 2>/dev/null || break
    sleep .1
done
wait "$instrument"
cat "$evidence/decoder-isolation.txt"
test -s "$evidence/decoder-process-uids.txt"
cat "$evidence/decoder-process-uids.txt"
grep -Fq 'PASS: isolated UID, denied INTERNET/private fixture, exact Rust RGBA, malformed/MIME/limit/stale/deadline rejection, worker death and recovery' "$evidence/decoder-isolation.txt"
grep -Fq 'INSTRUMENTATION_CODE: -1' "$evidence/decoder-isolation.txt"
