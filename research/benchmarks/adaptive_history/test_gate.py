import json
import shutil
import unittest
from hashlib import sha1, sha256
from io import BytesIO
from pathlib import Path
from random import Random
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo
from zlib import compress

from .archives import read_archive, wire_records
from .benchmark import run_study
from .contents import study
from .corpus import NO_OP, prepare
from .families import MANIFEST
from .families import prepare as prepare_families
from .reader import Reader, join_planes, number_references, rebuild
from .reorder import replay
from .step_edits import DEFINITION, history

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


STEP = b"ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n%sENDSEC;\nEND-ISO-10303-21;\n" % b"".join(
    b"#%d = CARTESIAN_POINT ( 'NONE', ( %d.25, 0.5, 1.0 ) ) ;\n#%d=VERTEX_POINT('',#%d);\n"
    % (index, index, index + 1, index)
    for index in range(1, 400, 2)
)


def pins(versions):
    return [
        {"label": label, "bytes": len(data), "sha256": sha256(data).hexdigest()}
        for label, data in versions
    ]


class FamilyTests(unittest.TestCase):
    def test_step_edits_change_only_what_they_name(self):
        versions = dict(history(STEP))
        self.assertEqual(
            list(versions), ["baseline", NO_OP, "local-edit", "reordered", "renumbered"]
        )
        baseline, same, moved, reordered, renumbered = versions.values()
        self.assertEqual(baseline, same)
        self.assertEqual(sum(a != b for a, b in zip(baseline, moved, strict=True)), 1)
        self.assertNotEqual(moved, reordered)
        self.assertEqual(sorted(moved.splitlines()), sorted(reordered.splitlines()))
        ids = [sorted(int(i) for i in DEFINITION.findall(v)) for v in (reordered, renumbered)]
        self.assertEqual(ids, [list(range(1, 401)), list(range(1, 402))])

    def test_family_inputs_are_pinned(self):
        with TemporaryDirectory() as tmp:
            inputs = Path(tmp) / "inputs"
            inputs.mkdir()
            (inputs / "part.step").write_bytes(STEP)
            model = {
                "model": "part",
                "path": "model.step",
                "history": "controlled",
                "file": "part.step",
                "revisions": pins(history(STEP)),
            }
            prepared = prepare_families([model], inputs, Path(tmp) / "corpus")
            self.assertEqual(len(prepared["models"][0]["revisions"]), 5)
            (inputs / "part.step").write_bytes(STEP.replace(b"0.5", b"0.6", 1))
            with self.assertRaisesRegex(AssertionError, "SHA-256 mismatch"):
                prepare_families([model], inputs, Path(tmp) / "changed")

    def test_family_manifest_names_every_input_once(self):
        models = json.loads(MANIFEST.read_text(encoding="utf-8"))
        self.assertEqual(len({model["model"] for model in models}), len(models))
        for model in models:
            self.assertTrue(model["family"] and model["origin"])
            for pin in model["revisions"]:
                self.assertRegex(pin["sha256"], r"^[0-9a-f]{64}$")
                self.assertGreater(pin["bytes"], 0)


class ReaderTests(unittest.TestCase):
    def test_reader_follows_the_published_format(self):
        numbers = b"\x01\0\0\0\x03\0\0\0\xff"
        self.assertEqual(join_planes(b"\x01\x03" + bytes(6) + b"\xff", 4), numbers)
        self.assertEqual(join_planes(b"\x01\x02" + bytes(6) + b"\xff", 5), numbers)
        self.assertEqual(join_planes(numbers, 0), numbers)
        steps = Reader(b"\xf0\x01" + bytes([40, 2, 2]))
        text = number_references(b"\x01=A(\x01);\x01 =B(\x01);", steps, 0)
        self.assertEqual(text, b"#120=A(#100);#121 =B(#120);")
        with self.assertRaises(AssertionError):
            join_planes(numbers, 6)
        packed = compress(b"abc" * 9, wbits=-15)
        recipe = bytes([4, 0, 2, 4, 5, 1, 1, 2, 6, 27, len(packed), 0])
        output, produced, _ = rebuild(recipe, b"<>", [b"hello!" + b"abc" * 9])
        self.assertEqual(output, b"<>aGVsbG8=!" + packed)
        self.assertEqual(
            produced, {"framing": 2, "base64": 8, "content": 1, "deflate": len(packed)}
        )

    @unittest.skipUnless(shutil.which("zstd"), "Needs the zstd command")
    def test_reader_rebuilds_a_stored_archive_without_talos(self):
        with TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            originals = scratch / "originals"
            originals.mkdir()
            _, content = fixture(originals)
            pin = {"label": "only", "file": "synthetic.3mf", "bytes": len(content)}
            pin["sha256"] = sha256(content).hexdigest()
            model = {"model": "synthetic", "path": "model.3mf", "history": "single"}
            result = study([{**model, "revisions": [pin]}], originals, scratch)
            (row,) = result["models"]["synthetic"]
            self.assertEqual(row["encoding"], "adaptive-streams-v1")
            self.assertEqual(sum(row["produced_by"].values()), len(content))
            self.assertGreater(row["produced_by"]["deflate"], len(content) // 2)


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
                self.assertEqual(
                    arm["retained_frame_plus_layout_bytes"],
                    sum(row["added_frame_plus_layout_bytes"] for row in arm["revisions"]),
                )
            encodings = {
                mode: {row["wire_encoding"] for row in arm["revisions"]}
                for mode, arm in arms.items()
            }
            self.assertEqual(encodings, {"raw": {"raw-cdc"}, "adaptive": {"adaptive-streams-v1"}})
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
