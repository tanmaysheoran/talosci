import hashlib
import json
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path

from drivaer import ASCII_SHA, BINARY_SHA
from summary import measurements, ranked_rows, summarize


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

    def test_stream_cannot_reuse_an_upload(self):
        path = Path(__file__).with_name("results") / "stream-t4.json"
        report = json.loads(path.read_text())
        with redirect_stdout(StringIO()):
            summarize(report)
        case = report["results"][0]
        run = next(t for t in case["trials"] if t["arm"] == "overlap")
        run["meshes"][1]["gpu"]["transfer"]["up_bytes"] = 0
        with self.assertRaises(ValueError):
            summarize(report)

    def test_ranked_dictionary_and_outputs(self):
        root = Path(__file__).parent
        digest = hashlib.sha256((root / "rank.cu").read_bytes()).hexdigest()
        binaries = set()
        for name in ("rank-t4.json", "rank-t4-repeat.json"):
            report = json.loads((root / "results" / name).read_text())
            self.assertEqual(report["schema"], "talos.gpu-ranked.v1")
            self.assertEqual(report["gpu"], "Tesla T4")
            self.assertEqual(report["cuda_source_sha256"], digest)
            binaries.add(report["binary_sha256"])
            self.assertEqual(len(report["results"]), 4)
            for case, original in zip(report["results"], self.report["results"]):
                for key in ("input_blake3", "geometry", "cells", "frame_bytes", "triangles"):
                    self.assertEqual(case[key], original[key])
                rows = ranked_rows(case)
                self.assertEqual(len(rows["cuda"]), 6)
                self.assertEqual(len(rows["vulkan"]), 6)
                rows["vulkan"][0]["unique"] += 1
                with self.assertRaises(ValueError):
                    ranked_rows(case)
        self.assertEqual(len(binaries), 1)

    def test_vehicle_history(self):
        root = Path(__file__).parent
        report = json.loads((root / "results/history-t4.json").read_text())
        self.assertEqual(report["schema"], "talos.gpu-history.v1")
        self.assertEqual(report["gpu"], "Tesla T4")
        self.assertEqual(
            report["cuda_source_sha256"],
            hashlib.sha256((root / "rank.cu").read_bytes()).hexdigest(),
        )
        with redirect_stdout(StringIO()):
            summarize(report)
        data = report["drivaer"]
        manifest = json.loads((root.parents[2] / "corpus/manifest.json").read_text())
        self.assertEqual(
            data["downloads"],
            {
                item["path"]: item["sha256"]
                for item in manifest["entries"]
                if item["set"] == "autocfd5-drivaer-coarse"
            },
        )
        (control,) = report["raw_controls"]
        self.assertEqual(data["inputs"][control["name"]], ASCII_SHA)
        self.assertEqual(control["input_bytes"], 3625595)
        self.assertEqual(control["frame_bytes"], 483097)
        self.assertEqual(data["inputs"]["deflectors"]["0-original.stl"], BINARY_SHA)
        self.assertEqual(len(report["results"]), 23)
        for tag, count in (("2a", 11003494), ("2b", 11100106)):
            self.assertEqual(sum(data["surface_triangles"][tag].values()), count)
            for case in (c for c in report["results"] if c["name"] == tag):
                self.assertEqual(case["storage"]["reused_cells"], 0)
                self.assertEqual(case["storage"]["added_bytes"], case["frame_bytes"])
        stream = json.loads((root / "results/stream-t4.json").read_text())["results"][0]
        wing = [c for c in report["results"] if c["series"] == "wing"]
        self.assertEqual([c["input_blake3"] for c in wing[:4]], stream["input_blake3"])
        for case, output in zip(wing[:4], stream["trials"][0]["meshes"], strict=True):
            self.assertEqual(case["geometry"], output["geometry"])
            self.assertEqual(case["frame_bytes"], output["frame_bytes"])
        for series, count in (("wing", 6), ("deflectors", 5)):
            cases = [c for c in report["results"] if c["series"] == series]
            self.assertEqual(len(cases), count)
            self.assertEqual(len({c["input_blake3"] for c in cases}), count - 1)
            self.assertEqual(len({c["geometry"] for c in cases}), count - 2)
            self.assertEqual(cases[-1]["input_blake3"], cases[0]["input_blake3"])
            self.assertEqual(cases[-1]["storage"]["added_bytes"], 0)
            self.assertEqual(cases[-2]["geometry"], cases[-3]["geometry"])
            self.assertEqual(cases[-2]["storage"]["reused_cells"], cases[-2]["cells"])
        with redirect_stdout(StringIO()), self.assertRaises(ValueError):
            summarize(report | {"results": [c for c in report["results"] if c["series"] != "body"]})
        report["results"][1]["storage"]["stored_bytes"] += 1
        with redirect_stdout(StringIO()), self.assertRaises(ValueError):
            summarize(report)
