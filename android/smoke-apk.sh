#!/usr/bin/env bash
# On a disposable connected emulator only: test the actual signed/debug-test APK entrypoint.
set -euo pipefail
APK="$(realpath "$1")"; EVIDENCE="$(realpath -m "$2")"
mkdir -p "$EVIDENCE"
PACKAGE=tech.spacecorps.browser
adb wait-for-device
[[ "$(adb shell getprop ro.kernel.qemu | tr -d '\r')" == 1 ]] || { echo 'Refusing non-emulator device' >&2; exit 1; }
adb install --no-streaming "$APK"
adb shell am start -W -n "$PACKAGE/.MainActivity" | tee "$EVIDENCE/launch.txt"
grep -q 'Status: ok' "$EVIDENCE/launch.txt"
dump(){ adb shell uiautomator dump /sdcard/space-browser-smoke.xml >/dev/null; adb exec-out cat /sdcard/space-browser-smoke.xml > "$EVIDENCE/current.xml"; }
await_receipt(){ local page="$1"; for _ in {1..20}; do dump; if grep -Fq "Rust rendered local:$page" "$EVIDENCE/current.xml"; then cp "$EVIDENCE/current.xml" "$EVIDENCE/$page.xml"; adb exec-out screencap -p > "$EVIDENCE/$page.png"; return; fi; sleep 1; done; echo "Missing actual Rust paint receipt for $page" >&2; adb exec-out screencap -p > "$EVIDENCE/failure-$page.png"; pid=$(adb shell pidof "$PACKAGE" | tr -d '\r'); if [[ "$pid" =~ ^[0-9]+$ ]]; then adb logcat -d --pid="$pid" -t 200 > "$EVIDENCE/app-failure.log"; cat "$EVIDENCE/app-failure.log" >&2; fi; exit 1; }
click_desc(){ local label="$1"; dump; read -r x y < <(python3 - "$EVIDENCE/current.xml" "$label" <<'PY'
import re,sys,xml.etree.ElementTree as ET
nodes=[n for n in ET.parse(sys.argv[1]).iter('node') if n.get('content-desc')==sys.argv[2]]
assert len(nodes)==1, sys.argv[2]
a,b,c,d=map(int,re.findall(r'\d+',nodes[0].get('bounds',''))); print((a+c)//2,(b+d)//2)
PY
); adb shell input tap "$x" "$y"; }
await_receipt home
click_desc 'Open layout laboratory'
await_receipt layout
click_desc Back
await_receipt home
click_desc 'Local page address'
adb shell input text 'local:guide'
click_desc 'Go to local page'
await_receipt guide
adb shell input swipe 180 600 180 200 400
click_desc Back
await_receipt home
click_desc 'Local page address'
adb shell input text 'https://example.com'
click_desc 'Go to local page'
dump; grep -Fq 'Only local:home, local:layout and local:guide are supported.' "$EVIDENCE/current.xml"
# Prove the installed package had no network permission and no launch crash.
adb shell dumpsys package "$PACKAGE" > "$EVIDENCE/package.txt"
! grep -Fq 'android.permission.INTERNET' "$EVIDENCE/package.txt"
adb shell am force-stop "$PACKAGE"
adb uninstall "$PACKAGE"
printf 'PASS: actual APK install, native launch, Rust paint, real touch link, local address navigation, history, remote rejection, uninstall\n' | tee "$EVIDENCE/result.txt"
