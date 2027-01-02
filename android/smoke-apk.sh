#!/usr/bin/env bash
# Disposable Android emulator only. Actual signed/test APK and explicit public HTTPS navigation.
set -euo pipefail
[[ "$#" == 2 || "$#" == 5 ]] || { echo 'Expected APK, evidence and optional exact preview SHA/run/attempt' >&2; exit 1; }
APK="$(realpath "$1")"; EVIDENCE="$(realpath -m "$2")"
preview_expected=false
if [[ "$#" == 5 ]]; then
    read -r preview_version _ < <(python3 "$(dirname "$0")/version.py")
    preview_name="$(python3 "$(dirname "$0")/preview_identity.py" filename "$preview_version" "$3" "$4" "$5")"
    [[ "$(basename "$APK")" == "$preview_name" ]]
    preview_sha="$3"; preview_run="$4"; preview_attempt="$5"; preview_expected=true
fi
mkdir -p "$EVIDENCE"
PACKAGE=tech.spacecorps.browser
adb wait-for-device
[[ "$(adb shell getprop ro.kernel.qemu | tr -d '\r')" == 1 ]] || { echo 'Refusing non-emulator device' >&2; exit 1; }
adb install --no-streaming "$APK"
adb shell am start -W -n "$PACKAGE/.MainActivity" | tee "$EVIDENCE/launch.txt"
grep -q 'Status: ok' "$EVIDENCE/launch.txt"
dump(){ adb shell rm -f /sdcard/space-browser-smoke.xml; adb shell uiautomator dump /sdcard/space-browser-smoke.xml >/dev/null && adb exec-out cat /sdcard/space-browser-smoke.xml > "$EVIDENCE/current.xml" && grep -q '<hierarchy' "$EVIDENCE/current.xml"; }
diagnostic(){ local label="$1"; adb exec-out screencap -p > "$EVIDENCE/failure-$label.png"; local pid; pid=$(adb shell pidof "$PACKAGE" | tr -d '\r'); if [[ "$pid" =~ ^[0-9]+$ ]]; then adb logcat -d --pid="$pid" -t 200 > "$EVIDENCE/app-failure.log"; cat "$EVIDENCE/app-failure.log" >&2; fi; }
# On the initial disposable boot only, recover from the independently
# observed Android *Pixel Launcher* ANR. Never dismiss a browser ANR or
# arbitrary overlay, never accept the modal itself as a paint receipt.
launcher_recovered=false
await_receipt(){
    local address="$1" label="$2" coords
    for _ in {1..30}; do
        if dump; then
            if python3 "$(dirname "$0")/launcher_anr.py" --receipt "$EVIDENCE/current.xml" "$address"; then
                cp "$EVIDENCE/current.xml" "$EVIDENCE/$label.xml"; adb exec-out screencap -p > "$EVIDENCE/$label.png"; return
            fi
            if [[ "$address" == local:home && "$label" == home && "$launcher_recovered" == false ]]; then
                coords=$(python3 "$(dirname "$0")/launcher_anr.py" "$EVIDENCE/current.xml")
                if [[ "$coords" =~ ^([0-9]+)\ ([0-9]+)$ ]]; then
                    launcher_recovered=true
                    cp "$EVIDENCE/current.xml" "$EVIDENCE/initial-launcher-anr.xml"
                    adb exec-out screencap -p > "$EVIDENCE/initial-launcher-anr.png"
                    adb shell input tap "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}"
                    adb shell am start -W -n "$PACKAGE/.MainActivity" | tee "$EVIDENCE/launch-after-launcher-anr.txt"
                    grep -q 'Status: ok' "$EVIDENCE/launch-after-launcher-anr.txt"
                fi
            fi
        fi
        sleep 1
    done
    echo "Missing actual Rust paint receipt for $address" >&2; diagnostic "$label"; exit 1
}
await_refusal(){ local label="$1"; for _ in {1..10}; do if dump && grep -Fq 'Navigation refused:' "$EVIDENCE/current.xml"; then cp "$EVIDENCE/current.xml" "$EVIDENCE/$label.xml"; return; fi; sleep 1; done; echo "Expected explicit refusal: $label" >&2; diagnostic "$label"; exit 1; }
click_desc(){ local label="$1"; dump; read -r x y < <(python3 - "$EVIDENCE/current.xml" "$label" <<'PY'
import re,sys,xml.etree.ElementTree as ET
nodes=[n for n in ET.parse(sys.argv[1]).iter('node') if n.get('content-desc')==sys.argv[2]]
assert len(nodes)==1, sys.argv[2]
a,b,c,d=map(int,re.findall(r'\d+',nodes[0].get('bounds',''))); print((a+c)//2,(b+d)//2)
PY
); adb shell input tap "$x" "$y"; }
address(){ click_desc 'Page address'; adb shell input keycombination KEYCODE_CTRL_LEFT KEYCODE_A; adb shell input text "$1"; click_desc 'Go to page'; }
await_receipt local:home home
if [[ "$preview_expected" == true ]]; then
    click_desc 'About preview build'
    preview_observed=false
    for _ in {1..10}; do
        if dump && python3 - "$EVIDENCE/current.xml" "$preview_version" "${preview_sha:0:12}" "$preview_run" "$preview_attempt" <<'PYABOUT'
import sys, xml.etree.ElementTree as ET
root=ET.parse(sys.argv[1])
texts=[node.get("text","") for node in root.iter("node") if node.get("package")=="tech.spacecorps.browser"]
expected=[f"Space Browser {sys.argv[2]} · CI TEST ONLY", f"Build {sys.argv[3]}",
          f"CI run {sys.argv[4]} attempt {sys.argv[5]}", "Temporary CI signing key."]
raise SystemExit(0 if "About Space Browser" in texts and any(all(s in text for s in expected) for text in texts) else 1)
PYABOUT
        then
            cp "$EVIDENCE/current.xml" "$EVIDENCE/preview-about.xml"
            adb exec-out screencap -p > "$EVIDENCE/preview-about.png"
            preview_observed=true;break
        fi
        sleep 1
    done
    [[ "$preview_observed" == true ]] || { diagnostic preview-about; exit 1; }
    adb shell input keyevent KEYCODE_BACK
    await_receipt local:home home-after-about
    echo 'PASS: actual preview About identity, exact source/run/attempt and home receipt restored'
fi
click_desc 'Open layout laboratory'
await_receipt local:layout layout
# The wide local authored panel is wider than the mobile layout viewport.
# Neither an offscreen virtual link nor a swipe may trigger navigation.
! grep -Fq 'content-desc="Open preview guide"' "$EVIDENCE/layout.xml" || { diagnostic pan-initial; exit 1; }
read -r pan_sw pan_sh < <(adb shell wm size | tail -1 | tr -d '\r' | sed -E 's/.*: ([0-9]+)x([0-9]+)/\1 \2/')
[[ "$pan_sw" =~ ^[0-9]+$ && "$pan_sh" =~ ^[0-9]+$ && "$pan_sw" -ge 400 && "$pan_sh" -ge 700 ]]
panned=false
for _ in {1..5}; do
  adb shell input swipe "$((pan_sw*85/100))" "$((pan_sh*44/100))" "$((pan_sw*15/100))" "$((pan_sh*44/100))" 650
  if dump && grep -Fq 'content-desc="Open preview guide"' "$EVIDENCE/current.xml"; then panned=true; break; fi
done
[[ "$panned" == true ]] || { diagnostic pan-link; exit 1; }
cp "$EVIDENCE/current.xml" "$EVIDENCE/layout-panned.xml"
adb exec-out screencap -p > "$EVIDENCE/layout-panned.png"
! cmp -s "$EVIDENCE/layout.png" "$EVIDENCE/layout-panned.png"
click_desc 'Open preview guide'
await_receipt local:guide guide-from-pan
click_desc Back
await_receipt local:layout layout-restored-pan
grep -Fq 'content-desc="Open preview guide"' "$EVIDENCE/layout-restored-pan.xml" || { diagnostic pan-restore; exit 1; }
# Resize only this disposable emulator. Wait for actual rotated pixels, then
# require a real new page receipt and the still-reachable offscreen link.
orientation_matches(){ python3 - "$1" "$2" <<'PYORIENTATION'
import struct,sys
with open(sys.argv[1], 'rb') as f: b=f.read(24)
if len(b)!=24 or b[:8]!=b'\x89PNG\r\n\x1a\n' or b[12:16]!=b'IHDR': raise SystemExit(1)
w,h=struct.unpack('>II',b[16:24])
raise SystemExit(0 if (w>h if sys.argv[2]=='landscape' else h>w) else 1)
PYORIENTATION
}
await_orientation(){
  local orientation="$1" observed=false
  for _ in {1..20}; do
    adb exec-out screencap -p > "$EVIDENCE/orientation-check.png"
    if orientation_matches "$EVIDENCE/orientation-check.png" "$orientation"; then observed=true; break; fi
    sleep 1
  done
  [[ "$observed" == true ]] || { diagnostic "pan-$orientation-orientation"; exit 1; }
}
# The current test emulator is portrait; no real phone can reach this path.
orientation_matches "$EVIDENCE/layout-restored-pan.png" portrait
trap 'adb shell cmd window user-rotation lock 0 >/dev/null 2>&1 || true' EXIT
adb shell cmd window user-rotation lock 1
await_orientation landscape
await_receipt local:layout layout-landscape
orientation_matches "$EVIDENCE/layout-landscape.png" landscape
grep -Fq 'content-desc="Open preview guide"' "$EVIDENCE/layout-landscape.xml" || { diagnostic pan-landscape-restore; exit 1; }
adb shell cmd window user-rotation lock 0
await_orientation portrait
await_receipt local:layout layout-portrait-restored
orientation_matches "$EVIDENCE/layout-portrait-restored.png" portrait
grep -Fq 'content-desc="Open preview guide"' "$EVIDENCE/layout-portrait-restored.xml" || { diagnostic pan-portrait-restore; exit 1; }
pan_pid=$(adb shell pidof "$PACKAGE" | tr -d '\r')
[[ "$pan_pid" =~ ^[0-9]+$ ]]
adb logcat -d --pid="$pan_pid" -s SpaceBrowserPan:I '*:S' > "$EVIDENCE/pan-resize-paint.log"
python3 - "$EVIDENCE/pan-resize-paint.log" <<'PYRESIZE'
import re,sys
frames=[tuple(map(int,m)) for m in re.findall(r'actual canvas local layout: viewport=(\d+)x(\d+) page=(\d+)x(\d+) scrollPx=(\d+),(\d+)',open(sys.argv[1]).read())]
assert 3<=len(frames)<=32,frames
# Locate actual consecutive post-Back portrait, landscape and restored portrait
# paint receipts (additional earlier initial layout or intermediate reflows are fine).
assert any(a[0]==c[0] and b[0]>a[0] and b[1]<a[1] and all(1200<=f[2]<=32000 and f[2]>f[0] and f[3]<=32000 and f[4]>0 for f in (a,b,c)) for i,a in enumerate(frames) for j,b in enumerate(frames[i+1:],i+1) for c in frames[j+1:]), frames
PYRESIZE
trap - EXIT
click_desc Back
await_receipt local:home home-back
address 'https://example.com/'
await_receipt 'https://example.com/' public-https
# A remote page must not be a stale local repaint.
! cmp -s "$EVIDENCE/home.png" "$EVIDENCE/public-https.png"
click_desc Back
await_receipt local:home home-after-https
click_desc Forward
await_receipt 'https://example.com/' public-https-forward
click_desc Back
await_receipt local:home home-after-forward
address 'https://play.spacecorps.tech/mods/'
await_receipt 'https://play.spacecorps.tech/mods/' public-css
# Confirm actual fetched resource count and native cascade applied count from the Rust packet; controlled Rust fixture verifies real paint color.
grep -Eq '[12] CSS fetched, [12] CSS applied' "$EVIDENCE/public-css.xml" || { diagnostic public-css; exit 1; }
click_desc Back
await_receipt local:home home-after-css
# The corporation's public homepage declares an anonymous same-origin stylesheet.
# The measured 46KiB sheet fits the bounded 64KiB lane and must really apply.
address 'https://spacecorps.tech/'
await_receipt 'https://spacecorps.tech/' public-homepage
grep -Fq '1 CSS fetched, 1 CSS applied' "$EVIDENCE/public-homepage.xml" || { diagnostic public-homepage; exit 1; }
# Genuine visible gradient glyph draw is required, not a solid recolor or
# merely parsed author syntax; the original viewport contains the headline.
grep -Eq '[1-9][0-9]* gradient text paint\(s\)' "$EVIDENCE/public-homepage.xml" || { diagnostic public-gradient; exit 1; }
gradient_pid=$(adb shell pidof "$PACKAGE" | tr -d '\r')
[[ "$gradient_pid" =~ ^[0-9]+$ ]]
adb logcat -d --pid="$gradient_pid" -s SpaceBrowserGradient:I '*:S' > "$EVIDENCE/public-gradient-paint.log"
grep -Eq 'actual canvas gradient text glyph paint: runs=[1-9][0-9]*' "$EVIDENCE/public-gradient-paint.log" || { diagnostic public-gradient; exit 1; }

# The mobile details disclosure is initially closed; its hidden route must
# not be exposed as a rendered, tappable virtual link in the visible area.
if grep -Fq 'content-desc="Open Products"' "$EVIDENCE/public-homepage.xml"; then diagnostic public-homepage; exit 1; fi
# The first author raster is below fold. Exercise the real viewport-driven
# broker by ordinary touch scrolling. The source worker and UI allocation
# have independent limits; a committed bitmap is not proof of canvas paint.
pid=$(adb shell pidof "$PACKAGE" | tr -d '\r')
[[ "$pid" =~ ^[0-9]+$ ]]
read -r sw sh < <(adb shell wm size | tail -1 | tr -d '\r' | sed -E 's/.*: ([0-9]+)x([0-9]+)/\1 \2/')
[[ "$sw" =~ ^[0-9]+$ && "$sh" =~ ^[0-9]+$ && "$sw" -ge 400 && "$sh" -ge 700 ]]
painted=false
for _ in {1..9}; do
  adb shell input swipe "$((sw/2))" "$((sh*88/100))" "$((sw/2))" "$((sh*43/100))" 650
  for _ in {1..12}; do
    adb logcat -d --pid="$pid" -s SpaceBrowserImage:I '*:S' > "$EVIDENCE/public-image-paint.log"
    if grep -Eq 'actual canvas raster paint: box=[1-9][0-9]*x[1-9][0-9]* output=[1-9][0-9]*x[1-9][0-9]* retained=[1-9][0-9]*' "$EVIDENCE/public-image-paint.log"; then painted=true; break; fi
    sleep 1
  done
  [[ "$painted" == false ]] || break
done
[[ "$painted" == true ]] || { diagnostic public-image; exit 1; }
python3 - "$EVIDENCE/public-image-paint.log" <<'PYIMAGE'
import re,sys
s=open(sys.argv[1]).read()
commits=re.findall(r'committed isolated raster: encoded=(\d+) source=(\d+)x(\d+) output=(\d+)x(\d+) retained=(\d+) workerPeakKiB=(\d+)',s)
paints=re.findall(r'actual canvas raster paint: box=(\d+)x(\d+) output=(\d+)x(\d+) retained=(\d+)',s)
assert 1<=len(commits)<=2 and 1<=len(paints)<=2
for encoded,sw,sh,w,h,retained,rss in (map(int,c) for c in commits):
    assert 0<encoded<=256*1024 and 0<sw<=1280 and 0<sh<=1280 and sw*sh<=1_000_000
    assert 0<w<=512 and 0<h<=512 and w*h*4<=retained<=1024*1024 and rss>0
for bw,bh,w,h,retained in (map(int,c) for c in paints):
    assert bw>0 and bh>0 and 0<w<=512 and 0<h<=512 and w*h*4<=retained<=1024*1024
PYIMAGE
dump
cp "$EVIDENCE/current.xml" "$EVIDENCE/public-image.xml"
adb exec-out screencap -p > "$EVIDENCE/public-image.png"
click_desc Back
await_receipt local:home home-after-public-homepage
address 'http://example.com/'
await_refusal http-refused
address 'file:///space-browser-denied-fixture.html'
await_refusal file-refused
address 'https://127.0.0.1/'
await_refusal loopback-refused
address 'https://space-browser-smoke-nonexistent.invalid/'
await_refusal reserved-refused
address 'https://space-browser-smoke-nonexistent-2027.example.com/'
for _ in {1..35}; do if dump && grep -Fq 'Load failed:' "$EVIDENCE/current.xml"; then cp "$EVIDENCE/current.xml" "$EVIDENCE/network-error.xml"; break; fi; sleep 1; done
[[ -f "$EVIDENCE/network-error.xml" ]] || { diagnostic network-error; exit 1; }
# Only INTERNET is requested by the Android preview manifest (source+APK build validates).
adb shell dumpsys package "$PACKAGE" > "$EVIDENCE/package.txt"
grep -Fq 'android.permission.INTERNET' "$EVIDENCE/package.txt"
adb shell am force-stop "$PACKAGE"
adb uninstall "$PACKAGE"
printf 'PASS: actual APK install, native launch, Rust paint, real touch link, public HTTPS page and same-origin linked CSS, back/forward history, blocked non-HTTPS/file/loopback, network failure, uninstall\n' | tee "$EVIDENCE/result.txt"
