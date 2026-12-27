import json
import unittest
from pathlib import Path

from summary import measurements, summarize


class ReportTests(unittest.TestCase):
    def setUp(self):
        path = Path(__file__).with_name("results") / "t4.json"
        self.report = json.loads(path.read_text())
        self.case = self.report["results"][0]

    def test_paired_hardware_trials(self):
        self.assertEqual(self.report["device"], "DiscreteGpu")
        self.assertEqual(self.report["backend"], "Vulkan")
        self.assertFalse(self.report["check_only"])
        cases = {case["name"]: case for case in self.report["results"]}
        self.assertEqual(set(cases), {"counter.unitsmm.STL", "woman.stl", "wing", "wing-shuffled"})
        self.assertEqual(cases["wing"]["geometry"], cases["wing-shuffled"]["geometry"])
        self.assertNotEqual(cases["wing"]["input_blake3"], cases["wing-shuffled"]["input_blake3"])
        for case in cases.values():
            rows = measurements(case)
            for arm, trials in rows.items():
                self.assertEqual([t["round"] for t in trials], [1, 2, 3, 4, 5])
                positions = [i % 5 for i, t in enumerate(case["trials"][5:]) if t["arm"] == arm]
                self.assertEqual(sorted(positions), list(range(5)))
                for t in trials:
                    self.assertGreaterEqual(t["total_ms"], t["group_ms"])
                    if t["transfer"]:
                        self.assertGreaterEqual(t["group_ms"], t["dispatch_ms"])

    def test_incomplete_or_mislabeled(self):
        with self.assertRaises(ValueError):
            summarize(self.report | {"check_only": True})
        with self.assertRaises(ValueError):
            summarize(self.report | {"device": "Cpu"})
        with self.assertRaises(ValueError):
            measurements(self.case | {"trials": self.case["trials"][1:]})
        with self.assertRaises(ValueError):
            measurements(self.case | {"triangles": 1})
