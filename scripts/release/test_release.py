import pathlib,struct,tempfile,unittest,zipfile
import release_support as r
TAG="v0.1.0"; COMMIT="b"*40; PUB="CN=Test & Preview, O=Fixture"
def unsigned():
    x=bytearray(513);x[:2]=b"MZ";struct.pack_into("<I",x,0x3c,64);x[64:68]=b"PE\0\0";struct.pack_into("<HH",x,68,0x8664,1);struct.pack_into("<H",x,84,240);struct.pack_into("<H",x,88,0x20b);struct.pack_into("<I",x,196,16);x[-1]=123;return bytes(x)
def signed(x):
    c,d,_,_=r.pe_offsets(x);y=bytearray(x);y.extend(b"\0"*((-len(y))%8));offset=len(y);y.extend(struct.pack("<IHH",16,0x200,2)+b"fixture!");struct.pack_into("<I",y,c,12345);struct.pack_into("<II",y,d,offset,16);return bytes(y)
def docs():return {k:f"fixture {k}".encode() for k in r.DOC_FILES}
class Verification(unittest.TestCase):
    def test_real_payload_algorithm_excludes_only_signing_fields(self):
        x=unsigned();y=signed(x);self.assertEqual(r.payload_digest(x,len(x),False),r.payload_digest(y,len(x),True))
        tamper=bytearray(y);tamper[500]^=1;self.assertNotEqual(r.payload_digest(x,len(x),False),r.payload_digest(tamper,len(x),True))
        tamper=bytearray(y);tamper[len(x)]=1
        with self.assertRaises(ValueError):r.payload_digest(tamper,len(x),True)
        with self.assertRaises(ValueError):r.payload_digest(y+b"extra",len(x),True)
        with self.assertRaises(ValueError):r.payload_digest(y,len(y),False)
        with self.assertRaises(ValueError):r.payload_digest(b"NOT PE",6,False)
    def test_exact_archive_and_attested_payload_binding(self):
        with tempfile.TemporaryDirectory() as tmp:
            d=pathlib.Path(tmp);base=d/"unsigned.zip";portable=d/"portable.zip";exe=unsigned();info=r.build_info(exe,TAG,COMMIT,docs());bf={**docs(),"space-browser.exe":exe,"BUILDINFO.json":r.json_bytes(info)};r.write_zip(base,bf);sha=r.digest(base.read_bytes())
            expected={"schema":1,"tag":TAG,"commit":COMMIT,"unsigned_archive_sha256":sha,"publisher":PUB,"signed_exe_sha256":r.digest(signed(exe))};final={**bf,"space-browser.exe":signed(exe),"SIGNING.json":r.json_bytes(expected)};r.write_zip(portable,final);self.assertEqual(r.verify_signed(portable,base,TAG,COMMIT,sha,PUB),final)
            with self.assertRaises(ValueError):r.verify_signed(portable,base,TAG,"c"*40,sha,PUB)
            with self.assertRaises(ValueError):r.verify_signed(portable,base,TAG,COMMIT,"f"*64,PUB)
            with self.assertRaises(ValueError):r.verify_signed(portable,base,TAG,COMMIT,sha,"CN=wrong")
            broken=d/"evil.zip";changed=dict(final);changed["README.md"]=b"different";r.write_zip(broken,changed)
            with self.assertRaises(ValueError):r.verify_signed(broken,base,TAG,COMMIT,sha,PUB)
            unsafe=d/"traversal.zip";r.write_zip(unsafe,{**bf,"../escape":b"x"})
            with self.assertRaises(ValueError):r.read_zip(unsafe,r.BUILD_FILES)
            duplicate=d/"duplicate.zip"
            with zipfile.ZipFile(duplicate,"w") as z:
                for name,data in bf.items():z.writestr(name,data)
                with self.assertWarns(UserWarning):z.writestr("space-browser.exe",b"duplicate")
            with self.assertRaises(ValueError):r.read_zip(duplicate,r.BUILD_FILES)
    def test_msix_identity_and_payload_must_match(self):
        with tempfile.TemporaryDirectory() as tmp:
            p=pathlib.Path(tmp)/"package";f={**docs(),"space-browser.exe":signed(unsigned()),"BUILDINFO.json":b"fixture","SIGNING.json":b"fixture"};r.stage_msix(p,f,TAG,PUB);r.verify_msix(p,f,TAG,PUB)
            xml=(p/"AppxManifest.xml").read_bytes();self.assertIn(b"Test &amp; Preview",xml);self.assertIn(b'Version="0.1.0.0"',xml);self.assertIn(b"Windows.FullTrustApplication",xml)
            (p/"Assets"/"extra.exe").write_bytes(b"not allowed")
            with self.assertRaises(ValueError):r.verify_msix(p,f,TAG,PUB)
            (p/"Assets"/"extra.exe").unlink();(p/" AppxManifest.xml").write_bytes(xml)
            with self.assertRaises(ValueError):r.verify_msix(p,f,TAG,PUB)
            (p/" AppxManifest.xml").unlink();(p/"AppxManifest.xml").write_bytes(xml.replace(b"SpaceCorps.SpaceBrowser",b"Different.Identity"))
            with self.assertRaises(ValueError):r.verify_msix(p,f,TAG,PUB)
    def test_canonical_final_manifest_and_strict_tag(self):
        for bad in ("main","v01.1.0","v0.0.0","v1.2.3-rc1","v65536.0.0","../v1.0.0"):
            with self.assertRaises(ValueError):r.valid_tag(bad)
        with tempfile.TemporaryDirectory() as tmp:
            p=pathlib.Path(tmp);(p/f"space-browser-{TAG}-windows-x64.zip").write_bytes(b"zip");(p/f"space-browser-{TAG}-windows-x64.msix").write_bytes(b"msix")
            lines=r.final_manifest(p,TAG).decode().splitlines();self.assertEqual(len(lines),2);self.assertTrue(lines[0].endswith(".msix"));self.assertTrue(lines[1].endswith(".zip"))
    def test_msix_preflight_exact_names_expansion_and_signed_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            p=pathlib.Path(tmp);files={k:b"fixture" for k in r.FINAL_FILES|{"AppxManifest.xml","Assets/StoreLogo.png","Assets/Square150x150Logo.png","Assets/Square44x44Logo.png","AppxBlockMap.xml","AppxSignature.p7x","[Content_Types].xml"}}
            archive=p/"fixture.msix";r.write_zip(archive,files);r.preflight_msix(archive)
            no_signature=p/"unsigned.msix";r.write_zip(no_signature,{k:v for k,v in files.items() if k!="AppxSignature.p7x"})
            with self.assertRaises(ValueError):r.preflight_msix(no_signature)
            bad=p/"unsafe.msix";r.write_zip(bad,{**files,"Assets/../evil.exe":b"x"})
            with self.assertRaises(ValueError):r.preflight_msix(bad)
            dup=p/"ambiguous.msix";r.write_zip(dup,{**files,"assets/storelogo.png":b"x"})
            with self.assertRaises(ValueError):r.preflight_msix(dup)
    def test_release_workflow_never_publishes_or_runs_on_push(self):
        root=pathlib.Path(__file__).resolve().parents[2]
        for name in ('release-build.yml','release-seal.yml'):
            text=(root/'.github'/'workflows'/name).read_text(encoding='utf-8-sig')
            self.assertIn('workflow_dispatch:',text)
            self.assertNotIn('  push:',text)
            self.assertNotIn('  pull_request:',text)
            self.assertNotIn('gh release create',text)
            self.assertNotIn('gh release edit',text)
            self.assertNotIn('${{ secrets.',text)
            self.assertIn('runs-on: windows-latest',text)
    def test_candidate_workflow_and_signing_host_do_not_inherit_credentials(self):
        root=pathlib.Path(__file__).resolve().parents[2]
        build=(root/'.github/workflows/release-build.yml').read_text(encoding='utf-8')
        native=build.split('  attest-build:',1)[0]
        self.assertNotIn('id-token: write',native)
        self.assertNotIn('attestations: write',native)
        self.assertIn('Test-CandidateEnvironment.ps1',native)
        seal=(root/'.github/workflows/release-seal.yml').read_text(encoding='utf-8')
        self.assertIn('Offline reverify and execute signed candidate',seal)
        candidate=seal.split('Offline reverify and execute signed candidate',1)[1].split('  seal:',1)[0]
        self.assertNotIn('GH_TOKEN: ',candidate)
        self.assertIn('-AttestationBundle',candidate)
        self.assertIn('-TrustedRoot',candidate)
        signing=(root/'scripts/release/Sign-WindowsRelease.ps1').read_text(encoding='utf-8-sig')
        self.assertNotIn('Assert-ExeVersion',signing)
        self.assertNotIn('Assert-Render',signing)
        self.assertNotIn('Invoke-CleanCandidate',signing)
        clean=(root/'scripts/release/CandidateProcess.cs').read_text(encoding='utf-8-sig')
        self.assertIn('start.Environment.Clear()',clean)
        self.assertIn('UseShellExecute=false',clean)
        self.assertIn('CaptureLimit=32768',clean)
    def test_duplicate_json_rejected(self):
        with self.assertRaises(ValueError):r.unique_json(b'{"key":1,"key":2}')
if __name__=="__main__":unittest.main()
