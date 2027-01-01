import unittest
from launcher_anr import browser_receipt, close_point

EXACT = b'''<hierarchy><node package="android"><node package="android"
 resource-id="android:id/alertTitle" text="Pixel Launcher isn't responding"/>
 <node package="android" resource-id="android:id/aerr_close" class="android.widget.Button"
 text="Close app" enabled="true" clickable="true" bounds="[70,898][1010,1024]"/></node></hierarchy>'''


class LauncherAnrTests(unittest.TestCase):
    def test_exact_system_launcher_anr(self):
        self.assertEqual(close_point(EXACT), (540, 961))

    def test_actual_browser_receipt_not_modal_or_wrong_address(self):
        page='<hierarchy><node package="tech.spacecorps.browser" text="Rust rendered local:home · 20 commands"/></hierarchy>'.encode()
        self.assertTrue(browser_receipt(page,"local:home"))
        self.assertFalse(browser_receipt(page,"local:guide"))
        self.assertFalse(browser_receipt(EXACT,"local:home"))
        self.assertFalse(browser_receipt(page.replace(b"tech.spacecorps.browser",b"android"),"local:home"))

    def test_browser_or_other_dialog_never_dismissed(self):
        for bad in (
            EXACT.replace(b"Pixel Launcher", b"Space Browser"),
            EXACT.replace(b'package="android"', b'package="tech.spacecorps.browser"', 1),
            EXACT.replace(b'android:id/aerr_close', b'android:id/aerr_wait'),
            EXACT.replace(b'Close app', b'Wait'),
            EXACT.replace(b'clickable="true"', b'clickable="false"'),
            EXACT.replace(b'[70,898][1010,1024]', b'[100,500][1,501]'),
            EXACT + b'<untrusted/>',
            b"<hierarchy/>",
            b"x" * (1024 * 1024 + 1),
        ):
            with self.subTest(bad=bad[:100]):
                self.assertIsNone(close_point(bad))


if __name__ == "__main__":
    unittest.main()
