"""Validate the bounded engineering scene wire representation."""

from itertools import pairwise
from math import isfinite

MAX_TRIANGLES = 200_000
MAX_VERTICES = 600_000
MAX_JSON = 16 << 20
MAX_OBJECTS = 4096
MAX_FIELDS = 16
MAX_FIELD_VALUES = MAX_VERTICES


class SceneError(ValueError):
    pass


def _number(value: object) -> bool:
    return type(value) in {int, float} and abs(value) <= 3.4e38 and isfinite(value)


def _text(value: object, limit: int = 512) -> bool:
    return isinstance(value, str) and 0 < len(value) <= limit


def _geometry(payload: dict) -> tuple[int, int]:
    if "geometry" not in payload:
        if "image_png" not in payload and "glb_path" not in payload:
            raise SceneError("Scene reader returned no viewable representation.")
        return 0, 0
    geometry = payload["geometry"]
    if not isinstance(geometry, dict):
        raise SceneError("Scene geometry is invalid.")
    positions, indices = geometry.get("positions"), geometry.get("indices")
    if (
        not isinstance(positions, list) or not isinstance(indices, list)
        or not 0 < len(positions) <= 3 * MAX_VERTICES or len(positions) % 3
        or not 0 < len(indices) <= 3 * MAX_TRIANGLES or len(indices) % 3
    ):
        raise SceneError("Scene geometry exceeds its bounds or is empty.")
    vertices, triangles = len(positions) // 3, len(indices) // 3
    if not all(_number(value) for value in positions) or not all(
        type(index) is int and 0 <= index < vertices for index in indices
    ):
        raise SceneError("Scene geometry contains invalid coordinates or indices.")
    if "vertex_colors" in geometry:
        colors = geometry["vertex_colors"]
        if not isinstance(colors, list) or len(colors) != len(positions) or not all(
            _number(value) and 0 <= value <= 1 for value in colors
        ):
            raise SceneError("Scene vertex colors are invalid.")
    return vertices, triangles


def _objects(objects: object, triangles: int) -> None:
    if not isinstance(objects, list) or len(objects) > MAX_OBJECTS:
        raise SceneError("Scene object list is invalid.")
    ranges = []
    seen = set()
    for obj in objects:
        if not isinstance(obj, dict) or not _text(obj.get("id")) or not _text(obj.get("name")):
            raise SceneError("Scene object identity is invalid.")
        start, count = obj.get("first_triangle"), obj.get("triangle_count")
        if (
            type(start) is not int or type(count) is not int
            or not 0 <= start <= triangles or not 0 <= count <= triangles - start
            or obj["id"] in seen
        ):
            raise SceneError("Scene object ranges or identifiers are invalid.")
        seen.add(obj["id"])
        if count:
            ranges.append((start, start + count))
        props = obj.get("properties", {})
        if not isinstance(props, dict) or len(props) > 128 or not all(
            _text(name) and (
                value is None or type(value) is bool or _number(value)
                or isinstance(value, str) and len(value) <= 4096
            ) for name, value in props.items()
        ):
            raise SceneError("Scene object properties are invalid.")
        if "material" in obj and not _text(obj["material"]):
            raise SceneError("Scene object material is invalid.")
    ranges.sort()
    if any(previous[1] > current[0] for previous, current in pairwise(ranges)):
        raise SceneError("Scene object triangle ranges overlap.")


def _fields(fields: object, sizes: dict[str, int]) -> None:
    if not isinstance(fields, list) or len(fields) > MAX_FIELDS:
        raise SceneError("Scene field list is invalid.")
    total_values = 0
    for field in fields:
        if not isinstance(field, dict):
            raise SceneError("Scene field is invalid.")
        association, values = field.get("association"), field.get("values")
        if (
            not _text(field.get("name"))
            or (field.get("unit") is not None and not _text(field["unit"]))
            or not all(key not in field or _text(field[key]) for key in ("frame", "component"))
            or not isinstance(association, str) or association not in sizes
            or not isinstance(values, list) or len(values) != sizes[association]
            or not values
        ):
            raise SceneError("Scene field does not match its geometry association.")
        total_values += len(values)
        if total_values > MAX_FIELD_VALUES or not all(
            value is None or _number(value) for value in values
        ):
            raise SceneError("Scene field values are invalid.")


def validate_scene(payload: object) -> None:
    if not isinstance(payload, dict) or not _text(payload.get("provenance")):
        raise SceneError("Scene provenance is missing.")
    if "units" not in payload or (payload["units"] is not None and not _text(payload["units"])):
        raise SceneError("Scene units are invalid.")
    if "up_axis" in payload and payload["up_axis"] not in {"y", "z"}:
        raise SceneError("Scene up_axis is invalid.")
    warnings = payload.get("warnings")
    if not isinstance(warnings, list) or len(warnings) > 128 or not all(
        _text(warning, 2048) for warning in warnings
    ):
        raise SceneError("Scene warnings are invalid.")
    vertices, triangles = _geometry(payload)
    _objects(payload.get("objects"), triangles)
    _fields(payload.get("fields", []), {"vertex": vertices, "face": triangles})
