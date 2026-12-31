#!/usr/bin/env python3
"""Pinned NSIS portable compiler and exact tag's portable payload; no signing or installation."""
import argparse,hashlib,importlib.util,pathlib,shutil,sys,zipfile
NSIS_SHA="ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8"
NOTICE_SHA="388357c1215ff403c5ebde3a5ecd273e68f8b79a579996775245d1ee65442aba"
MAX_COMPILER=32*1024*1024
def digest(b):return hashlib.sha256(b).hexdigest()
def require(ok,msg):
 if not ok:raise ValueError(msg)
def unpack_compiler(archive,out):
 require(archive.is_file() and not archive.is_symlink() and archive.stat().st_size<=MAX_COMPILER,"invalid compiler archive")
 require(digest(archive.read_bytes())==NSIS_SHA,"compiler archive digest mismatch")
 require(not out.exists(),"fresh compiler path required")
 with zipfile.ZipFile(archive) as z:
  infos=z.infolist()
  require(len(infos)<2000 and sum(i.file_size for i in infos)<64*1024*1024,"bounded compiler archive required")
  names=set()
  for i in infos:
   p=pathlib.PurePosixPath(i.filename)
   require(p.parts and p.parts[0]=="nsis-3.13" and not p.is_absolute() and ".." not in p.parts and "\\" not in i.filename and ":" not in i.filename and i.filename.casefold() not in names and not i.flag_bits&1 and (i.external_attr>>16)&0o170000 not in (0o120000,),"unsafe compiler member")
   names.add(i.filename.casefold())
  require(digest(z.read("nsis-3.13/COPYING"))==NOTICE_SHA,"NSIS license mismatch")
  out.mkdir()
  for i in infos:
   p=out.joinpath(*pathlib.PurePosixPath(i.filename).parts)
   if i.is_dir():p.mkdir(parents=True,exist_ok=True)
   else:
    p.parent.mkdir(parents=True,exist_ok=True)
    with z.open(i) as src,p.open("xb") as dst:shutil.copyfileobj(src,dst)
def load_support(source):
 spec=importlib.util.spec_from_file_location("tag_release_support",source/"scripts/release/release_support.py")
 m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m);return m
def stage(source,archive,tag,commit,sha,portable,publisher,compiler,work):
 require(not work.exists(),"fresh work directory required")
 support=load_support(source)
 files=support.verify_signed(portable,archive,tag,commit,sha,publisher)
 notice=(compiler/"nsis-3.13/COPYING").read_bytes()
 require(digest(notice)==NOTICE_SHA,"official NSIS COPYING mismatch")
 files["NSIS-COPYING.txt"]=notice
 work.mkdir(); support.write_files(work/"payload",files)
 shutil.copyfile(pathlib.Path(__file__).with_name("space-browser-setup.nsi"),work/"setup.nsi")
def installed(source,archive,tag,commit,sha,portable,publisher,install):
 support=load_support(source);files=support.verify_signed(portable,archive,tag,commit,sha,publisher)
 expected=set(files)|{"NSIS-COPYING.txt","uninstall.exe"}
 require(set(p.name for p in install.iterdir())==expected,"installed file inventory mismatch")
 for name,data in files.items():
  path=install/name;require(path.is_file() and not path.is_symlink() and path.read_bytes()==data,"installed payload mismatch")
 require(digest((install/"NSIS-COPYING.txt").read_bytes())==NOTICE_SHA,"installed license mismatch")
 require((install/"uninstall.exe").is_file() and not (install/"uninstall.exe").is_symlink(),"uninstaller missing")
def manifest(tag,assets,out,expected=None):
 require(tag.startswith("v") and all(p.isdigit() for p in tag[1:].split(".")) and len(tag[1:].split("."))==3,"invalid tag")
 names=sorted([f"space-browser-{tag}-windows-x64.zip",f"space-browser-{tag}-windows-x64-setup.exe"])
 require(sorted(x.name for x in assets.iterdir())==names,"unexpected draft assets")
 lines=[]
 for n in names:
  p=assets/n;require(p.is_file() and not p.is_symlink() and 0<p.stat().st_size<=160*1024*1024,"bounded asset required")
  lines.append(f"{digest(p.read_bytes())}  {n}\n")
 data="".join(lines).encode()
 if expected:require(digest(data)==expected,"manifest mismatch")
 with out.open("xb") as f:f.write(data)
def main():
 p=argparse.ArgumentParser();sub=p.add_subparsers(dest="cmd",required=True)
 q=sub.add_parser("compiler");q.add_argument("--archive",type=pathlib.Path,required=True);q.add_argument("--out",type=pathlib.Path,required=True)
 for name in ("stage","installed"):
  q=sub.add_parser(name)
  for key in ("source","archive","portable"):q.add_argument("--"+key,type=pathlib.Path,required=True)
  for key in ("tag","commit","sha","publisher"):q.add_argument("--"+key,required=True)
  if name=="stage":q.add_argument("--compiler",type=pathlib.Path,required=True);q.add_argument("--work",type=pathlib.Path,required=True)
  else:q.add_argument("--install",type=pathlib.Path,required=True)
 q=sub.add_parser("manifest");q.add_argument("--tag",required=True);q.add_argument("--assets",type=pathlib.Path,required=True);q.add_argument("--out",type=pathlib.Path,required=True);q.add_argument("--expected")
 a=p.parse_args();d=vars(a).copy();cmd=d.pop("cmd")
 {"compiler":unpack_compiler,"stage":stage,"installed":installed,"manifest":manifest}[cmd](**d)
if __name__=="__main__":
 try:main()
 except (OSError,ValueError,zipfile.BadZipFile) as e:
  print("Setup preparation/verification refused: "+str(e),file=sys.stderr);sys.exit(1)
