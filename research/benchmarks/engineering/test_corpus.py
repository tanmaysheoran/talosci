import json
import os
import unittest
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory

from talos_ci import TalosRepository
from talos_ci._native import NativeRepo
from talos_ci.formats import inspect_format

ROOT = Path(__file__).parent
CORPUS = os.environ.get("TALOS_ADAPTIVE_FIXTURES")
AUTHOR = "Qualification <qualification@example.invalid>"
READERS = {
    "stl": "cad/stl",
    "step": "cad/step",
    "maya-ascii": "native/maya-ascii",
    "maya-binary": "native/maya-binary",
    "blend": "native/blender",
    "freecad": "native/freecad",
    "solidworks-part": "native/solidworks-part",
    "fluent-cas-h5": "ansys/fluent-case-hdf5",
    "fluent-dat-h5": "ansys/fluent-data-hdf5",
    "fluent-msh-h5": "ansys/fluent-mesh-hdf5",
    "fusion-f3d": "native/fusion-design",
}


class EngineeringCorpus(unittest.TestCase):
    def setUp(self):
        manifest = json.loads((ROOT / "sources.json").read_bytes())
        self.assertEqual(manifest["schema"], "talos.engineering-corpus.v1")
        self.files = {item["path"]: item for item in manifest["fixtures"]}
        self.assertEqual(len(self.files), len(manifest["fixtures"]))

    def test_provenance(self):
        self.assertEqual(len(self.files), 38)
        self.assertEqual(sum(row["bytes"] for row in self.files.values()), 55_634_222)
        for name, item in self.files.items():
            self.assertEqual(name, Path(name).name)
            self.assertTrue(item["license"] and item["attribution"])
            self.assertTrue(item["url"].startswith("https://"))
            self.assertRegex(item["sha256"], r"^[0-9a-f]{64}$")

    def read_pinned(self, name):
        folder = Path(CORPUS).resolve(strict=True)
        source = folder / name
        self.assertEqual(source.resolve(strict=True), folder / Path(name).name)
        self.assertFalse(source.is_symlink())
        self.assertTrue(source.is_file())
        self.assertEqual(source.stat().st_size, self.files[name]["bytes"])
        data = source.read_bytes()
        self.assertEqual(sha256(data).hexdigest(), self.files[name]["sha256"], name)
        return data

    def check_history(self, work, adaptive):
        repo = TalosRepository.init(work, offline=True)
        if adaptive:
            repo.config_set("codec.adaptive", "true")
        else:
            self.assertIn(repo.config_get("codec.adaptive"), (None, "", "false"))
        anchor = "checkout-gate-anchor.txt"
        (work / anchor).write_bytes(b"Talos checkout gate anchor\n")
        repo.add([anchor])
        base = repo.commit("Baseline", author=AUTHOR)
        for name in self.files:
            (work / name).write_bytes(self.read_pinned(name))
        repo.add(list(self.files))
        revision = repo.commit("Engineering fixtures", author=AUTHOR)
        tree = repo.snapshot_tree(revision)
        repo.checkout(base, lazy=False, force=True)
        self.assertFalse(any((work / name).exists() for name in self.files))
        repo.checkout(revision, lazy=False, force=True)
        for name, item in self.files.items():
            expected = self.read_pinned(name)
            self.assertEqual(repo.read_snapshot_file(revision, name), expected, name)
            self.assertEqual((work / name).read_bytes(), expected, name)
            result = inspect_format(repo, name, revision)
            self.assertEqual(result["snapshot"], revision)
            self.assertEqual(result["format_id"], READERS.get(item["format"]), name)
            if name == "mixing_elbow.msh.h5":
                self.assertEqual(result["units"]["length"], "in")
        del repo
        check = json.loads(NativeRepo.fsck_json(str(work)))
        self.assertFalse(check["errors"])
        self.assertFalse(check["deferred"])
        return tree

    @unittest.skipUnless(CORPUS, "requires TALOS_ADAPTIVE_FIXTURES")
    def test_pinned_offline_restoration(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            baseline = self.check_history(root / "default", False)
            adaptive = self.check_history(root / "adaptive", True)
            self.assertEqual(adaptive, baseline)


if __name__ == "__main__":
    unittest.main()
