import tempfile,unittest,zipfile
from pathlib import Path
from verify_unsigned_msix import EXPECTED,validate
class UnsignedCandidateTests(unittest.TestCase):
 def setUp(self):
  self.tmp=tempfile.TemporaryDirectory()
  self.path=Path(self.tmp.name)/'space-browser-v0.1.0-windows-x64.msix'
 def tearDown(self): self.tmp.cleanup()
 def make(self,publisher='CN=Fixture',extra=None,hashmethod='http://www.w3.org/2001/04/xmlenc#sha256'):
  with zipfile.ZipFile(self.path,'w') as z:
   for name in sorted(EXPECTED):
    body=b'fixture'
    if name=='AppxManifest.xml':
     body=(f'<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"><Identity Name="SpaceCorps.SpaceBrowser" Publisher="{publisher}" Version="0.1.0.0" ProcessorArchitecture="x64"/></Package>').encode()
    if name=='AppxBlockMap.xml': body=f'<BlockMap HashMethod="{hashmethod}"/>'.encode()
    z.writestr(name,body)
   if extra:z.writestr(extra,b'unexpected')
 def test_exact(self):self.make();validate(self.path,'v0.1.0','CN=Fixture')
 def test_publisher(self):
  self.make('CN=Other')
  with self.assertRaises(ValueError):validate(self.path,'v0.1.0','CN=Fixture')
 def test_already_signed(self):
  self.make(extra='AppxSignature.p7x')
  with self.assertRaises(ValueError):validate(self.path,'v0.1.0','CN=Fixture')
 def test_invalid_member(self):
  for extra in ('../escape','SPACE-BROWSER.EXE','arbitrary.exe'):
   self.make(extra=extra)
   with self.assertRaises(ValueError):validate(self.path,'v0.1.0','CN=Fixture')
 def test_no_sha256(self):
  self.make(hashmethod='sha1')
  with self.assertRaises(ValueError):validate(self.path,'v0.1.0','CN=Fixture')
if __name__=='__main__':unittest.main()
