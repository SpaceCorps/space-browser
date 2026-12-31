import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).parent))
import native_preview as b


SYNTHETIC_SMOKE = "\n".join([
    "native-present frame=1 page=local:home scroll=0 visible_commands=30 framebuffer=0011 width=1770 height=1140 css_width=1180 css_height=675 scale=1.500",
    "native-present frame=2 page=local:guide scroll=320 visible_commands=39 framebuffer=0022 width=1770 height=1140 css_width=1180 css_height=675 scale=1.500",
    "native-present frame=3 page=local:home scroll=0 visible_commands=30 framebuffer=0011 width=1770 height=1140 css_width=1180 css_height=675 scale=1.500",
    "native-present frame=4 page=local:guide scroll=320 visible_commands=39 framebuffer=0022 width=1770 height=1140 css_width=1180 css_height=675 scale=1.500",
    b.SMOKE_DONE,
])


class BenchmarkTests(unittest.TestCase):
    def test_strict_ppm_validation(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "test.ppm"
            header = b"P6\n2 2\n255\n"
            # Four nonuniform pixels. A whitespace-valued first channel is a pixel, not a header separator.
            pixels = b"\x20\x00\x00\x00\x01\x00\x00\x00\x02\x03\x04\x05"
            path.write_bytes(header+pixels)
            proof = b.verify_ppm(path,(2,2))
            self.assertEqual(proof["pixel_bytes"],12)
            path.write_bytes(header+pixels[:-1])
            with self.assertRaises(ValueError): b.verify_ppm(path,(2,2))
            path.write_bytes(header+b"\x10\x20\x30"*4)
            with self.assertRaises(ValueError): b.verify_ppm(path,(2,2))
            with self.assertRaises(ValueError): b.verify_ppm(path,(1,1))

    def test_receipt_requires_four_verified_presents_and_actual_viewport(self):
        lines=list(enumerate(SYNTHETIC_SMOKE.splitlines(),100))
        stamp,proof=b.parse_smoke(lines)
        self.assertEqual(stamp,100)
        self.assertEqual(proof["viewport"],{"device_width":1770,"device_height":1140,"css_width":1180,"css_height":675,"scale":1.5})
        self.assertTrue(proof["viewport_constant"])
        with self.assertRaises(ValueError): b.parse_smoke(lines[:-1])
        changed=[(stamp,line.replace("scroll=320","scroll=321")) for stamp,line in lines]
        with self.assertRaises(ValueError): b.parse_smoke(changed)
        changed=lines[:]
        changed[2]=(changed[2][0], changed[2][1].replace("width=1770","width=1771"))
        self.assertFalse(b.parse_smoke(changed)[1]["viewport_constant"])

    def test_modern_smoke_accepts_exact_zoom_sequence_but_not_changed_state(self):
        lines = SYNTHETIC_SMOKE.splitlines()[:-1]
        modern = []
        for i, line in enumerate(lines):
            if i in (1, 3):
                line = line.replace("css_width=1180 css_height=675",
                                    "css_width=944 css_height=540")
            tabs, active, zoom = b.EXPECTED_TAB_STATES[i]
            modern.append(f"{line} tabs={tabs} active_tab={active} zoom={zoom}")
        modern.append(b.SMOKE_DONE_MODERN)
        _, proof = b.parse_smoke(list(enumerate(modern,100)))
        self.assertFalse(proof["viewport_constant"])
        self.assertEqual(len(proof["viewport_sequence"]),4)
        self.assertEqual(proof["tab_state_sequence"],[list(x) for x in b.EXPECTED_TAB_STATES])
        self.assertEqual(proof["receipt_kind"],"tabs_zoom")
        same = b.comparison_workload("smoke",proof)
        different = modern[:]
        different[1] = different[1].replace("css_width=944","css_width=945")
        self.assertNotEqual(same,b.comparison_workload("smoke",b.parse_smoke(list(enumerate(different)))[1]))
        wrong = modern[:]
        wrong[1] = wrong[1].replace("zoom=125","zoom=100")
        with self.assertRaises(ValueError): b.parse_smoke(list(enumerate(wrong)))
        wrong = modern[:]
        wrong[1] = wrong[1].replace(" active_tab=1","")
        with self.assertRaises(ValueError): b.parse_smoke(list(enumerate(wrong)))

    def test_actual_subprocess_smoke_metrics_and_no_raw_stdout_leak(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp); env=b.isolated_env(root)
            script="import time\ntime.sleep(.04)\nprint('private-path-placeholder',flush=True)\nprint("+repr(SYNTHETIC_SMOKE)+",flush=True)\ntime.sleep(.05)"
            result=b.trial([sys.executable,"-c",script],"smoke",root,env,15,10)
            self.assertTrue(result["ok"],result)
            self.assertTrue(result["comparable_viewport"])
            self.assertIsNotNone(result["startup_to_verified_first_present_ms"])
            self.assertIsNone(result["startup_to_verified_ppm_receipt_ms"])
            self.assertGreater(result["wall_ms"],result["startup_to_verified_first_present_ms"])
            self.assertGreater(result["memory_samples"],0)
            self.assertIsNotNone(result["process_cpu_ms"])
            if os.name == "nt":
                self.assertGreater(result["peak_sampled_private_bytes"],0)
                self.assertGreater(result["kernel_peak_working_set_bytes_observed"],0)
            self.assertNotIn("private-path-placeholder",json.dumps(result))

    def test_actual_subprocess_ppm_receipt_and_pixels(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp); env=b.isolated_env(root); path=root/"frame.ppm"
            script="from pathlib import Path\nimport sys\np=Path(sys.argv[1]); p.write_bytes(b'P6\\n1180 760\\n255\\n'+b'\\x00\\x00\\x00'+b'\\x01\\x02\\x03'*(1180*760-1))\nprint('rendered real display list 1180x760, commands=30, glyphs=681, framebuffer=0011',flush=True)"
            result=b.trial([sys.executable,"-c",script,str(path)],"ppm",root,env,15,10,path)
            self.assertTrue(result["ok"],result)
            self.assertIsNone(result["proof"]["viewport"]["css_height"])
            self.assertFalse(result["proof"]["viewport"]["document_css_viewport_reported"])
            self.assertIsNotNone(result["startup_to_verified_ppm_receipt_ms"])
            self.assertIsNone(result["startup_to_verified_first_present_ms"])
            self.assertEqual(result["proof"]["pixel_bytes"],1180*760*3)

    def test_timeout_and_missing_receipt_do_not_invent_first_frame(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp); env=b.isolated_env(root)
            missing=b.trial([sys.executable,"-c","print('ok')"],"smoke",root,env,5,10)
            self.assertFalse(missing["ok"])
            self.assertIsNone(missing["startup_to_verified_first_present_ms"])
            timed=b.trial([sys.executable,"-c","import time; time.sleep(10)"],"smoke",root,env,.1,10)
            self.assertTrue(timed["timed_out"])
            self.assertIsNone(timed["startup_to_verified_first_present_ms"])

    def test_summary_separates_profile_conditions_and_inconsistent_content(self):
        base={"mode":"ppm","ok":True,"comparable_viewport":True,"proof":{"pixel_sha256":"a"},"startup_to_verified_first_present_ms":None,"startup_to_verified_ppm_receipt_ms":10,"wall_ms":15,"process_cpu_ms":4,"peak_sampled_working_set_bytes":100,"peak_sampled_private_bytes":90,"kernel_peak_working_set_bytes_observed":120}
        rows=[dict(base,iteration=1),dict(base,iteration=2,startup_to_verified_ppm_receipt_ms=8),dict(base,iteration=3,comparable_viewport=False)]
        summary=b.summary(rows,"ppm")
        self.assertEqual(summary["same_viewport"],2)
        self.assertEqual(summary["fresh_profile_first_process"]["startup_to_verified_ppm_receipt_ms"]["median"],10)
        self.assertEqual(summary["repeated_same_profile"]["startup_to_verified_ppm_receipt_ms"]["median"],8)
        self.assertFalse(summary["repeatable_same_workload"])
        rows[1]["proof"]={"pixel_sha256":"b"}
        self.assertFalse(b.summary(rows,"ppm")["fixture_output_consistent"])


if __name__ == "__main__":
    unittest.main()
