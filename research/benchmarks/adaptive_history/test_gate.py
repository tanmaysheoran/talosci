import json
import unittest
from hashlib import sha1, sha256
from io import BytesIO
from pathlib import Path
from random import Random
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from .archives import read_archive, wire_records
from .benchmark import run_study
from .corpus import NO_OP, prepare
from .reorder import replay

CONTENT_TYPES = b"""<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
  <Default Extension="bin" ContentType="application/octet-stream"/>
</Types>
"""
RELATIONSHIPS = b"""<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Target="/3D/3dmodel.model" Id="r0"
    Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"""
MODEL = b"""<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources><object id="1" type="model"><mesh>
    <vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/>
              <vertex x="0" y="1" z="0"/><vertex x="0" y="0" z="1"/></vertices>
    <triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/>
               <triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/></triangles>
  </mesh></object></resources>
  <build><item objectid="1"/></build>
</model>
"""


def fixture(originals):
    members = {
        "[Content_Types].xml": CONTENT_TYPES,
        "_rels/.rels": RELATIONSHIPS,
        "3D/3dmodel.model": MODEL,
    }
    random = Random(2026)
    for index in range(4):
        members[f"Metadata/payload-{index}.bin"] = random.randbytes(90_000) + b"r" * 40_000
    result = BytesIO()
    with ZipFile(result, "w", allowZip64=False) as archive:
        for name, data in members.items():
            archive.writestr(ZipInfo(name), data, compress_type=ZIP_DEFLATED, compresslevel=9)
    content = result.getvalue()
    name = "synthetic.3mf"
    (originals / name).write_bytes(content)
    oid = sha1(f"blob {len(content)}\0".encode() + content, usedforsecurity=False).hexdigest()
    source = {
        "model": "synthetic",
        "path": name,
        "history_mode": "controlled",
        "revisions": [
            {
                "file": name,
                "bytes": len(content),
                "sha256": sha256(content).hexdigest(),
                "git_blob_oid": oid,
                "github_blob_oid_prefix": oid[:7],
                "commit": "synthetic",
            }
        ],
    }
    return [source], content


class HistoryTests(unittest.TestCase):
    def test_controlled_history_and_input_pin(self):
        with TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            originals = scratch / "originals"
            originals.mkdir()
            sources, source = fixture(originals)
            corpus = scratch / "corpus"
            manifest = prepare(sources, originals, corpus)
            rows = manifest["models"][0]["revisions"]
            self.assertEqual(
                [r["label"] for r in rows],
                [
                    "public-original",
                    NO_OP,
                    "local-metadata-edit",
                    "reordered",
                    "archive-resave",
                ],
            )
            base, no_op, edit, reordered, resaved = (
                (corpus / row["file"]).read_bytes() for row in rows
            )
            self.assertEqual(base, no_op)
            self.assertEqual(base, source)
            base_parts, edited_parts = read_archive(base), read_archive(edit)
            self.assertEqual(
                [part for part in base_parts if base_parts[part] != edited_parts[part]],
                ["[Content_Types].xml"],
            )
            before, after = wire_records(edit)[0], wire_records(reordered)[0]
            self.assertEqual(list(after), list(reversed(before)))
            self.assertEqual(before, after)
            self.assertEqual(edited_parts, read_archive(resaved))
            self.assertNotEqual(reordered, resaved)

            (originals / "synthetic.3mf").write_bytes(b"x" + source[1:])
            with self.assertRaisesRegex(AssertionError, "SHA-256 mismatch"):
                prepare(sources, originals, scratch / "bad-corpus")

    def test_gate_uses_native_storage_and_checks_both_arms(self):
        with TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            originals = scratch / "originals"
            originals.mkdir()
            sources, source = fixture(originals)
            result, report = run_study(sources, originals, scratch, pairs=1, label="synthetic")
            self.assertEqual(json.loads(result.read_text(encoding="utf-8")), report)
            self.assertTrue(report["complete"])
            self.assertEqual(list(result.parent.iterdir()), [result])
            self.assertEqual((originals / "synthetic.3mf").read_bytes(), source)
            arms = report["runs"][0]["synthetic"]
            for arm in arms.values():
                self.assertEqual(len(arm["revisions"]), 5)
                self.assertFalse(arm["fsck"]["errors"])
                self.assertFalse(arm["fsck"]["deferred"])
                original, no_op = arm["revisions"][:2]
                self.assertEqual(original["snapshot"], no_op["snapshot"])
                self.assertEqual(no_op["added_frame_plus_layout_bytes"], 0)
                self.assertIsNone(no_op["commit"])
                self.assertTrue(all(row["wire_encoding"] == "raw-cdc" for row in arm["revisions"]))
                self.assertEqual(
                    arm["retained_frame_plus_layout_bytes"],
                    sum(row["added_frame_plus_layout_bytes"] for row in arm["revisions"]),
                )
            comparison = report["comparison"]["synthetic"]
            self.assertEqual(
                comparison["revisions"][1]["layout_changed"],
                comparison["revisions"][0]["layout_changed"],
            )
            self.assertEqual(comparison["raw"]["phases"]["checkout"]["samples"], 4)
            ratio = (
                arms["adaptive"]["retained_frame_plus_layout_bytes"]
                / arms["raw"]["retained_frame_plus_layout_bytes"]
            )
            self.assertEqual(comparison["relative_bytes"], ratio)
            self.assertEqual(comparison["retained_at_least_10_percent_less"], ratio <= 0.9)

    def test_reorder_separates_history_from_target_bytes(self):
        with TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            originals = scratch / "originals"
            originals.mkdir()
            sources, content = fixture(originals)
            result = replay(sources, originals, scratch, pairs=1)
            self.assertEqual(list(scratch.iterdir()), [originals])
            self.assertEqual((originals / "synthetic.3mf").read_bytes(), content)
            histories = result["histories"]
            for mode in ("raw", "adaptive"):
                reverse = histories["synthetic-reverse-only"][mode]
                combined = histories["synthetic-combined"][mode]
                separate = histories["synthetic-separate"][mode]
                self.assertEqual([len(reverse), len(combined), len(separate)], [2, 2, 3])
                self.assertEqual(reverse[0], combined[0])
                self.assertEqual(separate[0], combined[0])
                self.assertNotEqual(reverse[-1]["sha256"], combined[-1]["sha256"])
                self.assertEqual(separate[-1]["sha256"], combined[-1]["sha256"])
                self.assertEqual(separate[-1]["artifact_id"], combined[-1]["artifact_id"])
