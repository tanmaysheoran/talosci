"""Check which viewer kind the server reports for model and solver files."""

import pytest
from talos_ci.server.files import file_kind


@pytest.mark.parametrize(
    ("path", "data", "kind"),
    [
        ("cad/wing.ply", b"ply\nformat ascii 1.0\n", "ply"),
        ("cad/WING.PLY", b"ply\nformat binary_little_endian 1.0\n\0\xff", "ply"),
        ("cad/Wing.Obj", b"v 0 0 0\n", "obj"),
        ("cad/latin1.obj", b"# caf\xe9\nv 0 0 0\n", "obj"),
        ("build/main.obj", b"\x64\x86\x02\0\0\0", "binary"),
        ("grid/wing.b8.UGRID", b"\0\0\0\x01", "ugrid"),
        ("grid/wing.ugrid", b"8 12 0 0 0 0 1\n", "ugrid"),
        ("cad/wing.STL", b"solid wing", "stl"),
    ],
)
def test_model_kinds(path, data, kind):
    assert file_kind(path, data) == kind


@pytest.mark.parametrize(
    "name",
    [
        "a.sldprt", "a.SLDASM", "a.slddrw", "a.sldblk", "a.blend", "a.fbx", "a.glb",
        "a.sim", "a.ccm", "a.cgns", "a.cas", "a.msh", "a.cas.h5", "a.MSH.H5",
    ],
)
def test_native_files_stay_out_of_the_text_editor(name):
    assert file_kind(f"cad/{name}", b"plain text") == "binary"


def test_other_files_are_still_classified_by_content():
    assert file_kind("results.h5", b"plain text") == "text"
    assert file_kind("results.h5", b"\x89HDF\r\n\x1a\n\0") == "binary"
    assert file_kind("ply", b"plain text") == "text"
    assert file_kind("case.yaml", b"a: 1") == "yaml"
