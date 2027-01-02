import io
import unittest
import warnings
import zipfile
from preview_identity import ASSET, KEYS, filename, identity, requested, verify

SHA = "0123456789abcdef0123456789abcdef01234567"
RUN = "53344929690"
ATTEMPT = "2"
VERSION = "0.1.2"
ENV = dict(zip(KEYS, (SHA, RUN, ATTEMPT)))


class PreviewIdentityTest(unittest.TestCase):
    def test_exact_identity_filename_and_official_absence(self):
        value = identity(VERSION, SHA, RUN, ATTEMPT)
        self.assertEqual(value, f"{VERSION}\n{SHA}\n{RUN}\n{ATTEMPT}\n".encode("ascii"))
        self.assertEqual(requested(VERSION, ENV, False, SHA), value)
        self.assertEqual(filename(VERSION, SHA, RUN, ATTEMPT),
                         "space-browser-v0.1.2-android-ci-0123456789ab-run53344929690-a2.apk")
        self.assertIsNone(requested(VERSION, {}, False, ""))
        self.assertIsNone(requested(VERSION, {}, True, ""))

    def test_fail_closed_tag_partial_mismatch_and_malformed(self):
        for env, tagged, checked in [
            (ENV, True, SHA),
            ({KEYS[0]: SHA}, False, SHA),
            (ENV, False, "a" * 40),
            ({**ENV, KEYS[0]: "x" * 40}, False, "x" * 40),
            ({**ENV, KEYS[1]: "0"}, False, SHA),
            ({**ENV, KEYS[1]: "9" * 21}, False, SHA),
            ({**ENV, KEYS[2]: "01"}, False, SHA),
            ({**ENV, KEYS[2]: "1\n2"}, False, SHA),
            ({**ENV, KEYS[2]: ""}, False, SHA),
        ]:
            with self.subTest(env=env, tagged=tagged, checked=checked):
                with self.assertRaises(ValueError):
                    requested(VERSION, env, tagged, checked)

    def test_exact_packaged_asset_absence_duplicate_and_bounds(self):
        value = identity(VERSION, SHA, RUN, ATTEMPT)
        def archive(entries):
            result = io.BytesIO()
            with warnings.catch_warnings():
                warnings.simplefilter("ignore", UserWarning)
                with zipfile.ZipFile(result, "w") as out:
                    for data in entries:
                        out.writestr(ASSET, data)
            result.seek(0)
            return result
        verify(archive([]), None)
        verify(archive([value]), value)
        for entries, expected in [([value], None), ([], value),
                                  ([value, value], value), ([b"x" * 129], value),
                                  ([value + b"x"], value)]:
            with self.assertRaises(ValueError):
                verify(archive(entries), expected)
