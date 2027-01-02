#!/usr/bin/env bash
set -euo pipefail
app="$(realpath "$1")"; fixture="$(realpath "$2")"; evidence="$(realpath -m "$3")"
cd "$(dirname "$0")/.."
mkdir -p "$evidence"
for prior in decoder-isolation.txt decoder-process-uids.txt decoder-process-diagnostics.txt; do
    if [[ -e "$evidence/$prior" || -L "$evidence/$prior" ]]; then
        echo 'Refusing reused decoder evidence output' >&2
        exit 1
    fi
done
[[ "$(adb shell getprop ro.kernel.qemu | tr -d '\r')" == 1 ]] || { echo 'Refusing non-emulator'; exit 1; }
adb install --no-streaming "$app"
trap 'adb uninstall tech.spacecorps.browser.decodefixture >/dev/null 2>&1 || true; adb uninstall tech.spacecorps.browser >/dev/null 2>&1 || true' EXIT
adb install --no-streaming "$fixture"
# Independently verify the UID of the exact installed target package.
installed_uid="$(adb shell pm list packages -U tech.spacecorps.browser | tr -d '\r' | awk '$1=="package:tech.spacecorps.browser"&&$2~/^uid:[0-9]+$/ {sub(/^uid:/,"",$2);print $2}')"
[[ "$installed_uid" =~ ^[0-9]+$ ]]
timeout 90s adb shell am instrument -w -r tech.spacecorps.browser.decodefixture/tech.spacecorps.browser.DecoderInstrumentation > "$evidence/decoder-isolation.txt" 2>&1 &
instrument=$!
# Android 15 ActiveServices appends ':' + the fully qualified service class
# to a non-shared isolated service's manifest process name. The old unsuffixed
# name was NOT the actual worker. Toybox NAME is argv[0]; -w preserves its
# entire length. Only a simultaneous exact numeric process-table witness passes.
witness_fresh=false
for _ in {1..300}; do
    if raw="$(adb shell ps -A -w -o UID,PID,NAME | tr -d '\r')"; then
        if rows="$(printf '%s\n' "$raw" | python3 -B android/decoder_process_witness.py "$installed_uid")"; then
            printf '%s\n' "$rows" > "$evidence/decoder-process-uids.txt"
            witness_fresh=true
            break
        fi
        # Diagnostic only, never accepted as witness. Retain at most the last
        # matching app-specific snapshot; no unrelated process-table entries.
        diagnostic="$(printf '%s\n' "$raw" | awk '$3=="tech.spacecorps.browser"||index($3,"tech.spacecorps.browser:raster")==1 {if(++n<=10) print substr($0,1,256)}')"
        if [[ -n "$diagnostic" && ( "$diagnostic" == *'tech.spacecorps.browser:raster'* || ! -f "$evidence/decoder-process-diagnostics.txt" ) ]]; then
            printf '%s\n' "$diagnostic" > "$evidence/decoder-process-diagnostics.txt"
        fi
    fi
    kill -0 "$instrument" 2>/dev/null || break
    sleep .1
done
wait "$instrument"
cat "$evidence/decoder-isolation.txt"
if [[ "$witness_fresh" != true || ! -s "$evidence/decoder-process-uids.txt" ]]; then
    echo 'Missing independent exact Android 15 isolated service process UID witness' >&2
    if [[ -f "$evidence/decoder-process-diagnostics.txt" ]]; then cat "$evidence/decoder-process-diagnostics.txt" >&2; fi
    exit 1
fi
cat "$evidence/decoder-process-uids.txt"
grep -Fq 'PASS: isolated UID, denied INTERNET/private fixture, exact Rust RGBA, malformed/MIME/limit/stale/deadline rejection, worker death and recovery' "$evidence/decoder-isolation.txt"
grep -Fq 'v7 image fit parity and actual Android Rust rounded Canvas pixels PASS' "$evidence/decoder-isolation.txt"
grep -Fq 'INSTRUMENTATION_CODE: -1' "$evidence/decoder-isolation.txt"
