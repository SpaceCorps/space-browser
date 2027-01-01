import unittest
from decoder_process_witness import PACKAGE, WORKER, witness


class DecoderProcessWitnessTest(unittest.TestCase):
    def test_exact_android15_isolated_service_suffix_and_installed_uid(self):
        raw = f"UID PID NAME\n10123 2101 {PACKAGE}\n99001 2150 {WORKER}\n1000 100 system_server\n"
        self.assertEqual(witness(raw, 10123), [(10123, 2101, PACKAGE), (99001, 2150, WORKER)])

    def test_previous_unsuffixed_name_and_other_worker_are_not_proof(self):
        for name in (PACKAGE + ":raster", PACKAGE + ":raster:OtherService", WORKER + ":unexpected"):
            with self.assertRaises(ValueError):
                witness(f"10123 2101 {PACKAGE}\n99001 2150 {name}", 10123)

    def test_distinct_independent_uid_pid_and_exact_installed_app(self):
        for raw, installed in (
            (f"10123 2101 {PACKAGE}\n10123 2150 {WORKER}", 10123),
            (f"10123 2101 {PACKAGE}\n99001 2101 {WORKER}", 10123),
            (f"10123 2101 {PACKAGE}\n99001 2150 {WORKER}", 10124),
            (f"10123 2101 {PACKAGE}\n99001 2150 {WORKER}\n99002 2151 {WORKER}", 10123),
            (f"u0_a123 2101 {PACKAGE}\n99001 2150 {WORKER}", 10123),
        ):
            with self.assertRaises(ValueError):
                witness(raw, installed)
