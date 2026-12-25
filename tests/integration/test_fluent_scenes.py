"""Exercise Fluent scene alignment, units, masks and guarded HDF5 reads."""

import io
import weakref

import pytest
from talos_ci.server import format_fluent
from talos_ci.server.format_fluent import fluent_scene
from talos_ci.server.format_hdf5 import _disable_plugins
from talos_ci.server.format_scene import SceneError, validate_scene
from test_format_scenes import _attach, _commit, _scene
from test_format_scenes import project as project  # noqa: PLC0414

h5py = pytest.importorskip("h5py")
np = pytest.importorskip("numpy")


def _settings(root, *, results=False, mesh_only=False):
    settings = root.create_group("settings")
    settings["Version"] = np.array([b"20.2"])
    settings["Solver"] = np.array([b"ANSYS_FLUENT_MESHING" if mesh_only else b"ANSYS_FLUENT"])
    if not results and not mesh_only:
        settings["Rampant Variables"] = np.array([b"inert"])


def _ids(member, start, stop):
    member.attrs["minId"] = [start]
    member.attrs["maxId"] = [stop]


def _zones(entity, ids, ranges, dimension, *, kinds=None):
    zone = entity.create_group("zoneTopology")
    zone["id"] = ids
    zone["dimension"] = [dimension] * len(ids)
    zone["minId"], zone["maxId"] = zip(*ranges)
    zone["name"] = np.array([";".join(f"zone-{i}" for i in ids).encode()])
    if kinds is not None:
        zone["zoneType"] = kinds


def _case(
    dimension=2, *, custom_filter=False, bad_storage=None, bad_node=False, mesh_only=False,
    owner_ids=None, unit=None, reverse_edges=False,
):
    stream = io.BytesIO()
    with h5py.File(stream, "w") as root:
        _settings(root, mesh_only=mesh_only)
        mesh = root.create_group("meshes/1")
        mesh.attrs["dimension"] = [dimension]
        if unit is not None:
            mesh.attrs["units"] = np.bytes_(unit)
        xy = [[0.0, 0], [1, 0], [1, 1], [0, 1]]
        points = xy if dimension == 2 else [p + [0.0] for p in xy]
        coords = mesh.create_dataset("nodes/coords/1", data=points, compression="gzip")
        _ids(coords, 1, 4)
        faces = mesh.create_group("faces")
        cells = mesh.create_group("cells")
        _zones(cells, [9, 10], [(1, 1), (2, 2)], dimension)
        if dimension == 2:
            face_rows = [[1, 2], [2, 3], [3, 4], [4, 1], [1, 3]]
            if reverse_edges:
                face_rows = [edge[::-1] for edge in face_rows]
            _zones(faces, [4, 7], [(1, 4), (5, 5)], dimension, kinds=[3, 2])
            _ids(faces.create_dataset("c0/1", data=[1, 1, 2, 2, 1]), 1, 5)
            _ids(faces.create_dataset("c1/1", data=[2]), 5, 5)
        else:
            face_rows = [[1, 2, 3, 4], [1, 2, 4]]
            _zones(faces, [4, 7], [(1, 1), (2, 2)], dimension, kinds=[3, 2])
            if owner_ids is not None:
                _ids(faces.create_dataset("c0/1", data=owner_ids), 1, 2)
        if bad_node:
            face_rows[0][0] = 0
        face_nodes = faces.create_group("nodes/1")
        _ids(face_nodes, 1, len(face_rows))
        face_nodes["nnodes"] = [len(face) for face in face_rows]
        face_nodes["nodes"] = [node for face in face_rows for node in face]
        if custom_filter:
            _disable_plugins(h5py)
            root.create_dataset("unused", shape=(1,), dtype="u1", chunks=(1,),
                                compression=32001, allow_unknown_filter=True)
        if bad_storage == "external-link":
            root["unused"] = h5py.ExternalLink("missing.h5", "/data")
        if bad_storage == "soft-link":
            root["unused"] = h5py.SoftLink("/meshes")
        if bad_storage == "external-storage":
            root.create_dataset("unused", shape=(1,), dtype="u1",
                                external=[("missing.bin", 0, 1)])
        if bad_storage == "virtual":
            layout = h5py.VirtualLayout(shape=(1,), dtype="u1")
            layout[:] = h5py.VirtualSource("missing.h5", "data", shape=(1,))
            root.create_virtual_dataset("unused", layout)
    return stream.getvalue()


@pytest.mark.parametrize("reverse", [True, False])
def test_planar_cells_face_positive_z_for_either_edge_order(reverse):
    scene = fluent_scene(_case(reverse_edges=reverse), ".cas.h5")
    assert scene["units"] is None
    geometry = scene["geometry"]
    points = np.array(geometry["positions"]).reshape(-1, 3)
    triangles = points[np.array(geometry["indices"]).reshape(-1, 3)]
    normals = np.cross(triangles[:, 1] - triangles[:, 0], triangles[:, 2] - triangles[:, 0])
    assert np.all(normals[:, 2] > 0)


def test_declared_length_unit_does_not_rescale_mesh_coordinates():
    inches = fluent_scene(_case(3, mesh_only=True, unit=b"in"), ".msh.h5")
    metric = fluent_scene(_case(3, mesh_only=True, unit=b"mm"), ".msh.h5")
    assert inches["units"] == "in"
    assert metric["units"] == "mm"
    assert inches["geometry"] == metric["geometry"]


def _data(
    *, include_cells=True, frames=None, bad_mesh=None, bad_topology=None, bad_range_frame=None,
):
    stream = io.BytesIO()
    if frames is None:
        frames = {1: ((733.0,), (300.125,))}
    with h5py.File(stream, "w") as root:
        _settings(root, results=True)
        for number, (face_values, cell_values) in frames.items():
            frame = root.create_group(f"results/{number}")
            frame.attrs["meshId"] = 2 if number == bad_mesh else 1
            phase = frame.create_group("phase-1")
            phase.attrs["phaseId"] = 1
            if include_cells:
                _ids(phase.create_dataset("cells/SV_T/1", data=cell_values), 1, len(cell_values))
            start = 5 if number == bad_range_frame else 1
            _ids(phase.create_dataset("faces/SV_T/1", data=face_values),
                 start, start + len(face_values) - 1)
            if number == bad_topology:
                phase.create_group("faces/zoneTopology")
    return stream.getvalue()


@pytest.mark.parametrize("dimension,entity,value,expected", [
    (2, "cells", 300.125, [300.125, None]),
    (3, "boundary faces", 733.0, [733.0, 733.0]),
])
def test_fluent_temperature_preserves_source_association(dimension, entity, value, expected):
    scene = fluent_scene(_data(), ".dat.h5", ("model.cas.h5", _case(dimension)))
    validate_scene(scene)
    assert len(scene["geometry"]["indices"]) == 6
    field = scene["fields"][0]
    assert field == {
        "name": "Temperature", "unit": "K", "association": "face",
        "values": expected, "frame": "1", "component": f"phase-1 · {entity}",
    }
    assert field["values"][0] == value
    assert scene["objects"][0]["properties"]["Case path"] == "model.cas.h5"
    if dimension == 2:
        assert scene["objects"][2]["name"] == "zone-4"
        assert scene["objects"][2]["triangle_count"] == 0
        assert any("masked" in warning for warning in scene["warnings"])
    else:
        assert [obj["properties"]["Zone ID"] for obj in scene["objects"]] == [4]


def test_fluent_mesh_role_and_case_connectivity_are_checked():
    assert fluent_scene(_case(3, mesh_only=True), ".msh.h5")["geometry"]["indices"]
    with pytest.raises(SceneError, match="roles"):
        fluent_scene(_case(3, mesh_only=True), ".cas.h5")
    with pytest.raises(SceneError, match="connectivity"):
        fluent_scene(_case(bad_node=True), ".cas.h5")
    with pytest.raises(SceneError, match="range"):
        fluent_scene(_data(bad_range_frame=1), ".dat.h5", ("model.cas.h5", _case(3)))
    with pytest.raises(SceneError, match="cells field"):
        fluent_scene(_data(include_cells=False), ".dat.h5", ("model.cas.h5", _case(2)))


@pytest.mark.parametrize("bad_storage", ["external-link", "soft-link", "external-storage", "virtual"])
def test_fluent_does_not_follow_links_or_external_storage(bad_storage):
    with pytest.raises(SceneError, match="external|links"):
        fluent_scene(_case(bad_storage=bad_storage), ".cas.h5")


def test_fluent_rejects_nonbuiltin_filter():
    with pytest.raises(SceneError, match="Unsupported HDF5 filter"):
        fluent_scene(_case(custom_filter=True), ".cas.h5")


def test_fluent_endpoint_requires_explicit_verified_case_in_same_snapshot(project):
    repo, client = project
    data = _data(frames={1: ((733.0,), (300.125,)), 2: ((744.0,), (310.25,))})
    _commit(repo, {"model.cas.h5": _case(), "model.dat.h5": data})
    assert _scene(client, "model.cas.h5").status_code == 200
    response = _scene(client, "model.dat.h5")
    assert response.status_code == 422 and ".talos-case.json" in response.json()["detail"]
    pinned = _attach(repo, "model.dat.h5", "model.cas.h5", "case")
    response = _scene(client, "model.dat.h5")
    assert response.status_code == 200, response.text
    fields = response.json()["fields"]
    assert [(field["frame"], field["values"]) for field in fields] == [
        ("1", [300.125, None]), ("2", [310.25, None]),
    ]
    _commit(repo, {"model.cas.h5": _case(bad_node=True)})
    stale = _scene(client, "model.dat.h5")
    assert stale.status_code == 422 and "hash" in stale.json()["detail"]
    assert _scene(client, "model.dat.h5", rev=pinned).status_code == 200


def test_fluent_frames_preserve_boundary_face_and_owner_cell_values():
    frames = {10: ((744.0,), (20.0, 500.0)), 2: ((733.0,), (10.0, 400.0))}
    scene = fluent_scene(_data(frames=frames), ".dat.h5",
                         ("model.cas.h5", _case(3, owner_ids=[2, 1])))
    validate_scene(scene)
    assert [(f["frame"], f["component"], f["values"]) for f in scene["fields"]] == [
        ("2", "phase-1 · boundary faces", [733.0, 733.0]),
        ("2", "phase-1 · owner cells", [400.0, 400.0]),
        ("10", "phase-1 · boundary faces", [744.0, 744.0]),
        ("10", "phase-1 · owner cells", [500.0, 500.0]),
    ]


@pytest.mark.parametrize(("budget", "limit"), [("MAX_FIELDS", 2), ("MAX_FIELD_VALUES", 4)])
def test_fluent_field_budgets_prefer_one_channel_per_frame(monkeypatch, budget, limit):
    monkeypatch.setattr(format_fluent, budget, limit)
    frames = {1: ((733.0,), (10.0, 400.0)), 2: ((744.0,), (20.0, 500.0))}
    scene = fluent_scene(_data(frames=frames), ".dat.h5",
                         ("model.cas.h5", _case(3, owner_ids=[2, 1])))
    assert [(f["frame"], f["values"]) for f in scene["fields"]] == [
        ("1", [733.0, 733.0]), ("2", [744.0, 744.0]),
    ]
    assert any("field budget" in warning for warning in scene["warnings"])


def _channel_data(channels):
    stream = io.BytesIO()
    with h5py.File(stream, "w") as root:
        _settings(root, results=True)
        for (number, phase, entity, key), values in channels.items():
            frame = root.require_group(f"results/{number}")
            frame.attrs["meshId"] = 1
            group = frame.require_group(f"phase-{phase}")
            group.attrs["phaseId"] = phase
            _ids(group.create_dataset(f"{entity}/{key}/1", data=values), 1, len(values))
    return stream.getvalue()


def _channel_scene(channels):
    scene = fluent_scene(_channel_data(channels), ".dat.h5",
                         ("model.cas.h5", _case(3, owner_ids=[2, 1])))
    validate_scene(scene)
    return scene


def test_fluent_exposes_every_phase_and_scalar_within_the_budget():
    scene = _channel_scene({
        (1, 1, "faces", "SV_T"): (300.0,), (1, 1, "faces", "SV_P"): (101.0,),
        (1, 1, "cells", "SV_P"): (5.0, 6.0), (1, 2, "faces", "SV_T"): (400.0,),
        (1, 2, "faces", "SV_P"): (np.nan,),
    })
    assert [(f["name"], f["unit"], f["component"], f["values"][0]) for f in scene["fields"]] == [
        ("Temperature", "K", "phase-1 · boundary faces", 300.0),
        ("Static pressure", "Pa", "phase-1 · owner cells", 6.0),
        ("Static pressure", "Pa", "phase-1 · boundary faces", 101.0),
        ("Temperature", "K", "phase-2 · boundary faces", 400.0),
    ]
    assert not any("field budget" in warning for warning in scene["warnings"])


def test_fluent_velocity_exposes_only_stored_components_on_faces_and_owner_cells():
    scene = _channel_scene({
        (1, 1, "faces", "SV_U"): (-2.5,), (1, 1, "faces", "SV_W"): (0.0,),
        (1, 1, "cells", "SV_V"): (1.5, -4.0), (1, 1, "cells", "SV_P"): (5.0, 6.0),
    })
    assert [(f["name"], f["unit"], f["component"], f["values"]) for f in scene["fields"]] == [
        ("Velocity U", "m/s", "phase-1 · boundary faces", [-2.5, -2.5]),
        ("Static pressure", "Pa", "phase-1 · owner cells", [6.0, 6.0]),
        ("Velocity W", "m/s", "phase-1 · boundary faces", [0.0, 0.0]),
        ("Velocity V", "m/s", "phase-1 · owner cells", [-4.0, -4.0]),
    ]


@pytest.mark.parametrize("limit", [3, 5, 6, 7])
def test_fluent_budget_covers_frames_then_associations_then_scalars(monkeypatch, limit):
    monkeypatch.setattr(format_fluent, "MAX_FIELDS", limit)
    channels = {(3, 1, "cells", "SV_P"): (1.0, 2.0)}
    for frame in (1, 2):
        channels[frame, 1, "faces", "SV_T"] = (300.0,)
        channels[frame, 1, "faces", "SV_P"] = (101.0,)
        channels[frame, 2, "cells", "SV_T"] = (10.0, 20.0)
    scene = _channel_scene(channels)
    priority = [
        ("1", 0, "Temperature", "phase-1 · boundary faces"),
        ("2", 0, "Temperature", "phase-1 · boundary faces"),
        ("3", 0, "Static pressure", "phase-1 · owner cells"),
        ("1", 1, "Temperature", "phase-2 · owner cells"),
        ("2", 1, "Temperature", "phase-2 · owner cells"),
        ("1", 2, "Static pressure", "phase-1 · boundary faces"),
        ("2", 2, "Static pressure", "phase-1 · boundary faces"),
    ]
    assert [(f["frame"], f["name"], f["component"]) for f in scene["fields"]] == [
        (frame, name, component) for frame, _, name, component in sorted(priority[:limit])
    ]
    assert any("field budget" in warning for warning in scene["warnings"]) == (limit < 7)


def test_fluent_drops_extra_channels_that_would_exceed_the_json_limit(monkeypatch):
    monkeypatch.setattr(format_fluent, "MAX_JSON", 0)
    scene = _channel_scene({
        (1, 1, "faces", "SV_T"): (300.0,), (1, 1, "faces", "SV_P"): (101.0,),
    })
    assert [field["name"] for field in scene["fields"]] == ["Temperature"]
    assert any("field budget" in warning for warning in scene["warnings"])


@pytest.mark.parametrize("bad_key", ["SV_P", "SV_W"])
def test_fluent_phase_scan_bounds_live_samples_and_validates_every_phase(monkeypatch, bad_key):
    monkeypatch.setattr(format_fluent, "MAX_FIELDS", 2)
    display_samples = format_fluent._display_samples
    live, peak, total = set(), 0, 0

    def tracked(*args):
        nonlocal peak, total
        display = display_samples(*args)
        total += 1
        live.add(total)
        weakref.finalize(display[0], live.discard, total)
        peak = max(peak, len(live))
        return display

    monkeypatch.setattr(format_fluent, "_display_samples", tracked)
    channels = {
        (frame, phase, entity, key): (1.0,) if entity == "faces" else (1.0, 2.0)
        for frame in (1, 2) for phase in range(1, 33)
        for entity in ("faces", "cells") for key in ("SV_T", "SV_P")
    }
    assert len(_channel_scene(channels)["fields"]) == 2
    assert total == 256
    assert peak <= 6
    channels[2, 32, "cells", bad_key] = (1.0, 2.0, 3.0)
    with pytest.raises(SceneError, match="Invalid Fluent dataset"):
        _channel_scene(channels)


@pytest.mark.parametrize("damage", ["mesh", "topology", "id", "owner"])
def test_fluent_verifies_present_topology_even_after_field_budget(monkeypatch, damage):
    monkeypatch.setattr(format_fluent, "MAX_FIELDS", 1)
    frames = {1: ((733.0,), (300.125,)), 2: ((744.0,), (310.25,))}
    cases = _case(3, owner_ids=[3, 1] if damage == "owner" else [2, 1])
    data = _data(
        frames=frames, bad_mesh=2 if damage == "mesh" else None,
        bad_topology=2 if damage == "topology" else None,
        bad_range_frame=2 if damage == "id" else None,
    )
    with pytest.raises(SceneError, match="different mesh|topology|ID range|invalid cell ID"):
        fluent_scene(data, ".dat.h5", ("model.cas.h5", cases))
