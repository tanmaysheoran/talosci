import sys

import numpy as np
import trimesh


def corners(mesh):
    return [tuple(sorted(map(tuple, triangle))) for triangle in np.round(mesh.triangles, 5).tolist()]


def main(before, after, target, part, parts):
    old, new = trimesh.load(before), trimesh.load(after)
    known = set(corners(old))
    changed = np.array([triangle not in known for triangle in corners(new)])
    points = np.unique(new.faces[changed])[int(part) :: int(parts)]
    distance = np.concatenate([
        trimesh.proximity.closest_point(old, new.vertices[block])[1] for block in np.array_split(points, max(1, len(points) // 2000))
    ])
    np.savez(f"{target}-{part}.npz", points=points, distance=distance)
    print(part, len(points), distance.max())


if __name__ == "__main__":
    main(*sys.argv[1:])
