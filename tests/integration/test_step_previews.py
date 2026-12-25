"""Tests for STEP preview colors, part names, caching and wire formats."""

from __future__ import annotations

from pathlib import Path

import numpy as np
import pytest
from fastapi.testclient import TestClient
from preview_payload import read_preview, rgb_set
from talos_ci import TalosRepository, cad_tools
from talos_ci.cad_preview import cache_name, material_rgb, preview_file, source_parts
from talos_ci.cad_tools import ensure_step_cache, make_step_box_bytes
from talos_ci.server import ServerSettings, create_app

trimesh = pytest.importorskip("trimesh")
pytest.importorskip("cascadio")

WRITE = {"X-Talos-Request": "1"}
RED = (221, 82, 40)
BLUE = (59, 97, 180)


def _style(first: int, rgb: tuple[int, int, int], target: str) -> list[str]:
    red, green, blue = (f"{channel / 255:.6f}" for channel in rgb)
    return [
        f"#{first}=COLOUR_RGB('',{red},{green},{blue});",
        f"#{first + 1}=FILL_AREA_STYLE_COLOUR('',#{first});",
        f"#{first + 2}=FILL_AREA_STYLE('',(#{first + 1}));",
        f"#{first + 3}=SURFACE_STYLE_FILL_AREA(#{first + 2});",
        f"#{first + 4}=SURFACE_SIDE_STYLE('',(#{first + 3}));",
        f"#{first + 5}=SURFACE_STYLE_USAGE(.BOTH.,#{first + 4});",
        f"#{first + 6}=PRESENTATION_STYLE_ASSIGNMENT((#{first + 5}));",
        f"#{first + 7}=STYLED_ITEM('',(#{first + 6}),{target});",
    ]


def _colored_box() -> bytes:
    text = make_step_box_bytes("Bracket", 0.0, 0.0, 0.0, 30.0, 20.0, 10.0).decode()
    lines = text.splitlines()
    solid = next(line.split("=")[0] for line in lines if "=MANIFOLD_SOLID_BREP(" in line)
    face = next(line.split("=")[0] for line in lines if "=ADVANCED_FACE(" in line)
    styles = [*_style(9000, RED, solid), *_style(9100, BLUE, face)]
    styles.append(
        "#9200=MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',(#9007,#9107),#14);"
    )
    end = len(lines) - 1 - lines[::-1].index("ENDSEC;")
    return ("\n".join([*lines[:end], *styles, *lines[end:]]) + "\n").encode()


def _painted_box(rgba: list[float], primitive: bool):
    box = trimesh.creation.box()
    box.metadata["from_gltf_primitive"] = primitive
    material = trimesh.visual.material.PBRMaterial(baseColorFactor=rgba)
    box.visual = trimesh.visual.texture.TextureVisuals(material=material)
    return box


def test_material_factors_convert_from_linear_to_srgb() -> None:
    assert material_rgb(_painted_box([1.0, 0.0, 0.0, 1.0], False)) == (255, 0, 0)
    middle = material_rgb(_painted_box([0.2140, 0.2140, 0.2140, 1.0], False))
    assert middle == pytest.approx((128, 128, 128), abs=2)
    assert material_rgb(trimesh.creation.box()) is None


def test_material_pieces_rejoin_their_source_part() -> None:
    scene = trimesh.Scene()
    scene.graph.update(frame_to="Bracket", frame_from=scene.graph.base_frame, matrix=np.eye(4))
    for name, color in (("Bracket_1", [1.0, 0, 0, 1.0]), ("Bracket_2", [0, 0, 1.0, 1.0])):
        scene.add_geometry(
            _painted_box(color, True), node_name=name, geom_name=name, parent_node_name="Bracket"
        )
    moved = trimesh.transformations.translation_matrix([10, 0, 0])
    scene.add_geometry(
        _painted_box([1.0, 0, 0, 1.0], False), node_name="Pin", geom_name="Pin", transform=moved
    )
    parts = {part.name: part for part in source_parts(scene, "model")}
    assert set(parts) == {"Bracket", "Pin"}
    assert len(parts["Bracket"].mesh.faces) == 24
    assert {tuple(row) for row in parts["Bracket"].colors.tolist()} == {(255, 0, 0), (0, 0, 255)}
    assert parts["Pin"].mesh.bounds[0][0] == pytest.approx(9.5)


def test_parts_are_selected_by_id_before_name(tmp_path: Path) -> None:
    manifest = {
        "preview_file": "preview.stl",
        "parts": [
            {"id": "a", "name": "b", "preview_file": "one"},
            {"id": "b", "name": "same", "preview_file": "two"},
            {"id": "c", "name": "same", "preview_file": "three"},
        ],
    }
    assert preview_file(tmp_path, manifest, None).name == "preview.stl"
    assert preview_file(tmp_path, manifest, "b").name == "two"
    for unknown in ("same", "missing"):
        with pytest.raises(LookupError):
            preview_file(tmp_path, manifest, unknown)


def test_cache_entries_follow_inputs_and_replace_damage(tmp_path: Path, monkeypatch) -> None:
    assert cache_name("h", "fine", tol_linear=1) != cache_name("h", "fine", tol_linear=2)
    repo = TalosRepository.init(tmp_path / "repo")
    (repo.root / "box.step").write_bytes(_colored_box())
    repo.add(["box.step"])
    snapshot = repo.commit("Add a box", author="Test <test@example.com>")

    built = []
    tessellate = cad_tools.tessellate_step_bytes

    def counted(*args, **kwargs):
        built.append(kwargs["quality"])
        return tessellate(*args, **kwargs)

    monkeypatch.setattr(cad_tools, "tessellate_step_bytes", counted)
    entry, manifest = ensure_step_cache(repo, snapshot, "box.step")
    assert ensure_step_cache(repo, snapshot, "box.step") == (entry, manifest)
    assert built == ["standard"]
    assert ensure_step_cache(repo, snapshot, "box.step", quality="fine")[0] != entry

    (entry / manifest["preview_file"]).unlink()
    assert ensure_step_cache(repo, snapshot, "box.step") == (entry, manifest)
    (entry / "manifest.json").write_text("{", encoding="utf-8")
    assert ensure_step_cache(repo, snapshot, "box.step") == (entry, manifest)
    assert built == ["standard", "fine", "standard", "standard"]
    for filename in (manifest["preview_file"], "combined.preview.rgb", "combined.stl"):
        member = entry / filename
        original = member.read_bytes()
        member.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
        assert ensure_step_cache(repo, snapshot, "box.step") == (entry, manifest)
        assert member.read_bytes() == original
    assert built[-3:] == ["standard"] * 3
    assert not list(entry.parent.glob(".build-*"))


def test_step_colors_and_names_reach_both_formats(tmp_path: Path) -> None:
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    plain = make_step_box_bytes("Plain", 0.0, 0.0, 0.0, 30.0, 20.0, 10.0)
    with TestClient(app, base_url="https://talos.test") as client:
        assert client.post("/api/projects", json={"name": "cad"}, headers=WRITE).status_code == 201
        uploaded = client.post(
            "/api/repos/cad/uploads",
            data={
                "branch": "main",
                "message": "Add CAD",
                "paths[]": ["bracket.step", "plain.step"],
            },
            files=[
                ("files[]", ("bracket.step", _colored_box(), "model/step")),
                ("files[]", ("plain.step", plain, "model/step")),
            ],
            headers=WRITE,
        )
        assert uploaded.status_code == 201, uploaded.text

        def get(**params):
            return client.get("/api/repos/cad/mesh/preview", params={"rev": "main", **params})

        packed = get(path="bracket.step", format="binary", original=True)
        assert packed.status_code == 200, packed.text
        preview = read_preview(packed.content)
        assert preview["preview_triangle_count"] == 12
        assert preview["bbox_max"] == pytest.approx([30.0, 20.0, 10.0], abs=1e-3)
        assert preview["has_vertex_colors"] is True
        assert rgb_set(preview["vertex_colors"]) == {RED, BLUE}
        assert rgb_set(get(path="bracket.step").json()["vertex_colors"]) == {RED, BLUE}

        analysis = client.get(
            "/api/repos/cad/models/analysis", params={"rev": "main", "path": "bracket.step"}
        ).json()
        assert [part["name"] for part in analysis["parts"]] == ["Bracket"]
        assert analysis["parts"][0]["watertight"] is True
        part = get(path="bracket.step", part="Bracket", format="binary")
        assert read_preview(part.content)["preview_triangle_count"] == 12
        assert rgb_set(read_preview(part.content)["vertex_colors"]) == {RED, BLUE}
        assert get(path="bracket.step", part="Missing", format="binary").status_code == 404

        uncolored = read_preview(get(path="plain.step", format="binary").content)
        assert uncolored["has_vertex_colors"] is False
        assert "vertex_colors" not in get(path="plain.step").json()
