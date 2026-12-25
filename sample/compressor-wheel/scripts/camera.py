import json
import numpy as np
import trimesh
import params

WIDTH, HEIGHT = 1200, 900
MAIN = {"azimuth": -62.0, "elevation": 36.0, "lens": 70.0, "fill": 0.82, "scale": 0.8}
SENSOR_WIDTH = 36.0


def unit(v):
    return v / np.linalg.norm(v)


def basis(azimuth, elevation):
    a, e = np.radians([azimuth, elevation])
    toward = np.array([np.cos(e) * np.cos(a), np.cos(e) * np.sin(a), np.sin(e)])
    right = unit(np.cross(-toward, [0, 0, 1]))
    return toward, right, np.cross(right, -toward)


def project(points, position, target, tan_v, aspect):
    forward = unit(target - position)
    right = unit(np.cross(forward, [0, 0, 1]))
    up = np.cross(right, forward)
    rel = points - position
    depth = rel @ forward
    return np.c_[rel @ right / depth / (tan_v * aspect), rel @ up / depth / tan_v]


def fit_main(points):
    aspect = WIDTH / HEIGHT
    tan_v = SENSOR_WIDTH / (2 * MAIN["lens"]) / aspect
    toward, right, up = basis(MAIN["azimuth"], MAIN["elevation"])
    target = (points.max(0) + points.min(0)) / 2
    distance = 300.0
    for _ in range(40):
        ndc = project(points, target + toward * distance, target, tan_v, aspect)
        lo, hi = ndc.min(0), ndc.max(0)
        mid = (lo + hi) / 2
        target = target + distance * tan_v * (mid[0] * aspect * right + mid[1] * up)
        distance *= (hi[1] - lo[1]) / 2 / MAIN["fill"]
    return target + toward * distance, target, tan_v / MAIN["scale"], aspect


def to_gltf(v):
    return [round(float(x), 4) for x in (v[0], v[2], -v[1])]


def describe(position, target, tan_v, aspect):
    return {"position": to_gltf(position), "target": to_gltf(target),
            "vertical_fov_deg": round(float(np.degrees(2 * np.arctan(tan_v))), 4),
            "aspect": round(aspect, 6)}


def main():
    points = trimesh.load_mesh(params.folder(5) / "wheel.stl").vertices
    data = {"units": "mm", "up_axis": "+Y",
            "main": describe(*fit_main(points))}
    (params.ROOT / "renders").mkdir(exist_ok=True)
    (params.ROOT / "renders" / "camera.json").write_text(json.dumps(data, indent=2) + "\n")
    print(json.dumps(data))


if __name__ == "__main__":
    main()
