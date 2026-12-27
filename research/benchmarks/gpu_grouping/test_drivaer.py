import hashlib
import io
import struct
import tarfile
import tempfile
import unittest
from pathlib import Path

import drivaer


def binary_list(code, values):
    data = struct.pack(f"<{len(values)}{code}", *values)
    count = len(values) // 3 if code == "d" else len(values)
    return f"\n{count}\n(".encode() + data + b")\n"


class SurfaceTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.points = binary_list("d", [0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
        self.offsets = binary_list("I", [0, 3, 7])
        self.faces = self.offsets + binary_list("I", [1, 0, 2, 0, 1, 2, 3])

    def test_fan_preserves_face_order_and_winding(self):
        path = self.root / "patch.stl"
        n = drivaer.export(self.points, self.faces, [(1, 1)], path)
        data = path.read_bytes()
        self.assertEqual(n, 2)
        self.assertEqual(struct.unpack_from("<I", data, 80), (n,))
        a, b = struct.iter_unpack("<12fH", data[84:])
        self.assertEqual(a, (0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 1, 0, 0))
        self.assertEqual(b, (0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 1, 0, 0))

    def test_invalid_lists_and_indices(self):
        missing = self.offsets + binary_list("I", [1, 0, 2, 0, 1, 2, 4])
        for i, (faces, patch) in enumerate(
            [(missing, (1, 1)), (self.faces, (0, 3)), (self.faces[:-2], (1, 1))]
        ):
            with self.assertRaises(ValueError):
                drivaer.export(self.points, faces, [patch], self.root / str(i))
        with self.assertRaises(ValueError):
            drivaer.deflectors(b"solid unknown\n", self.root)

    def test_pinned_members_only(self):
        archive = self.root / "source.tar.gz"
        names = {"points": self.points, "faces": self.faces, "boundary": b"sample"}
        expected = {}
        with tarfile.open(archive, "w:gz") as tar:
            for name, value in (names | {"unrelated": b"ignored"}).items():
                member = tarfile.TarInfo(f"case/constant/polyMesh/{name}")
                member.size = len(value)
                tar.addfile(member, io.BytesIO(value))
                expected[name] = {"size": len(value), "sha256": hashlib.sha256(value).hexdigest()}
        folder = self.root / "valid"
        drivaer.extract(archive, folder, expected)
        self.assertEqual({p.name: p.read_bytes() for p in folder.iterdir()}, names)
        expected["faces"]["sha256"] = "0" * 64
        with self.assertRaises(ValueError):
            drivaer.extract(archive, self.root / "bad", expected)
