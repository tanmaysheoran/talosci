import csv
import json
import unittest
from pathlib import Path
from statistics import median

from publication import grouping_rows, history_rows, ranked_session_rows


BENCHMARK = Path(__file__).resolve().parent
DOWNLOADS = BENCHMARK.parents[2] / "site/research/gpu-stl"
METHODS = ("cpu", "cpu_index", "cpu_scatter", "cpu_rank", "cuda", "vulkan")
TOTAL_COLUMNS = [f"{method}_total_ms" for method in METHODS]


def evidence(name):
    return json.loads((BENCHMARK / "results" / f"{name}.json").read_text(encoding="utf-8"))["results"]


def download(name):
    with (DOWNLOADS / f"{name}.csv").open(encoding="utf-8", newline="") as source:
        reader = csv.DictReader(source)
        return reader.fieldnames, list(reader)


def warm_trials(case, arm):
    return [trial for trial in case["trials"] if trial["arm"] == arm and trial["round"] > 0]


class PublicationTests(unittest.TestCase):
    def assert_method_medians(self, row, case):
        for method, column in zip(METHODS, TOTAL_COLUMNS, strict=True):
            trials = warm_trials(case, method)
            self.assertEqual(float(row[column]), median(t["total_ms"] for t in trials))

    def test_history_csv_matches_revisions(self):
        header, rows = download("history")
        self.assertEqual(header, [
            "series", "revision", "triangles", "cells", "reused_cells", "added_bytes",
            "cumulative_bytes", "standalone_frame_bytes", *TOTAL_COLUMNS,
        ])
        self.assertEqual(len(rows), 23)
        cumulative = {}
        for row, case in zip(rows, evidence("history-t4"), strict=True):
            series = case["series"]
            with self.subTest(series=series, revision=case["name"]):
                self.assertEqual((row["series"], row["revision"]), (series, case["name"]))
                for column in ("triangles", "cells"):
                    self.assertEqual(int(row[column]), case[column])
                for column in ("reused_cells", "added_bytes"):
                    self.assertEqual(int(row[column]), case["storage"][column])
                self.assertEqual(int(row["standalone_frame_bytes"]), case["frame_bytes"])
                cumulative[series] = cumulative.get(series, 0) + int(row["added_bytes"])
                self.assertEqual(int(row["cumulative_bytes"]), cumulative[series])
                self.assertEqual(int(row["cumulative_bytes"]), case["storage"]["stored_bytes"])
                self.assert_method_medians(row, case)

    def test_history_csv_reproduces_vehicle_totals(self):
        _, rows = download("history")
        expected = {
            "2a": (
                (11003494, 2012, 0, 144198288, 144198288, 144198288),
                (9521.6570425, 9638.3826415, 7808.0878265, 6380.626317, 4378.860795, 5302.611433),
            ),
            "2b": (
                (11100106, 2064, 0, 144991596, 289189884, 144991596),
                (10033.6574915, 10011.7933945, 7427.3548665, 6320.5419325, 4957.768857, 4915.1842505),
            ),
        }
        storage_columns = (
            "triangles", "cells", "reused_cells", "added_bytes", "cumulative_bytes",
            "standalone_frame_bytes",
        )
        for revision, (storage, times) in expected.items():
            with self.subTest(revision=revision):
                parts = [row for row in rows if row["revision"] == revision]
                self.assertEqual(len(parts), 6)
                self.assertEqual(len({part["series"] for part in parts}), 6)
                self.assertEqual(
                    tuple(sum(int(part[column]) for part in parts) for column in storage_columns),
                    storage,
                )
                for column, total in zip(TOTAL_COLUMNS, times, strict=True):
                    self.assertAlmostEqual(sum(float(part[column]) for part in parts), total, places=7)
                best_cpu = sum(min(float(part[column]) for column in TOTAL_COLUMNS[:4]) for part in parts)
                self.assertAlmostEqual(best_cpu, times[3], places=7)

    def test_ranked_csv_keeps_both_sessions(self):
        header, rows = download("ranked")
        self.assertEqual(header, ["session", "input", "triangles", "up_bytes", "down_bytes", *TOTAL_COLUMNS])
        self.assertEqual(len(rows), 8)
        cases = [
            (session, case)
            for session in ("rank-t4", "rank-t4-repeat")
            for case in evidence(session)
        ]
        for row, (session, case) in zip(rows, cases, strict=True):
            with self.subTest(session=session, name=case["name"]):
                self.assertEqual((row["session"], row["input"]), (session, case["name"]))
                self.assertEqual(int(row["triangles"]), case["triangles"])
                self.assert_method_medians(row, case)
                for arm in ("cuda", "vulkan"):
                    for trial in warm_trials(case, arm):
                        for column in ("up_bytes", "down_bytes"):
                            self.assertEqual(int(row[column]), trial["transfer"][column])

    def test_grouping_csv_matches_all_arms(self):
        header, rows = download("grouping")
        self.assertEqual(header, [
            "input", "arm", "triangles", "total_ms", "up_bytes", "down_bytes",
            "device_upload_ms", "device_readback_ms", "encode_ms",
        ])
        self.assertEqual(len(rows), 20)
        cases = [
            (case, arm)
            for case in evidence("t4")
            for arm in ("cpu", "cpu_index", "full", "compact", "resident")
        ]
        for row, (case, arm) in zip(rows, cases, strict=True):
            with self.subTest(name=case["name"], arm=arm):
                self.assertEqual((row["input"], row["arm"]), (case["name"], arm))
                self.assertEqual(int(row["triangles"]), case["triangles"])
                trials = warm_trials(case, arm)
                for column in ("total_ms", "encode_ms"):
                    self.assertEqual(float(row[column]), median(t[column] for t in trials))
                transfers = [trial["transfer"] for trial in trials]
                if arm in ("cpu", "cpu_index"):
                    self.assertEqual((row["up_bytes"], row["down_bytes"]), ("0", "0"))
                    self.assertEqual((row["device_upload_ms"], row["device_readback_ms"]), ("", ""))
                    continue
                for transfer in transfers:
                    for column in ("up_bytes", "down_bytes"):
                        self.assertEqual(int(row[column]), transfer[column])
                for column in ("upload_ms", "readback_ms"):
                    self.assertEqual(float(row[f"device_{column}"]), median(t[column] for t in transfers))

    def test_exports_reject_incomplete_cases_and_trial_sets(self):
        for name, rows in (
            ("history-t4", history_rows),
            ("rank-t4", lambda cases: ranked_session_rows("rank-t4", cases)),
            ("rank-t4-repeat", lambda cases: ranked_session_rows("rank-t4-repeat", cases)),
            ("t4", grouping_rows),
        ):
            cases = evidence(name)
            with self.subTest(evidence=name):
                with self.assertRaisesRegex(ValueError, "incomplete or duplicate cases"):
                    rows(cases[1:])
                with self.assertRaisesRegex(ValueError, "incomplete or duplicate cases"):
                    rows(cases[1:] + [cases[-1]])
                with self.assertRaises(ValueError):
                    rows([cases[0] | {"trials": cases[0]["trials"][:-1]}, *cases[1:]])
