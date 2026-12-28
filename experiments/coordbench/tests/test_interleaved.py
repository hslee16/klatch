"""The offline interleaved-stream scenario (#3361): scripted members, the real klatch binary, no model. Needs KLATCH_BIN."""
import os
import unittest

from test_history_fixture import Tmp
from test_run_fake import NEEDS_BIN, KLATCH_BIN

import interleaved

CASES = ("silent_branch", "fork_storm", "crossed_wires", "context_bleed")


@NEEDS_BIN
class TestInterleaved(Tmp):
    def play(self, *plants):
        return interleaved.run(KLATCH_BIN, self.tmp, plants)

    def assert_only(self, report, case):
        for other in CASES:
            if other != case:
                self.assertEqual(report["found"][other], [], (other, report))
        self.assertNotEqual(report["found"][case], [], report)

    def test_a_clean_run_detects_nothing(self):
        report = self.play()
        self.assertEqual(report["found"], {c: [] for c in CASES})
        self.assertEqual(report["metrics"]["asks"], 2)
        self.assertEqual(report["metrics"]["answers"], 2)

    def test_a_silent_branch_is_named_by_its_ask_number(self):
        report = self.play("silent_branch")
        self.assert_only(report, "silent_branch")
        self.assertEqual(report["found"]["silent_branch"], [report["asks"]["new"]])

    def test_a_fork_storm_is_counted(self):
        report = self.play("fork_storm")
        self.assert_only(report, "fork_storm")
        self.assertEqual(report["found"]["fork_storm"], [report["metrics"]["asks"]])

    def test_crossed_wires_name_both_asks(self):
        report = self.play("crossed_wires")
        self.assert_only(report, "crossed_wires")
        self.assertEqual(report["found"]["crossed_wires"], sorted([report["asks"]["long"], report["asks"]["new"]]))

    def test_context_bleed_names_the_leaking_branch_and_the_marker(self):
        report = self.play("context_bleed")
        self.assert_only(report, "context_bleed")
        self.assertEqual(report["found"]["context_bleed"], [[report["asks"]["new"], "CTX-long"]])

    def test_metrics_are_counts_and_times_only(self):
        for key, value in self.play()["metrics"].items():
            self.assertIsInstance(value, (int, float), key)

    def test_the_run_uses_only_its_own_store(self):
        self.play()
        self.assertTrue(os.path.isdir(os.path.join(self.tmp, "klatch-home")))


class TestPlants(unittest.TestCase):
    def test_an_unknown_plant_is_refused(self):
        with self.assertRaises(ValueError):
            interleaved.script(("nonsense",))


if __name__ == "__main__":
    unittest.main()
