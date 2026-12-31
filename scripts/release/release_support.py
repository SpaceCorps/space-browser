#!/usr/bin/env python3
"""Deterministic release assembly/validation. Does NOT sign, install, upload or publish.
Authenticode trust is separately checked by Windows SignTool on the release host and CI.
"""
from __future__ import annotations
import argparse, hashlib, json, pathlib, re, struct, sys, tomllib, xml.etree.ElementTree as ET, zipfile, zlib

IDENTITY = "SpaceCorps.SpaceBrowser"
TARGET = "x86_64-pc-windows-msvc"
MAX_EXE = 128 * 1024 * 1024
MAX_DOC = 4 * 1024 * 1024
MAX_ARCHIVE = 160 * 1024 * 1024
DOC_SOURCES = {"README.md":"README.md", "THIRD_PARTY_NOTICES.md":"THIRD_PARTY_NOTICES.md", "WHATWG-NOTICE.md":"data/NOTICE.md", "WHATWG-BSD-3-Clause.txt":"data/BSD-3-Clause.txt"}
BUILD_FILES = {"space-browser.exe", "BUILDINFO.json", "RUST_STDLIB_COPYRIGHT.html"} | set(DOC_SOURCES)
FINAL_FILES = BUILD_FILES | {"SIGNING.json"}
DOC_FILES = set(DOC_SOURCES) | {"RUST_STDLIB_COPYRIGHT.html"}
F = "http://schemas.microsoft.com/appx/manifest/foundation/windows10"
U = "http://schemas.microsoft.com/appx/manifest/uap/windows10"
R = "http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
ET.register_namespace("", F); ET.register_namespace("uap", U); ET.register_namespace("rescap", R)

def require(ok: bool, message: str):
    if not ok: raise ValueError(message)

def valid_tag(tag: str) -> str:
    require(re.fullmatch(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", tag) is not None, "expected exact vMAJOR.MINOR.PATCH tag")
    version=tag[1:]; parts=[int(p) for p in version.split(".")]
    require(all(p <= 65535 for p in parts) and any(parts), "MSIX version out of range")
    return version

def valid_sha(s: str, length=64): require(re.fullmatch(f"[0-9a-f]{{{length}}}", s) is not None, "invalid immutable hash")
def deal(tag: str, commit: str): valid_tag(tag); valid_sha(commit,40)
def digest(data: bytes) -> str: return hashlib.sha256(data).hexdigest()
def read(path: pathlib.Path, limit=MAX_DOC) -> bytes:
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= limit, "missing, symlink or oversize release file")
    with path.open("rb") as f: data=f.read(limit+1)
    require(len(data)<=limit,"oversize release file"); return data

def json_bytes(value) -> bytes: return (json.dumps(value,ensure_ascii=False,indent=2,sort_keys=True)+"\n").encode("utf-8")
def unique_json(data: bytes):
    def pairs(xs):
        d={}
        for k,v in xs: require(k not in d,"duplicate JSON field");d[k]=v
        return d
    return json.loads(data,object_pairs_hook=pairs)

def pe_offsets(data: bytes) -> tuple[int,int,int,int]:
    require(256 <= len(data) <= MAX_EXE and data[:2] == b"MZ","invalid bounded PE")
    pe=struct.unpack_from("<I", data,0x3c)[0]
    require(64 <= pe <= len(data)-24 and data[pe:pe+4]==b"PE\0\0", "invalid PE signature")
    machine, sections=struct.unpack_from("<HH",data,pe+4)
    optional_len=struct.unpack_from("<H", data,pe+20)[0]; opt=pe+24
    require(machine==0x8664 and 0<sections<=96 and opt+optional_len+40*sections <= len(data), "not well-formed x64 image")
    require(optional_len>=112+8*5 and struct.unpack_from("<H",data,opt)[0]==0x20b and struct.unpack_from("<I",data,opt+108)[0]>=5,"PE32+ certificate directory missing")
    checksum=opt+64; directory=opt+112+8*4
    cert_offset,cert_size=struct.unpack_from("<II",data,directory)
    return checksum,directory,cert_offset,cert_size

def payload_digest(data: bytes, unsigned_size: int, signed: bool) -> str:
    checksum,directory,cert_offset,cert_size=pe_offsets(data)
    require(directory+8<=unsigned_size<=len(data),"invalid unsigned size")
    if signed:
        require(cert_offset>=unsigned_size and cert_offset-unsigned_size<=7 and cert_offset%8==0 and cert_size>=8 and cert_offset+cert_size==len(data),"certificate table not final aligned append")
        require(not any(data[unsigned_size:cert_offset]),"nonzero new pre-certificate padding")
        # Certificate table must contain complete aligned WIN_CERTIFICATE records, not arbitrary appended bytes.
        pos=cert_offset
        while pos<len(data):
            require(pos+8<=len(data),"truncated certificate record")
            length,revision,kind=struct.unpack_from("<IHH",data,pos)
            require(length>=8 and pos+length<=len(data) and revision==0x200 and kind==2,"invalid PKCS#7 certificate table")
            end=(pos+length+7)&~7
            require(end<=len(data) and not any(data[pos+length:end]),"invalid certificate padding")
            pos=end
        require(pos==len(data),"certificate extent mismatch")
    else:
        require(unsigned_size==len(data) and cert_offset==cert_size==0,"build must be unsigned")
    normalized=bytearray(data[:unsigned_size]);normalized[checksum:checksum+4]=b"\0"*4;normalized[directory:directory+8]=b"\0"*8
    return digest(normalized)

def build_info(exe: bytes, tag: str, commit: str, docs: dict) -> dict:
    deal(tag,commit)
    return {"schema":1,"tag":tag,"version":valid_tag(tag),"commit":commit,"target":TARGET,"unsigned_exe_size":len(exe),"unsigned_exe_sha256":digest(exe),"payload_sha256":payload_digest(exe,len(exe),False),"docs_sha256":{k:digest(v) for k,v in docs.items()}}

def verify_info(value, tag,commit, docs):
    deal(tag,commit)
    require(isinstance(value,dict) and set(value)=={"schema","tag","version","commit","target","unsigned_exe_size","unsigned_exe_sha256","payload_sha256","docs_sha256"},"build manifest keys")
    require(value["schema"]==1 and value["tag"]==tag and value["version"]==valid_tag(tag) and value["commit"]==commit and value["target"]==TARGET,"build identity mismatch")
    require(type(value["unsigned_exe_size"]) is int and 256<=value["unsigned_exe_size"]<=MAX_EXE,"build executable size")
    valid_sha(value["unsigned_exe_sha256"]); valid_sha(value["payload_sha256"])
    require(value["docs_sha256"]=={k:digest(v) for k,v in docs.items()},"release docs changed")

def write_zip(path, files):
    require(not path.exists(),"output already exists")
    path.parent.mkdir(parents=True,exist_ok=True)
    with zipfile.ZipFile(path,"x",compression=zipfile.ZIP_DEFLATED,compresslevel=9) as archive:
        for name,data in sorted(files.items()):
            info=zipfile.ZipInfo(name,date_time=(1980,1,1,0,0,0)); info.compress_type=zipfile.ZIP_DEFLATED
            archive.writestr(info,data)

def read_zip(path, allowed):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size<=MAX_ARCHIVE,"invalid bounded archive")
    with zipfile.ZipFile(path) as archive:
        infos=archive.infolist(); names=[i.filename for i in infos]
        require(len(names)==len(set(names)) and set(names)==allowed,"archive must contain exact unique allowlisted files")
        result={}
        for i in infos:
            limit=MAX_EXE if i.filename=="space-browser.exe" else MAX_DOC
            require(not i.is_dir() and (i.external_attr>>16)&0o170000 != 0o120000 and not i.flag_bits&1 and 0<i.file_size<=limit,"invalid encrypted/symlink/oversize archive member")
            with archive.open(i) as f: data=f.read(limit+1)
            require(len(data)==i.file_size and len(data)<=limit,"archive size mismatch"); result[i.filename]=data
    return result

def verify_unsigned(path, tag, commit, expected):
    valid_sha(expected);require(digest(read(path,MAX_ARCHIVE))==expected,"unsigned archive digest mismatch")
    files=read_zip(path,BUILD_FILES); info=unique_json(files["BUILDINFO.json"]); docs={k:files[k] for k in DOC_FILES}
    verify_info(info,tag,commit,docs);require(info==build_info(files["space-browser.exe"],tag,commit,docs),"unsigned build provenance mismatch")
    return files,info

def verify_signed(path, original, tag,commit,unsigned_sha,publisher):
    files=read_zip(path,FINAL_FILES); unsigned,info=verify_unsigned(original,tag,commit,unsigned_sha)
    require(all(files[k]==unsigned[k] for k in BUILD_FILES-{"space-browser.exe"}),"signed archive metadata/docs drift")
    exe=files["space-browser.exe"];require(payload_digest(exe,info["unsigned_exe_size"],True)==info["payload_sha256"],"signed PE payload changed")
    expected={"schema":1,"tag":tag,"commit":commit,"unsigned_archive_sha256":unsigned_sha,"publisher":publisher,"signed_exe_sha256":digest(exe)}
    require(unique_json(files["SIGNING.json"])==expected,"signing manifest mismatch")
    return files

def write_files(directory, files):
    require(not directory.exists(),"staging path must not exist")
    directory.mkdir(parents=True)
    for name,data in files.items(): (directory/name).write_bytes(data)

def make_manifest(tag,publisher):
    version=valid_tag(tag)+".0";require(0<len(publisher)<=8192 and "=" in publisher and not any(ord(c)<32 for c in publisher),"invalid public publisher subject")
    e=ET.Element(f"{{{F}}}Package",{"IgnorableNamespaces":"uap rescap"})
    ET.SubElement(e,f"{{{F}}}Identity",Name=IDENTITY,Publisher=publisher,Version=version,ProcessorArchitecture="x64")
    p=ET.SubElement(e,f"{{{F}}}Properties")
    for k,v in {"DisplayName":"Space Browser","PublisherDisplayName":"SpaceCorps","Description":"Experimental local-document browser","Logo":"Assets\\StoreLogo.png"}.items(): ET.SubElement(p,f"{{{F}}}{k}").text=v
    d=ET.SubElement(e,f"{{{F}}}Dependencies");ET.SubElement(d,f"{{{F}}}TargetDeviceFamily",Name="Windows.Desktop",MinVersion="10.0.19041.0",MaxVersionTested="10.0.26100.0")
    rs=ET.SubElement(e,f"{{{F}}}Resources");ET.SubElement(rs,f"{{{F}}}Resource",Language="en-us")
    a=ET.SubElement(ET.SubElement(e,f"{{{F}}}Applications"),f"{{{F}}}Application",Id="Browser",Executable="space-browser.exe",EntryPoint="Windows.FullTrustApplication")
    ET.SubElement(a,f"{{{U}}}VisualElements",DisplayName="Space Browser",Description="Experimental local-document browser",BackgroundColor="transparent",Square150x150Logo="Assets\\Square150x150Logo.png",Square44x44Logo="Assets\\Square44x44Logo.png")
    c=ET.SubElement(e,f"{{{F}}}Capabilities");ET.SubElement(c,f"{{{R}}}Capability",Name="runFullTrust")
    return ET.tostring(e,encoding="utf-8",xml_declaration=True)

def logo(size):
    # Original programmatic geometric icon, no downloaded/bundled third-party art.
    raw=bytearray()
    for y in range(size):
        raw.append(0)
        for x in range(size):
            xx=(x+0.5-size/2)/size;yy=(y+0.5-size/2)/size;radius=xx*xx+yy*yy
            orbit=(xx+yy*.3)**2+((yy-xx*.3)*1.8)**2
            color=(28,38,57,255)
            if .055<radius<.095: color=(45,200,220,255)
            if .081<orbit<.128: color=(90,221,235,255)
            if radius<.035: color=(232,241,248,255)
            raw.extend(color)
    def chunk(t,p):return struct.pack(">I",len(p))+t+p+struct.pack(">I",zlib.crc32(t+p)&0xffffffff)
    return b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",size,size,8,6,0,0,0))+chunk(b"IDAT",zlib.compress(raw,9))+chunk(b"IEND",b"")

def stage_msix(directory, files,tag,publisher):
    write_files(directory,files);(directory/"AppxManifest.xml").write_bytes(make_manifest(tag,publisher));assets=directory/"Assets";assets.mkdir()
    for name,size in (("StoreLogo.png",50),("Square150x150Logo.png",150),("Square44x44Logo.png",44)):(assets/name).write_bytes(logo(size))

def preflight_msix(path):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size<=MAX_ARCHIVE,"invalid bounded MSIX archive")
    expected=set(FINAL_FILES)|{"AppxManifest.xml","Assets/StoreLogo.png","Assets/Square150x150Logo.png","Assets/Square44x44Logo.png","AppxBlockMap.xml","AppxSignature.p7x","[Content_Types].xml"}
    optional={"AppxMetadata/CodeIntegrity.cat","Assets/","AppxMetadata/"}
    with zipfile.ZipFile(path) as archive:
        infos=archive.infolist(); names=[i.filename.replace("\\","/") for i in infos]
        require(len(names)==len({n.casefold() for n in names}) and expected<=set(names)<=expected|optional,"unknown/duplicate/missing MSIX package entries")
        require(sum(i.file_size for i in infos)<=MAX_ARCHIVE,"MSIX expanded size exceeds limit")
        for i,name in zip(infos,names):
            limit=MAX_EXE if name=="space-browser.exe" else MAX_DOC
            require(not i.flag_bits&1 and (i.external_attr>>16)&0o170000 != 0o120000 and 0<=i.file_size<=limit,"invalid encrypted/symlink/oversize MSIX member")

def verify_msix(directory, files,tag,publisher):
    expected=set(FINAL_FILES)|{"AppxManifest.xml","Assets/StoreLogo.png","Assets/Square150x150Logo.png","Assets/Square44x44Logo.png"}
    optional={"AppxBlockMap.xml","AppxSignature.p7x","[Content_Types].xml","AppxMetadata/CodeIntegrity.cat"}
    actual={p.relative_to(directory).as_posix() for p in directory.rglob("*") if p.is_file()}
    require(expected<=actual<=expected|optional,"MSIX unexpected or missing contents")
    for name,data in files.items():require(read(directory/name,MAX_EXE if name=="space-browser.exe" else MAX_DOC)==data,"MSIX and portable contents differ")
    manifest=ET.fromstring(read(directory/"AppxManifest.xml")); canonical=ET.fromstring(make_manifest(tag,publisher))
    # MakeAppx may reformat XML; compare parsed tree element/attribute/text values.
    def tree(e): return (e.tag,dict(e.attrib),(e.text or "").strip(),[tree(c) for c in e])
    require(tree(manifest)==tree(canonical),"MSIX identity, executable, capabilities or metadata changed")
    for name,size in (("StoreLogo.png",50),("Square150x150Logo.png",150),("Square44x44Logo.png",44)):require(read(directory/"Assets"/name)==logo(size),"MSIX logo mismatch")

def final_manifest(directory,tag):
    valid_tag(tag);names=[f"space-browser-{tag}-windows-x64.msix",f"space-browser-{tag}-windows-x64.zip"]
    return "".join(f"{digest(read(directory/name,MAX_ARCHIVE))}  {name}\n" for name in sorted(names)).encode("ascii")

def main():
    p=argparse.ArgumentParser();sub=p.add_subparsers(dest="cmd",required=True)
    def identity(q):q.add_argument("--tag",required=True);q.add_argument("--commit",required=True)
    q=sub.add_parser("build");identity(q);q.add_argument("--root",type=pathlib.Path,required=True);q.add_argument("--notice-dir",type=pathlib.Path,required=True);q.add_argument("--exe",type=pathlib.Path,required=True);q.add_argument("--out",type=pathlib.Path,required=True)
    q=sub.add_parser("extract-unsigned");identity(q);q.add_argument("--archive",type=pathlib.Path,required=True);q.add_argument("--sha256",required=True);q.add_argument("--out",type=pathlib.Path,required=True)
    q=sub.add_parser("assemble-signed");identity(q);q.add_argument("--unsigned",type=pathlib.Path,required=True);q.add_argument("--unsigned-sha256",required=True);q.add_argument("--signed-exe",type=pathlib.Path,required=True);q.add_argument("--publisher",required=True);q.add_argument("--portable",type=pathlib.Path,required=True);q.add_argument("--msix-dir",type=pathlib.Path,required=True)
    q=sub.add_parser("verify-final");identity(q);q.add_argument("--unsigned",type=pathlib.Path,required=True);q.add_argument("--unsigned-sha256",required=True);q.add_argument("--portable",type=pathlib.Path,required=True);q.add_argument("--publisher",required=True);q.add_argument("--msix-dir",type=pathlib.Path,required=True);q.add_argument("--extract",type=pathlib.Path,required=True)
    q=sub.add_parser("preflight-msix");q.add_argument("--archive",type=pathlib.Path,required=True)
    q=sub.add_parser("manifest");q.add_argument("--tag",required=True);q.add_argument("--directory",type=pathlib.Path,required=True);q.add_argument("--out",type=pathlib.Path,required=True);q.add_argument("--expected-sha256")
    a=p.parse_args()
    if a.cmd=="build":
        version=valid_tag(a.tag);deal(a.tag,a.commit)
        for manifest in (a.root/"Cargo.toml",a.root/"native_shell/Cargo.toml"):
            require(tomllib.loads(read(manifest).decode())["package"]["version"]==version,"tag/workspace/native version mismatch")
        docs={k:read(a.root/source) for k,source in DOC_SOURCES.items()};require(read(a.notice_dir/"THIRD_PARTY_NOTICES.md")==docs["THIRD_PARTY_NOTICES.md"],"staged dependency notice drift");docs["RUST_STDLIB_COPYRIGHT.html"]=read(a.notice_dir/"RUST_STDLIB_COPYRIGHT.html");exe=read(a.exe,MAX_EXE);info=build_info(exe,a.tag,a.commit,docs)
        write_zip(a.out,{**docs,"space-browser.exe":exe,"BUILDINFO.json":json_bytes(info)})
    elif a.cmd=="extract-unsigned": files,_=verify_unsigned(a.archive,a.tag,a.commit,a.sha256);write_files(a.out,files)
    elif a.cmd=="assemble-signed":
        files,info=verify_unsigned(a.unsigned,a.tag,a.commit,a.unsigned_sha256); exe=read(a.signed_exe,MAX_EXE)
        require(payload_digest(exe,info["unsigned_exe_size"],True)==info["payload_sha256"],"PE content changed during signing")
        files["space-browser.exe"]=exe;files["SIGNING.json"]=json_bytes({"schema":1,"tag":a.tag,"commit":a.commit,"unsigned_archive_sha256":a.unsigned_sha256,"publisher":a.publisher,"signed_exe_sha256":digest(exe)})
        write_zip(a.portable,files);stage_msix(a.msix_dir,files,a.tag,a.publisher)
    elif a.cmd=="verify-final":
        files=verify_signed(a.portable,a.unsigned,a.tag,a.commit,a.unsigned_sha256,a.publisher);verify_msix(a.msix_dir,files,a.tag,a.publisher);write_files(a.extract,files)
    elif a.cmd=="preflight-msix":preflight_msix(a.archive)
    elif a.cmd=="manifest":
        content=final_manifest(a.directory,a.tag)
        if a.expected_sha256:valid_sha(a.expected_sha256);require(digest(content)==a.expected_sha256,"final manifest digest mismatch")
        require(not a.out.exists(),"manifest output already exists");a.out.write_bytes(content)
    return 0

if __name__=="__main__":
    try: sys.exit(main())
    except (ValueError,KeyError,TypeError,OverflowError,OSError,zipfile.BadZipFile,ET.ParseError,struct.error) as error:
        # Do not echo arbitrary artifact paths, metadata or signing details from an untrusted file.
        print(f"release validation failed ({type(error).__name__})",file=sys.stderr);sys.exit(1)
