"""Read Fluent CFF connectivity and build indexed boundary or planar cell geometry."""

from bisect import bisect_right
from dataclasses import dataclass
from math import isfinite

from talos_ci.server.format_scene import MAX_TRIANGLES, MAX_VERTICES, SceneError

MAX_ZONES = 1024
MAX_SOURCE_FACES = 1_000_000
MAX_CELL_EDGES = 32
MAX_FACE_NODES = 32


@dataclass(frozen=True)
class Zone:
    id: int
    start: int
    end: int
    kind: int
    name: str


def _require_coverage(ranges: list[tuple[int, int]], *, full: bool = True) -> int:
    end = 0
    for start, stop in sorted(ranges):
        if start <= end or stop < start or (full and start != end + 1):
            raise SceneError("Fluent ID ranges overlap or have invalid bounds.")
        end = stop
    return end


def _zones(file, entity, dimension: int, *, faces: bool) -> list[Zone]:
    topology = file.group(entity, "zoneTopology")
    fields = ["id", "minId", "maxId", "dimension"] + (["zoneType"] if faces else [])
    arrays = [file.array(topology, key, "iu", rank=1, count=MAX_ZONES) for key in fields]
    rows = list(zip(*[array.tolist() for array in arrays], strict=True))
    names = [""] * len(rows)
    if "name" in topology:
        raw = file.array(topology, "name", "S", rank=1, count=MAX_ZONES).tolist()
        names = (raw[0].rstrip(b";").split(b";") if len(raw) == 1 else raw)
        names = [str(name.decode("utf-8", "replace")).strip()[:240] for name in names]
    if len(names) != len(rows) or len({row[0] for row in rows}) != len(rows):
        raise SceneError("Fluent zone names or IDs do not match the topology.")
    zones = []
    for (identifier, start, end, dim, *kind), name in zip(rows, names):
        if (
            not 0 < identifier <= 2**31 - 1 or dim != dimension
            or (faces and not 0 < kind[0] <= 255)
        ):
            raise SceneError("Fluent zone ID, type or dimensionality is invalid.")
        zones.append(Zone(identifier, start, end, kind[0] if faces else 0,
                          name or f"{'Face' if faces else 'Cell'} zone {identifier}"))
    zones.sort(key=lambda zone: zone.start)
    if _require_coverage([(zone.start, zone.end) for zone in zones]) > MAX_SOURCE_FACES:
        raise SceneError("Fluent zones exceed the supported ID range.")
    return zones


def _bounds(file, obj, count: int, limit: int) -> tuple[int, int]:
    start, end = file.integer(obj, "minId"), file.integer(obj, "maxId")
    if end > limit or end - start + 1 != count:
        raise SceneError("Fluent section size does not match its ID range.")
    return start, end


def _coords(file, mesh, dimension: int):
    group = file.group(file.group(mesh, "nodes"), "coords")
    sections = []
    for name in file.sections(group):
        points = file.array(group, name, "f", rank=2, count=MAX_VERTICES * dimension)
        if (
            points.shape[1] != dimension or not file.np.isfinite(points).all()
            or (file.np.abs(points) > 3.4e38).any()
        ):
            raise SceneError("Fluent coordinates are invalid.")
        start, end = _bounds(file, group[name], len(points), MAX_VERTICES)
        sections.append((start, end, points))
    total = _require_coverage([(start, end) for start, end, _ in sections])
    coords = file.np.zeros((total + 1, 3), dtype="float64")
    for start, end, points in sections:
        coords[start:end + 1, :dimension] = points
    return coords


def _face_nodes(file, faces, dimension: int, node_count: int, zones: list[Zone]):
    face_count = zones[-1].end
    group = file.group(faces, "nodes")
    sections = []
    min_nodes = 2 if dimension == 2 else 3
    max_nodes = 2 if dimension == 2 else MAX_FACE_NODES
    for name in file.sections(group):
        segment = file.group(group, name)
        counts = file.array(segment, "nnodes", "iu", rank=1, count=face_count)
        nodes = file.array(segment, "nodes", "iu", rank=1, count=4_000_000)
        start, end = _bounds(file, segment, len(counts), face_count)
        if (
            ((counts < min_nodes) & ((counts != 0) | (dimension == 2))).any()
            or (counts > max_nodes).any()
            or int(counts.sum(dtype="uint64")) != len(nodes)
            or (nodes < 1).any() or (nodes > node_count).any()
        ):
            raise SceneError("Fluent face connectivity is invalid.")
        if dimension == 3 and (counts == 0).any():
            for zone in zones:
                first, last = max(zone.start, start), min(zone.end, end)
                if zone.kind != 2 and first <= last and (counts[first - start:last - start + 1] == 0).any():
                    raise SceneError("Only omitted Fluent interior faces may lack connectivity.")
        offsets = file.np.empty(len(counts) + 1, dtype="int64")
        offsets[0] = 0
        file.np.cumsum(counts, out=offsets[1:])
        sections.append((start, end, offsets, nodes))
    if _require_coverage([(start, end) for start, end, *_ in sections]) != face_count:
        raise SceneError("Fluent face connectivity does not cover the face zones.")
    sections.sort(key=lambda section: section[0])
    return sections


def _parent_faces(file, faces, zones: list[Zone]) -> None:
    parents = [(zone.start, zone.end) for zone in zones if zone.kind == 31]
    if not parents:
        return
    tree = file.group(faces, "tree")
    ranges = []
    for name in file.sections(tree):
        section = file.group(tree, name)
        face_count = zones[-1].end
        counts = file.array(section, "nkids", "iu", rank=1, count=face_count)
        ids = file.array(section, "kids", "iu", rank=1, count=4_000_000)
        start, end = _bounds(file, section, len(counts), face_count)
        if ((counts < 2).any() or (counts > MAX_FACE_NODES).any()
                or int(counts.sum(dtype="uint64")) != len(ids)
                or (ids < 1).any() or (ids > face_count).any()):
            raise SceneError("Fluent parent face tree is invalid.")
        ranges.append((start, end))
    if sorted(ranges) != parents:
        raise SceneError("Fluent parent face tree does not match the face zones.")


def _adjacency(file, faces, key: str, face_count: int, cell_count: int):
    group = file.group(faces, key)
    sections = []
    adjacency = file.np.zeros(face_count + 1, dtype="int32")
    for name in file.sections(group):
        values = file.array(group, name, "iu", rank=1, count=face_count)
        start, end = _bounds(file, group[name], len(values), face_count)
        minimum = 1 if key == "c0" else 0
        if (values < minimum).any() or (values > cell_count).any():
            raise SceneError("Fluent face ownership references an invalid cell ID.")
        sections.append((start, end))
        adjacency[start:end + 1] = values
    end = _require_coverage(sections, full=key == "c0")
    if key == "c0" and end != face_count:
        raise SceneError("Fluent face ownership does not cover all faces.")
    return adjacency


def _polygon(edges: list[tuple[int, int]]) -> list[int]:
    if not 3 <= len(edges) <= MAX_CELL_EDGES:
        raise SceneError("Unsupported Fluent cell polygon size.")
    neighbors = {}
    for a, b in edges:
        neighbors.setdefault(a, set()).add(b)
        neighbors.setdefault(b, set()).add(a)
    if len(neighbors) != len(edges) or any(len(group) != 2 for group in neighbors.values()):
        raise SceneError("Fluent cell edges do not form a simple closed polygon.")
    start = min(neighbors)
    order = [start, min(neighbors[start])]
    while len(order) < len(edges):
        next_node = next(iter(neighbors[order[-1]] - {order[-2]}))
        if next_node == start:
            raise SceneError("Fluent cell has disconnected edge loops.")
        order.append(next_node)
    return order


def _cross(a, b, c) -> float:
    return (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])


def _triangles(coords, nodes: list[int], dimension: int) -> list[int]:
    if len(nodes) != len(set(nodes)):
        raise SceneError("Fluent polygon contains repeated node IDs.")
    points = [coords[node].tolist() for node in nodes]
    origin = points[0]
    if dimension == 3:
        projections = [(1, 2), (2, 0), (0, 1)]
        projected = [[(p[a] - origin[a], p[b] - origin[b]) for p in points] for a, b in projections]
        plane = max(projected, key=lambda p: abs(sum(
            _cross(p[0], p[i], p[i + 1]) for i in range(1, len(p) - 1)
        )))
    else:
        plane = [(p[0] - origin[0], p[1] - origin[1]) for p in points]
    area = sum(_cross(plane[0], plane[i], plane[i + 1]) for i in range(1, len(plane) - 1))
    if not isfinite(area) or not area:
        raise SceneError("Fluent polygon has no projected area.")
    winding = 1 if area > 0 else -1
    remaining = list(range(len(nodes)))
    if dimension == 2 and winding < 0:
        remaining.reverse()
        winding = 1
    triangles = []
    while len(remaining) > 3:
        for j, current in enumerate(remaining):
            previous, following = remaining[j - 1], remaining[(j + 1) % len(remaining)]
            a, b, c = plane[previous], plane[current], plane[following]
            if winding * _cross(a, b, c) <= 0:
                continue
            if any(
                winding * _cross(a, b, plane[k]) >= 0
                and winding * _cross(b, c, plane[k]) >= 0
                and winding * _cross(c, a, plane[k]) >= 0
                for k in remaining if k not in (previous, current, following)
            ):
                continue
            triangles.extend((nodes[previous], nodes[current], nodes[following]))
            del remaining[j]
            break
        else:
            raise SceneError("Fluent polygon could not be triangulated.")
    if winding * _cross(*(plane[k] for k in remaining)) <= 0:
        raise SceneError("Fluent polygon has degenerate connectivity.")
    triangles.extend(nodes[k] for k in remaining)
    return triangles


@dataclass
class FluentGeometry:
    dimension: int
    units: str | None
    face_zones: list[Zone]
    cell_zones: list[Zone]
    positions: list[float]
    indices: list[int]
    objects: list[dict]
    source_ids: list[int]
    owner_ids: list[int] | None


def geometry(file) -> FluentGeometry:
    meshes = file.group(file.root, "meshes")
    if list(meshes) != ["1"]:
        raise SceneError("Fluent scene supports one mesh with ID 1.")
    mesh = file.group(meshes, "1")
    dimension = file.integer(mesh, "dimension")
    if dimension not in {2, 3}:
        raise SceneError("Fluent mesh dimension is unsupported.")
    faces = file.group(mesh, "faces")
    face_zones = _zones(file, faces, dimension, faces=True)
    cell_zones = _zones(file, file.group(mesh, "cells"), dimension, faces=False)
    face_count, cell_count = face_zones[-1].end, cell_zones[-1].end
    coords = _coords(file, mesh, dimension)
    sections = _face_nodes(file, faces, dimension, len(coords) - 1, face_zones)
    starts = [section[0] for section in sections]

    def nodes_for(face_id: int) -> list[int]:
        start, _, offsets, nodes = sections[bisect_right(starts, face_id) - 1]
        offset = face_id - start
        return nodes[offsets[offset]:offsets[offset + 1]].tolist()

    c0 = _adjacency(file, faces, "c0", face_count, cell_count) if "c0" in faces else None
    c1 = _adjacency(file, faces, "c1", face_count, cell_count) if "c1" in faces else None
    if dimension == 2:
        if cell_count > MAX_TRIANGLES:
            raise SceneError("Fluent planar cells exceed the triangle budget.")
        if c0 is None:
            raise SceneError("Fluent planar geometry requires face owner IDs.")
        if c1 is None:
            c1 = file.np.zeros_like(c0)
        if file.np.any(c0[1:] == c1[1:]):
            raise SceneError("Fluent planar face references the same cell on both sides.")
        for zone in face_zones:
            if zone.kind == 2 and not c1[zone.start:zone.end + 1].all():
                raise SceneError("Fluent interior faces lack a second adjacent cell.")
        edges = [[] for _ in range(cell_count + 1)]
        for face_id in range(1, face_count + 1):
            edge = tuple(nodes_for(face_id))
            edges[c0[face_id]].append(edge)
            if c1[face_id]:
                edges[c1[face_id]].append(edge)
        zones = cell_zones
    else:
        _parent_faces(file, faces, face_zones)
        zones = [zone for zone in face_zones if zone.kind not in {2, 31}]
    positions, indices, objects, ids = [], [], [], []
    vertex_ids = {}
    for zone in zones:
        start_triangle = len(ids)
        for identifier in range(zone.start, zone.end + 1):
            nodes = _polygon(edges[identifier]) if dimension == 2 else nodes_for(identifier)
            triangles = _triangles(coords, nodes, dimension)
            count = len(triangles) // 3
            if len(ids) + count > MAX_TRIANGLES:
                raise SceneError("Fluent surface exceeds the triangle budget.")
            ids.extend([identifier] * count)
            for node in triangles:
                if node not in vertex_ids:
                    vertex_ids[node] = len(vertex_ids)
                    positions.extend(coords[node].tolist())
                indices.append(vertex_ids[node])
        entity = "Cell" if dimension == 2 else "Face"
        objects.append({
            "id": f"{entity.lower()}-zone-{zone.id}", "name": zone.name,
            "first_triangle": start_triangle, "triangle_count": len(ids) - start_triangle,
            "properties": {
                "Zone ID": zone.id, "Source entity": entity, "Zone type": zone.kind if dimension == 3 else None,
                "First source ID": zone.start, "Last source ID": zone.end,
            },
        })
    if not ids:
        raise SceneError("Fluent mesh has no renderable zones.")
    owners = c0[ids].tolist() if dimension == 3 and c0 is not None else None
    return FluentGeometry(
        dimension, file.length_unit(mesh), face_zones, cell_zones, positions, indices, objects, ids, owners
    )
