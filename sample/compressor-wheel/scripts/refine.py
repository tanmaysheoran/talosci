import numpy as np


def split_long_edges(vertices, faces, limit):
    vertices = np.asarray(vertices, float)
    faces = np.asarray(faces, int)
    while True:
        edges = np.sort(faces[:, [0, 1, 1, 2, 2, 0]].reshape(-1, 2), axis=1)
        unique, inverse = np.unique(edges, axis=0, return_inverse=True)
        length = np.linalg.norm(vertices[unique[:, 0]] - vertices[unique[:, 1]], axis=1)
        marked = length > limit
        if not marked.any():
            return vertices, faces
        middle = np.full(len(unique), -1)
        middle[marked] = len(vertices) + np.arange(marked.sum())
        vertices = np.vstack([vertices, vertices[unique[marked]].mean(axis=1)])
        mids = middle[inverse.reshape(-1, 3)]
        out = [faces[(mids < 0).all(axis=1)]]
        for face, mid in zip(faces[(mids >= 0).any(axis=1)], mids[(mids >= 0).any(axis=1)]):
            out.append(np.array(split(vertices, face, mid)))
        faces = np.vstack(out)


def split(vertices, face, mid):
    a, b, c = face
    ab, bc, ca = mid
    count = (mid >= 0).sum()
    if count == 3:
        return [(a, ab, ca), (ab, b, bc), (ca, bc, c), (ab, bc, ca)]
    for _ in range(3):
        if (count == 1 and ab >= 0) or (count == 2 and ca < 0):
            break
        a, b, c = b, c, a
        ab, bc, ca = bc, ca, ab
    if count == 1:
        return [(a, ab, c), (ab, b, c)]
    if np.linalg.norm(vertices[a] - vertices[bc]) < np.linalg.norm(vertices[ab] - vertices[c]):
        return [(ab, b, bc), (a, ab, bc), (a, bc, c)]
    return [(ab, b, bc), (a, ab, c), (ab, bc, c)]
