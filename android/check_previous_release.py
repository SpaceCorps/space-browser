"""Read-only continuity check against the actual previous public APK before signing."""
import hashlib,json,re,subprocess,sys,tempfile
from pathlib import Path
from version import version_code

REPO="SpaceCorps/space-browser"

def select_previous(pages,tag):
    version=version_code(tag[1:])
    previous=[]
    for page in pages:
        for release in page:
            name=release["tag_name"]
            if not name.startswith("v"):continue
            apk_name=f"space-browser-{name}-android.apk"
            matching=[asset for asset in release["assets"] if asset["name"]==apk_name]
            if not matching:continue
            if release["draft"] or not release["prerelease"] or len(matching)!=1:
                raise ValueError("unexpected existing Android APK release")
            candidate=version_code(name[1:])
            if candidate>=version:raise ValueError("new Android version must exceed all previously released APK versions")
            previous.append((candidate,release,matching[0]))
    if not previous:return None
    _,release,asset=max(previous,key=lambda item:item[0]);return release,asset

def check(tag, certificate, apksigner):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+",tag) or not re.fullmatch(r"[0-9a-f]{64}",certificate):
        raise ValueError("bad audited release identity")
    pages=json.loads(subprocess.check_output(["gh","api",f"repos/{REPO}/releases?per_page=100","--paginate","--slurp"]))
    prior=select_previous(pages,tag)
    if prior is None:
        print("No previously published Android APK found; first-release identity must be independently approved.")
        return
    release,asset=prior; name=release["tag_name"]; apk=asset["name"]
    sums=[a for a in release["assets"] if a["name"]==apk+".sha256"]
    if len(sums)!=1 or asset.get("state")!="uploaded" or sums[0].get("state")!="uploaded" or not re.fullmatch(r"sha256:[0-9a-f]{64}",asset.get("digest") or "") or not re.fullmatch(r"sha256:[0-9a-f]{64}",sums[0].get("digest") or "") or not 1<=asset["size"]<=64*1024*1024 or not 1<=sums[0]["size"]<=1024:
        raise ValueError("previous Android asset ledger incomplete")
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(["gh","release","download",name,"--repo",REPO,"--dir",tmp,"--pattern",apk,"--pattern",apk+".sha256"],check=True)
        file=Path(tmp)/apk; manifest=Path(tmp)/(apk+".sha256")
        with file.open("rb") as stream:digest=hashlib.file_digest(stream,"sha256").hexdigest()
        if "sha256:"+digest!=asset["digest"] or file.stat().st_size!=asset["size"] or "sha256:"+hashlib.sha256(manifest.read_bytes()).hexdigest()!=sums[0]["digest"] or manifest.stat().st_size!=sums[0]["size"] or manifest.read_bytes()!=f"{digest}  {apk}\n".encode("ascii"):raise ValueError("prior APK checksum mismatch")
        signature=subprocess.check_output([apksigner,"verify","--verbose","--print-certs",str(file)],text=True)
        digests=re.findall(r"^Signer #\d+ certificate SHA-256 digest: ([0-9a-f]{64})$",signature,re.M)
        if digests!=[certificate] or "Verified using v2 scheme (APK Signature Scheme v2): true" not in signature:raise ValueError("previous Android APK has different signing identity; stop for separate lineage review")
    print(f"Previous official APK {name} has the same verified certificate SHA-256 {certificate}.")

if __name__=="__main__":
    if len(sys.argv)!=4:raise SystemExit("usage: check_previous_release.py TAG CERT APKSIGNER")
    check(*sys.argv[1:])
