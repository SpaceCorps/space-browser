#!/usr/bin/env python3
"""Bound the exact locally generated *unsigned* MSIX before the approved native signer.
Never signs, installs, extracts paths, or treats an unsigned package as a final asset.
"""
import argparse,pathlib,re,sys,xml.etree.ElementTree as ET,zipfile
MAX_EXE=128*1024*1024;MAX_DOC=4*1024*1024;MAX_ARCHIVE=160*1024*1024
EXPECTED={'space-browser.exe','README.md','THIRD_PARTY_NOTICES.md','WHATWG-NOTICE.md','WHATWG-BSD-3-Clause.txt','RUST_STDLIB_COPYRIGHT.html','BUILDINFO.json','SIGNING.json','AppxManifest.xml','Assets/StoreLogo.png','Assets/Square150x150Logo.png','Assets/Square44x44Logo.png','AppxBlockMap.xml','[Content_Types].xml'}
OPTIONAL={'Assets/'}
def require(ok):
 if not ok:raise ValueError('unsigned candidate package refused')
def validate(path,tag,publisher):
 require(re.fullmatch(r'v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)',tag) is not None)
 require(path.name==f'space-browser-{tag}-windows-x64.msix' and path.is_file() and not path.is_symlink() and path.stat().st_size<=MAX_ARCHIVE)
 with zipfile.ZipFile(path) as z:
  infos=z.infolist();names=[i.filename.replace('\\','/') for i in infos]
  require(len(names)==len({n.casefold() for n in names}) and EXPECTED<=set(names)<=EXPECTED|OPTIONAL)
  require(sum(i.file_size for i in infos)<=MAX_ARCHIVE)
  for i,name in zip(infos,names):require(not i.flag_bits&1 and (i.external_attr>>16)&0o170000 != 0o120000 and 0<=i.file_size<=(MAX_EXE if name=='space-browser.exe' else MAX_DOC))
  lookup=dict(zip(names,infos))
  def xml(name):
   with z.open(lookup[name]) as f: data=f.read(MAX_DOC+1)
   require(len(data)<=MAX_DOC);return ET.fromstring(data)
  ns='{http://schemas.microsoft.com/appx/manifest/foundation/windows10}'
  identity=xml('AppxManifest.xml').find(ns+'Identity');require(identity is not None and identity.attrib=={'Name':'SpaceCorps.SpaceBrowser','Publisher':publisher,'Version':tag[1:]+'.0','ProcessorArchitecture':'x64'})
  block=xml('AppxBlockMap.xml');require(block.attrib.get('HashMethod')=='http://www.w3.org/2001/04/xmlenc#sha256')
if __name__=='__main__':
 p=argparse.ArgumentParser();p.add_argument('--package',type=pathlib.Path,required=True);p.add_argument('--tag',required=True);p.add_argument('--publisher',required=True);a=p.parse_args()
 try:validate(a.package,a.tag,a.publisher)
 except (ValueError,OSError,zipfile.BadZipFile,ET.ParseError,KeyError):print('Unsigned MSIX pre-sign validation refused.',file=sys.stderr);sys.exit(1)
 print('Exact unsigned MSIX identity, SHA-256 block map and bounded inventory validated.')
