"""Read known Fluent CFF fields with an explicitly bound case mesh."""

import json
import re
from dataclasses import dataclass
from operator import itemgetter

from talos_ci.server.format_fluent_mesh import (
    FluentGeometry,
    _bounds,
    _require_coverage,
    geometry,
)
from talos_ci.server.format_hdf5 import FluentFile, open_fluent
from talos_ci.server.format_scene import MAX_FIELD_VALUES, MAX_FIELDS, MAX_JSON, SceneError

RESPONSE_RESERVE = 64 << 10
FIELDS = (
    ("SV_T", "Temperature", "K"),
    ("SV_P", "Static pressure", "Pa"),
    ("SV_U", "Velocity U", "m/s"),
    ("SV_V", "Velocity V", "m/s"),
    ("SV_W", "Velocity W", "m/s"),
)


FRAME = re.compile(r"0|[1-9][0-9]{0,8}")
PHASE = re.compile(r"phase-([1-9][0-9]{0,3})")


@dataclass(frozen=True)
class FieldLocation:
    entity: str
    label: str
    largest_id: int
    display_ids: list[int] | None


def _display_samples(file: FluentFile, field, location: FieldLocation):
    values = (
        file.np.full(location.largest_id + 1, file.np.nan, dtype="float64")
        if location.display_ids is not None else None
    )
    if "nSections" in field.attrs and file.integer(field, "nSections") != len(field):
        raise SceneError("Fluent result section count disagrees with its datasets.")
    ranges = []
    for section in file.sections(field):
        samples = file.array(field, section, "f", rank=1, count=location.largest_id)
        start, end = _bounds(file, field[section], len(samples), location.largest_id)
        ranges.append((start, end))
        if values is not None:
            values[start:end + 1] = samples
    _require_coverage(ranges, full=False)
    if values is None:
        return None
    selected = values[location.display_ids]
    mask = file.np.isfinite(selected) & (file.np.abs(selected) <= 3.4e38)
    return (selected, mask) if mask.any() else None


def _json_size(value) -> int:
    return len(json.dumps(value, separators=(",", ":")))


def _frame_fields(
    file: FluentFile, frame, frame_key: str, locations: list[FieldLocation], capacity: int,
):
    if "meshId" in frame.attrs and file.integer(frame, "meshId") != 1:
        raise SceneError("Fluent result frame references a different mesh ID.")
    if not 0 < len(frame) <= 32 or any(not PHASE.fullmatch(name) for name in frame):
        raise SceneError("Fluent result frame has unsupported phase or topology records.")
    retained, counts = [], [0] * len(locations)
    for phase_key in sorted(frame, key=lambda name: int(name[6:])):
        phase = file.group(frame, phase_key)
        if "phaseId" in phase.attrs and file.integer(phase, "phaseId") != int(phase_key[6:]):
            raise SceneError("Fluent result phase ID disagrees with its group.")
        if set(phase) - {"faces", "cells"}:
            raise SceneError("Fluent result phase has unsupported association records.")
        for priority, location in enumerate(locations):
            if location.entity not in phase:
                continue
            group = file.group(phase, location.entity)
            if {"nodes", "zoneTopology", "meshes", "mesh", "c0", "c1"} & group.keys():
                raise SceneError("Fluent result fields cannot replace the linked case topology.")
            for key, name, unit in FIELDS:
                if key not in group:
                    continue
                field = file.group(group, key)
                display = _display_samples(file, field, location)
                if display is None:
                    continue
                retained.append((
                    (counts[priority], priority),
                    {
                        "name": name, "unit": unit, "association": "face", "frame": frame_key,
                        "component": f"{phase_key} · {location.label}",
                    }, *display,
                ))
                counts[priority] += 1
                retained.sort(key=itemgetter(0))
                del retained[capacity:]
    fields = []
    for position, ((ordinal, _), field, values, mask) in enumerate(retained):
        coverage = min(position, 1) if ordinal == 0 else 2
        fields.append(((coverage, position, int(frame_key)), field, values, mask))
    return fields, sum(counts)


def _result_fields(
    file: FluentFile, mesh: FluentGeometry, json_budget: int,
) -> tuple[list[dict], list[str]]:
    results = file.group(file.root, "results")
    frame_keys = [name for name in results if name != "residuals"]
    if not 0 < len(frame_keys) <= 64 or any(not FRAME.fullmatch(name) for name in frame_keys):
        raise SceneError("Fluent result frame ID or count is unsupported.")
    planar = mesh.dimension == 2
    faces = FieldLocation(
        "faces", "boundary faces", mesh.face_zones[-1].end, None if planar else mesh.source_ids,
    )
    cells = FieldLocation(
        "cells", "cells" if planar else "owner cells", mesh.cell_zones[-1].end,
        mesh.source_ids if planar else mesh.owner_ids,
    )
    locations = [cells, faces] if planar else [faces, cells]
    capacity = min(MAX_FIELDS, MAX_FIELD_VALUES // len(mesh.source_ids))
    selected = []
    channel_count = matched_frames = 0
    for frame_key in sorted(frame_keys, key=int):
        frame = file.group(results, frame_key)
        fields, count = _frame_fields(file, frame, frame_key, locations, capacity)
        channel_count += count
        matched_frames += count > 0
        selected.extend(fields)
        fields.clear()
        selected.sort(key=itemgetter(0))
        del selected[capacity:]
    if not channel_count:
        association = "cells" if planar else "boundary faces or owner cells"
        raise SceneError(f"No supported Fluent {association} field matches the linked case geometry.")
    payload = []
    for (_, position, frame_number), field, values, mask in selected:
        record = {
            **field,
            "values": [float(value) if valid else None for value, valid in zip(values, mask)],
        }
        json_budget -= _json_size(record) + 1
        if payload and json_budget < 0:
            break
        payload.append(((frame_number, position), record))
    payload.sort(key=itemgetter(0))
    notes = []
    if matched_frames < len(frame_keys):
        notes.append("Some result frames contain no supported values for the visible geometry.")
    if channel_count > len(payload):
        notes.append("Additional result channels were omitted by the scene field budget.")
    return [record for _, record in payload], notes


def fluent_scene(data: bytes, suffix: str, case: tuple[str, bytes] | None = None) -> dict:
    source, mesh_only = data, suffix == ".msh.h5"
    if case is not None:
        case_path, source = case
        mesh_only = case_path.lower().endswith(".msh.h5")
    with open_fluent(source) as mesh_file:
        version = mesh_file.marker(results=False, mesh_only=mesh_only)
        mesh = geometry(mesh_file)

    notes = []
    if mesh.dimension == 2:
        notes.append("Planar cell interiors are triangulated. Boundary edges are listed as metadata.")
        for zone in mesh.face_zones:
            if zone.kind != 2:
                mesh.objects.append({
                    "id": f"face-zone-{zone.id}", "name": zone.name,
                    "first_triangle": 0, "triangle_count": 0,
                    "properties": {
                        "Zone ID": zone.id, "Source entity": "Face", "Zone type": zone.kind,
                        "First source ID": zone.start, "Last source ID": zone.end,
                    },
                })
    else:
        notes.append("Boundary surface only. Interior faces, refinement parents and volume cells are omitted.")
    for obj in mesh.objects:
        obj["properties"]["Fluent version"] = version
    result = {
        "provenance": "fluent-cff-mesh",
        "units": mesh.units,
        "warnings": notes,
        "objects": mesh.objects,
        "geometry": {"positions": mesh.positions, "indices": mesh.indices},
    }
    if case is not None:
        if suffix != ".dat.h5":
            raise SceneError("A Fluent case link is only supported for results.")
        result["provenance"] = "fluent-cff-case-bound-results"
        for obj in mesh.objects:
            obj["properties"]["Case path"] = case[0]
        with open_fluent(data) as results:
            if version != results.marker(results=True):
                raise SceneError("Fluent case and data declare different solver versions.")
            json_budget = MAX_JSON - RESPONSE_RESERVE - _json_size(result)
            fields, field_notes = _result_fields(results, mesh, json_budget)
        result["fields"] = fields
        notes.append(
            "Cell samples are copied to each display triangle of their source cell; "
            "Fluent boundary-face fields are not applied to cell interiors."
            if mesh.dimension == 2 else
            "Boundary-face values are copied from the source face. Owner-cell values use that "
            "face's verified c0 cell ID, without interpolation."
        )
        if mesh.dimension == 3 and mesh.owner_ids is None:
            notes.append("No face owner IDs are stored, so owner-cell values are unavailable.")
        notes.extend(field_notes)
        if any(None in field["values"] for field in fields):
            notes.append("Missing or non-finite source values are masked.")
    return result
