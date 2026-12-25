import sys
import numpy as np
from PIL import Image

DARK_LIMIT = 40
FLOOR_ALPHA = 20.0
STRENGTH = 0.9


def soften(path):
    data = np.array(Image.open(path).convert("RGBA")).astype(float)
    alpha = data[..., 3]
    height, width = alpha.shape
    body = (alpha > 250) & (data[..., :3].max(axis=2) > DARK_LIMIT)
    ys, xs = np.nonzero(body)
    cx, half_w = (xs.min() + xs.max()) / 2, (xs.max() - xs.min()) / 2
    cy = ys.max() - 0.22 * (ys.max() - ys.min())
    gy, gx = np.mgrid[0:height, 0:width]
    distance = np.hypot((gx - cx) / half_w, (gy - cy) / (0.62 * half_w))
    fall = np.clip((1.45 - distance) / 0.55, 0, 1)
    fall = fall * fall * (3 - 2 * fall)
    shade = (data[..., :3].max(axis=2) <= 6) & (alpha < 250)
    faded = np.clip((alpha - FLOOR_ALPHA) * 255 / (255 - FLOOR_ALPHA), 0, 255) * fall * STRENGTH
    data[..., 3] = np.where(shade, faded, alpha)
    data[data[..., 3] < 0.5] = 0
    Image.fromarray(np.round(data).astype(np.uint8), "RGBA").save(path, optimize=True)


if __name__ == "__main__":
    for name in sys.argv[1:]:
        soften(name)
