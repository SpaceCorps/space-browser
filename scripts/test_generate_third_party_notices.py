#!/usr/bin/env python3
import tempfile
import unittest
from pathlib import Path
from generate_third_party_notices import (
    NoticeError, Text, collect_package_notices, dependency_scopes, render, sha,
)


def package(pid, name, directory, source="registry+fixture", kind="lib"):
    return dict(id=pid,name=name,version="1.0.0",manifest_path=str(directory/"Cargo.toml"),source=source,
                license="MIT OR Apache-2.0",targets=[dict(kind=[kind])])


def edge(pkg,kind=None): return dict(pkg=pkg,dep_kinds=[dict(kind=kind)])


class Notices(unittest.TestCase):
    def test_graph_scope_excludes_dev_and_off_target(self):
        p=Path("fixture")
        ps=[package("r","space-browser-native-shell",p,None),package("a","runtime",p),package("b","build",p),package("c","macro",p,kind="proc-macro"),package("d","dev",p),package("e","offtarget",p)]
        m=dict(packages=ps,resolve=dict(root="r",nodes=[dict(id="r",deps=[edge("a"),edge("b","build"),edge("c"),edge("d","dev")])]+[dict(id=x,deps=[]) for x in "abcde"]))
        self.assertEqual(dependency_scopes(m),{"r":{"runtime"},"a":{"runtime"},"b":{"build"},"c":{"build"}})

    def test_exact_source_notices_and_vendored_engine(self):
        with tempfile.TemporaryDirectory() as d:
            r=Path(d);(r/"LICENSE-MIT").write_bytes(b"Exact copyright A\r\nLicense\r\n");(r/"NOTICE").write_bytes(b"Exact notice B\n");(r/"quickjs").mkdir();(r/"quickjs"/"LICENSE").write_bytes(b"Vendored MIT copyright\n")
            p=package("a","rquickjs-sys",r);n=collect_package_notices(p)
            self.assertEqual([x.relative_name for x in n],["LICENSE-MIT","NOTICE","quickjs/LICENSE"])
            self.assertEqual(n[0].digest,sha(b"Exact copyright A\r\nLicense\r\n"));self.assertEqual(n[0].content,"Exact copyright A\nLicense\n")

    def test_aws_lc_nested_vendor_license_included(self):
        with tempfile.TemporaryDirectory() as d:
            r=Path(d);(r / 'aws-lc' / 'third_party' / 'fiat').mkdir(parents=True)
            (r/'LICENSE').write_text('Crate terms',encoding='utf-8')
            (r/'aws-lc'/'LICENSE').write_text('Upstream terms',encoding='utf-8')
            (r/'aws-lc'/'third_party'/'fiat'/'LICENSE').write_text('Fiat terms',encoding='utf-8')
            p=package('a','aws-lc-sys',r)
            self.assertEqual({x.relative_name for x in collect_package_notices(p)},{'LICENSE','aws-lc/LICENSE','aws-lc/third_party/fiat/LICENSE'})
            (r/'aws-lc'/'third_party'/'fiat'/'LICENSE').unlink()
            with self.assertRaises(NoticeError):collect_package_notices(p)

    def test_nested_polyfill_and_crypto_notices_preserved(self):
        with tempfile.TemporaryDirectory() as d:
            r=Path(d);(r/'src'/'spin').mkdir(parents=True);(r/'LICENSE').write_text('Crate terms',encoding='utf-8');(r/'src'/'spin'/'LICENSE').write_text('Spin copyright',encoding='utf-8')
            p=package('a','tracing-core',r)
            self.assertEqual({x.relative_name for x in collect_package_notices(p)},{'LICENSE','src/spin/LICENSE'})
            (r/'src'/'spin'/'LICENSE').unlink()
            with self.assertRaises(NoticeError):collect_package_notices(p)

    def test_missing_and_outside_notice_refused(self):
        with tempfile.TemporaryDirectory() as d:
            r=Path(d);crate=r/"crate";crate.mkdir();p=package("a","fixture",crate)
            with self.assertRaises(NoticeError):collect_package_notices(p)
            (r/"LICENSE").write_text("Outside must not be read",encoding="utf-8");p["license_file"]="../LICENSE"
            with self.assertRaises(NoticeError):collect_package_notices(p)

    def test_render_deterministic_exact_hashes_and_no_host_paths(self):
        with tempfile.TemporaryDirectory() as d:
            r=Path(d);(r/"Cargo.lock").write_text("fixture lock",encoding="utf-8");dep=r/"runtime";dep.mkdir();raw=b"Fixture copyright\nPermission terms\n";(dep/"LICENSE").write_bytes(raw)
            m=dict(workspace_root=str(r),packages=[package("r","space-browser-native-shell",r,None),package("a","runtime",dep)],resolve=dict(root="r",nodes=[dict(id="r",deps=[edge("a")]),dict(id="a",deps=[])]))
            whatwg=[Text("data/NOTICE.md",sha(raw),raw.decode())]
            a=render(m,"x86_64-pc-windows-msvc",[],False,whatwg,"rustc fixture",b"stdlib test")
            b=render(m,"x86_64-pc-windows-msvc",[],False,whatwg,"rustc fixture",b"stdlib test")
            self.assertEqual(a,b);self.assertNotIn(str(r),a);self.assertIn(sha((r/"Cargo.lock").read_bytes()),a);self.assertIn(sha(raw),a)
            self.assertIn("does not declare or grant a license",a);self.assertEqual(a.count("Fixture copyright\nPermission terms"),1)

    def test_unknown_local_package_requires_manual_review(self):
        with tempfile.TemporaryDirectory() as d:
            r=Path(d);(r/"Cargo.lock").write_text("lock",encoding="utf-8")
            m=dict(workspace_root=str(r),packages=[package("r","space-browser-native-shell",r,None),package("a","unclassified",r,None)],resolve=dict(root="r",nodes=[dict(id="r",deps=[edge("a")]),dict(id="a",deps=[])]))
            with self.assertRaises(NoticeError):render(m,"x86_64-pc-windows-msvc",[],False,[],"rustc fixture",b"stdlib")

if __name__ == "__main__": unittest.main()
