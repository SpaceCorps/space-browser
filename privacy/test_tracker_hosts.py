import unittest

from check_tracker_hosts import (
    HEADER,
    MAX_DATA,
    MAX_EXACT,
    check_source,
    marker,
    parse_rules,
    render,
)


def raw(*rows):
    return (HEADER + "\n" + "\n".join(rows) + "\n").encode("ascii")


GOOD = raw("exact\tapi.example.com\tmixpanel", "suffix\tgoogle-analytics.com\tgoogle")


class TrackerRuleTests(unittest.TestCase):
    def test_exact_sorted_manifest_and_generated_markers(self):
        exact, suffix = parse_rules(GOOD)
        self.assertEqual(exact, ["api.example.com"])
        self.assertEqual(suffix, ["google-analytics.com"])
        for language in ("rust", "java"):
            generated = render(language, exact, suffix)
            source = ("// trusted fixture\n" + generated + "// tail\n").encode()
            check_source(source, language, generated)
            with self.assertRaises(ValueError):
                check_source(source.replace(b"api.example.com", b"api.other.com"), language, generated)
            with self.assertRaises(ValueError):
                check_source(source + source, language, generated)
            begin, end = marker(language)
            with self.assertRaises(ValueError):
                check_source((end + "\n" + begin + "\n").encode(), language, generated)

    def test_ascii_letter_final_label_accepts_canonical_punycode(self):
        exact, suffix = parse_rules(raw(
            "exact\txn--bcher-kva.example.com\tmixpanel",
            "exact\txn--bcher-kva.xn--p1ai\tmixpanel",
            "suffix\tgoogle-analytics.com\tgoogle",
        ))
        self.assertEqual(exact, ["xn--bcher-kva.example.com", "xn--bcher-kva.xn--p1ai"])
        self.assertEqual(suffix, ["google-analytics.com"])

    def test_bad_rows_refuse_entire_manifest(self):
        bad_rows = [
            "exact\t*.example.com\tmixpanel",
            "exact\thttps://example.com\tmixpanel",
            "exact\tUPPER.example.com\tmixpanel",
            "exact\tapi.example.com.\tmixpanel",
            "exact\t-example.com\tmixpanel",
            "exact\tapi..example.com\tmixpanel",
            "exact\t127.0.0.1\tmixpanel",
            "exact\t0x7f.0.0.1\tmixpanel",
            "exact\t127.0.0.0x1\tmixpanel",
            "exact\t0177.0.0.1\tmixpanel",
            "exact\t127.1\tmixpanel",
            "exact\tname.123\tmixpanel",
            "exact\t0x7f000001\tmixpanel",
            "exact\tfixture.local\tmixpanel",
            "exact\tapi.example.com\tunknown",
            "exact\tapi.example.com\tmixpanel\textra",
            "exact\tx.google-analytics.com\tmixpanel",
            "suffix\tcom.example.com\tgoogle",
        ]
        for row in bad_rows:
            with self.subTest(row=row), self.assertRaises(ValueError):
                parse_rules(raw(row, "suffix\tgoogle-analytics.com\tgoogle"))
        for data in [
            GOOD.replace(b"\n", b"\r\n"),
            GOOD[:-1],
            b"\xef\xbb\xbf" + GOOD,
            raw("suffix\tgoogle-analytics.com\tgoogle", "exact\tapi.example.com\tmixpanel"),
            raw("exact\tapi.example.com\tmixpanel", "exact\tapi.example.com\tmixpanel",
                "suffix\tgoogle-analytics.com\tgoogle"),
            raw("exact\tapi.example.com\tmixpanel"),
        ]:
            with self.assertRaises((ValueError, UnicodeError)):
                parse_rules(data)

    def test_bounds_before_output(self):
        with self.assertRaises(ValueError):
            parse_rules(b"x" * (MAX_DATA + 1))
        hosts = [f"exact\th{i:04}.example.com\tmixpanel" for i in range(MAX_EXACT + 1)]
        with self.assertRaises(ValueError):
            parse_rules(raw(*hosts, "suffix\tgoogle-analytics.com\tgoogle"))
        long_label = "x" * 64
        with self.assertRaises(ValueError):
            parse_rules(raw(f"exact\t{long_label}.example.com\tmixpanel", "suffix\tgoogle-analytics.com\tgoogle"))


if __name__ == "__main__":
    unittest.main()
