import hashlib,tempfile,unittest,struct
from pathlib import Path
from setup_support import manifest,unpack_compiler,nsis_pe32_payload
class SetupPolicyTests(unittest.TestCase):
 def setUp(self):
  self.tmp=tempfile.TemporaryDirectory()
  self.base=Path(self.tmp.name);self.assets=self.base/'assets';self.assets.mkdir()
  for name in ('space-browser-v0.1.0-windows-x64.zip','space-browser-v0.1.0-windows-x64-setup.exe'):
   (self.assets/name).write_bytes(name.encode())
 def tearDown(self):self.tmp.cleanup()
 def test_manifest(self):
  out=self.base/'SHA256SUMS';manifest('v0.1.0',self.assets,out)
  expected=hashlib.sha256(out.read_bytes()).hexdigest()
  manifest('v0.1.0',self.assets,self.base/'check',expected)
 def test_manifest_mismatch(self):
  with self.assertRaises(ValueError):manifest('v0.1.0',self.assets,self.base/'SHA256SUMS','0'*64)
 def test_extra_asset(self):
  (self.assets/'unsigned.msix').write_bytes(b'bad')
  with self.assertRaises(ValueError):manifest('v0.1.0',self.assets,self.base/'SHA256SUMS')
 def test_wrong_compiler_hash(self):
  p=self.base/'nsis.zip';p.write_bytes(b'wrong')
  with self.assertRaises(ValueError):unpack_compiler(p,self.base/'compiler')
  self.assertFalse((self.base/'compiler').exists())
class NsisPeTests(unittest.TestCase):
 def make(self):
  raw=bytearray(1024)
  raw[:2]=b"MZ";struct.pack_into("<I",raw,0x3c,0x80)
  raw[0x80:0x84]=b"PE\0\0";struct.pack_into("<HH",raw,0x84,0x14c,1)
  struct.pack_into("<H",raw,0x80+20,224);opt=0x80+24
  struct.pack_into("<H",raw,opt,0x10b);struct.pack_into("<I",raw,opt+92,16)
  raw[-8:]=b"OVERLAY!"
  return raw,opt
 def test_pe32_signed_append_continuity(self):
  u,opt=self.make();v=bytearray(u);struct.pack_into("<II",v,opt+96+32,len(u),16)
  v+=struct.pack("<IHH",16,0x200,2)+b"FAKECERT"
  self.assertEqual(nsis_pe32_payload(u,len(u),False),nsis_pe32_payload(v,len(u),True))
  v[len(u)-1]^=1
  self.assertNotEqual(nsis_pe32_payload(u,len(u),False),nsis_pe32_payload(v,len(u),True))
 def test_nonfinal_or_wrong_arch(self):
  u,opt=self.make()
  struct.pack_into("<H",u,0x84,0x8664)
  with self.assertRaises(ValueError):nsis_pe32_payload(u,len(u),False)
  u,opt=self.make();v=bytearray(u);struct.pack_into("<II",v,opt+96+32,len(u),16)
  v+=struct.pack("<IHH",16,0x200,2)+b"FAKECERT"+b"trailing"
  with self.assertRaises(ValueError):nsis_pe32_payload(v,len(u),True)
 def test_static_reparse_and_owned_checks(self):
  recipe=Path(__file__).with_name("space-browser-setup.nsi").read_text()
  for required in ("GetFileAttributesW","0x400","CheckAncestors","Call CheckFreshApp","Call un.CheckOwnedApp","0x410","DisplayVersion","DisplayName","Publisher"):
   self.assertIn(required,recipe)
  self.assertNotIn("RMDir /r",recipe)
if __name__=='__main__':unittest.main()
