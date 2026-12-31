import hashlib,tempfile,unittest
from pathlib import Path
from setup_support import manifest,unpack_compiler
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
if __name__=='__main__':unittest.main()
