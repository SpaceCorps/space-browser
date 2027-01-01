import unittest
from version import version_code, current_version
class VersionTests(unittest.TestCase):
    def test_numeric_and_monotonic(self):
        self.assertEqual(version_code("0.1.1"), 1001)
        self.assertEqual(version_code("0.1.2"), 1002)
        self.assertLess(version_code("0.1.9"), version_code("0.2.0"))
        self.assertLess(version_code("0.999.999"), version_code("1.0.0"))
        self.assertGreater(version_code(current_version()), 0)
    def test_refuse_noncanonical_or_colliding_versions(self):
        for version in ("0.0.0", "0.01.0", "v1.0.0", "1.0.0-rc", "1.1000.0", "1.0.1000", "2101.0.0"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                version_code(version)
if __name__ == "__main__": unittest.main()
