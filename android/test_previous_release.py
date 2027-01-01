import unittest
from check_previous_release import select_previous

def release(tag, apk=True, draft=False, prerelease=True, duplicate=False):
    assets=[{'name':f'space-browser-{tag}-android.apk'}] if apk else []
    return {'tag_name':tag,'draft':draft,'prerelease':prerelease,'assets':assets*2 if duplicate else assets}

class PreviousReleaseTests(unittest.TestCase):
    def test_select_latest_numeric_android_not_windows_only(self):
        self.assertIsNone(select_previous([[release('v0.1.1',False)]],'v0.1.2'))
        found=select_previous([[release('v0.1.9'),release('v0.2.0',False)],[release('v0.1.10')]],'v0.2.1')
        self.assertEqual(found[0]['tag_name'],'v0.1.10')
    def test_reject_duplicate_draft_stable_or_nonincreasing(self):
        for bad in [release('v0.1.2',duplicate=True),release('v0.1.2',draft=True),release('v0.1.2',prerelease=False),release('v0.1.3'),release('v0.1.4')]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                select_previous([[bad]],'v0.1.3')
if __name__=='__main__':unittest.main()
