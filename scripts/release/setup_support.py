#!/usr/bin/env python3
"""Pinned NSIS portable compiler and exact tag's portable payload; no signing or installation."""
import argparse,hashlib,importlib.util,pathlib,shutil,struct,sys,zipfile
NSIS_SHA="ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8"
NOTICE_SHA="388357c1215ff403c5ebde3a5ecd273e68f8b79a579996775245d1ee65442aba"
MAX_COMPILER=32*1024*1024
def digest(b):return hashlib.sha256(b).hexdigest()
def require(ok,msg):
 if not ok:raise ValueError(msg)
def nsis_pe32_payload(data,unsigned_size,signed):
 # NSIS 3.13 official portable distribution provides x86 Unicode stubs only.
 # This narrow verifier is never used for the x64 browser PE (frozen tag
 # verifier still requires AMD64/PE32+). Accept only x86 PE32 with a final,
 # aligned PKCS#7 signature append, unchanged overlay and every other byte.
 require(256<=len(data)<=4*1024*1024 and data[:2]==b"MZ","invalid bounded NSIS PE32")
 pe=struct.unpack_from("<I",data,0x3c)[0]
 require(64<=pe<=len(data)-24 and data[pe:pe+4]==b"PE\0\0","invalid NSIS PE signature")
 machine,sections=struct.unpack_from("<HH",data,pe+4)
 opt=pe+24;opt_len=struct.unpack_from("<H",data,pe+20)[0]
 require(machine==0x14c and 0<sections<=96 and opt+opt_len+40*sections<=len(data),"not x86 NSIS PE")
 require(opt_len>=96+8*5 and struct.unpack_from("<H",data,opt)[0]==0x10b and struct.unpack_from("<I",data,opt+92)[0]>=5,"PE32 certificate directory missing")
 checksum=opt+64;directory=opt+96+8*4
 offset,size=struct.unpack_from("<II",data,directory)
 require(directory+8<=unsigned_size<=len(data),"invalid unsigned extent")
 if signed:
  require(offset>=unsigned_size and offset-unsigned_size<=7 and offset%8==0 and size>=8 and offset+size==len(data),"certificate must be aligned final append")
  require(not any(data[unsigned_size:offset]),"nonzero new pre-certificate padding")
  pos=offset
  while pos<len(data):
   require(pos+8<=len(data),"truncated certificate")
   length,revision,kind=struct.unpack_from("<IHH",data,pos)
   require(length>=8 and pos+length<=len(data) and revision==0x200 and kind==2,"invalid PKCS#7 WIN_CERTIFICATE")
   end=(pos+length+7)&~7
   require(end<=len(data) and not any(data[pos+length:end]),"invalid certificate padding")
   pos=end
  require(pos==len(data),"certificate extent mismatch")
 else:require(unsigned_size==len(data) and offset==size==0,"unsigned original required")
 normalized=bytearray(data[:unsigned_size]);normalized[checksum:checksum+4]=b"\0"*4;normalized[directory:directory+8]=b"\0"*8
 return digest(normalized)
def verify_nsis_signed(unsigned,signed,sha):
 require(unsigned.is_file() and signed.is_file() and not unsigned.is_symlink() and not signed.is_symlink(),"regular NSIS files required")
 require(unsigned.stat().st_size<=4*1024*1024 and signed.stat().st_size<=4*1024*1024,"bounded NSIS files required")
 u=unsigned.read_bytes();v=signed.read_bytes()
 require(digest(u)==sha,"approved unsigned NSIS digest mismatch")
 require(nsis_pe32_payload(u,len(u),False)==nsis_pe32_payload(v,len(u),True),"signed NSIS canonical PE changed")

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
 q=sub.add_parser("verify-nsis-signed");q.add_argument("--unsigned",type=pathlib.Path,required=True);q.add_argument("--signed",type=pathlib.Path,required=True);q.add_argument("--sha",required=True)
 q=sub.add_parser("manifest");q.add_argument("--tag",required=True);q.add_argument("--assets",type=pathlib.Path,required=True);q.add_argument("--out",type=pathlib.Path,required=True);q.add_argument("--expected")
 a=p.parse_args();d=vars(a).copy();cmd=d.pop("cmd")
 {"compiler":unpack_compiler,"stage":stage,"installed":installed,"manifest":manifest,"verify-nsis-signed":verify_nsis_signed}[cmd](**d)
if __name__=="__main__":
 try:main()
 except (OSError,ValueError,zipfile.BadZipFile) as e:
  print("Setup preparation/verification refused: "+str(e),file=sys.stderr);sys.exit(1)
