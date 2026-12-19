"""Compare CUDA blocks with an independent NumPy reference before timing the VCS."""

import ctypes
import sys
from pathlib import Path

import numpy as np


def check(library: Path) -> None:
    transform = ctypes.CDLL(str(library.resolve())).talos_ugrid_v1
    transform.argtypes = [ctypes.c_void_p, ctypes.c_void_p] + [ctypes.c_uint32] * 6
    transform.restype = ctypes.c_int
    rng = np.random.default_rng(123)
    points = 100_000
    for kind, widths in enumerate(((12, 24), (12, 16, 20, 24, 32), (4,))):
        for width in widths:
            for big in (0, 1):
                dtype = ">u4" if big else "<u4"
                for count in (1, 255, 256, 257, 2047, 2048, 2049, 4097, (1 << 20) // width):
                    shape = (count, width // 4)
                    if kind == 1:
                        words = rng.integers(1, points + 1, shape, dtype=np.uint32)
                    else:
                        words = rng.integers(0, 2**32, shape, dtype=np.uint32)
                        words.flat[0] = 0xFFFFFFFF  # NaN payload or maximum boundary tag.
                    original = words.astype(dtype).tobytes()
                    if kind == 0:
                        data = original
                    else:
                        deltas = np.diff(words, axis=0, prepend=np.zeros_like(words[:1]))
                        data = deltas.astype("<u4").tobytes()
                    planes = np.frombuffer(data, np.uint8).reshape(shape[0], width).T.tobytes()
                    result = ctypes.create_string_buffer(len(original))
                    args = (result, len(original), width, kind, big, points)
                    for decode, (source, expected) in enumerate(
                        ((original, planes), (planes, original))
                    ):
                        status = transform(source, *args, decode)
                        if status or result.raw != expected:
                            raise ValueError(
                                f"CUDA mismatch: {kind=} {width=} {big=} {count=} {decode=} {status=}"
                            )
                    if kind == 1:
                        for invalid in (0, points + 1):
                            words.flat[-1] = invalid
                            if transform(words.astype(dtype).tobytes(), *args, 0) != 1:
                                raise ValueError(f"CUDA accepted vertex {invalid}")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
