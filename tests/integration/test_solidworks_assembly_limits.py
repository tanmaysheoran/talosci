import json
from types import SimpleNamespace

import pytest
from fastapi import HTTPException
from talos_ci.server import format_native


def test_solidworks_assembly_bounds_part_json_before_decoding(monkeypatch):
    names = ["one.sldprt", "two.sldprt"]
    snapshot = SimpleNamespace(
        entries={name: {"mode": "0644"} for name in names},
        artifact=lambda _path: {"size_bytes": 1},
        read=lambda _artifact, _limit: b"x",
    )
    refs = json.dumps(names)
    part_scene = json.dumps({
        "geometry": {"positions": [0, 0, 0, 1, 0, 0, 0, 1, 0], "indices": [0, 1, 2]},
        "objects": [{
            "id": "part", "name": "Pièce", "first_triangle": 0, "triangle_count": 1,
        }],
    }, ensure_ascii=False)
    part_bytes = len(part_scene.encode("utf-8"))
    monkeypatch.setattr(format_native._native, "_solidworks_assembly_refs", lambda _: refs)
    monkeypatch.setattr(format_native._native, "_design_scene", lambda *_: part_scene)
    decoded = []

    def loads(raw):
        if raw == part_scene:
            decoded.append(raw)
        return json.loads(raw)

    monkeypatch.setattr(format_native, "json", SimpleNamespace(loads=loads))
    monkeypatch.setattr(format_native, "MAX_JSON", 2 * part_bytes - 1)
    with pytest.raises(HTTPException, match="scene JSON byte limit") as error:
        format_native._solidworks_assembly_scene(snapshot, "assy.sldasm", b"a", 3)
    assert error.value.status_code == 413
    assert decoded == [part_scene]

    monkeypatch.setattr(format_native, "MAX_JSON", 2 * part_bytes)
    merged = format_native._solidworks_assembly_scene(snapshot, "assy.sldasm", b"a", 3)
    assert merged["geometry"]["indices"] == [0, 1, 2, 3, 4, 5]
