"""Open Fluent HDF5 bytes with bounded reads and no dynamic HDF5 plugins."""

import ctypes
import io
import math
from contextlib import closing, contextmanager

from talos_ci.server.format_scene import SceneError

MAX_OBJECTS = 8192
MAX_DATASET = 32 << 20
MAX_TOTAL = 96 << 20
BUILTIN_FILTERS = {1, 2, 3}


def _disable_plugins(h5py) -> None:
    try:
        library = ctypes.CDLL(h5py.h5pl.__file__)
        set_state = library.H5PLset_loading_state
        set_state.argtypes = [ctypes.c_uint]
        set_state.restype = ctypes.c_int
        with h5py._objects.phil:
            if set_state(0) < 0:
                raise SceneError("Could not disable HDF5 plugins.")
    except (AttributeError, OSError) as exc:
        raise SceneError("This HDF5 build cannot disable dynamic plugins.") from exc


def _check_storage(dataset) -> None:
    plist = dataset.id.get_create_plist()
    if dataset.is_virtual or plist.get_external_count():
        raise SceneError("Virtual or external HDF5 storage is not supported.")
    if any(plist.get_filter(i)[0] not in BUILTIN_FILTERS for i in range(plist.get_nfilters())):
        raise SceneError("Unsupported HDF5 filter.")
    if dataset.chunks and math.prod(dataset.chunks) * dataset.dtype.itemsize > MAX_DATASET:
        raise SceneError("HDF5 chunk exceeds its decompression budget.")


class FluentFile:
    def __init__(self, root, h5py, numpy):
        self.root = root
        self.h5py = h5py
        self.np = numpy
        self.bytes_read = 0
        self.link_count = 0
        self.visited = set()
        self._preflight(root, 0)

    def _preflight(self, group, depth: int) -> None:
        if depth > 16 or len(group) > MAX_OBJECTS - self.link_count:
            raise SceneError("Fluent HDF5 object budget exceeded.")
        for name in group:
            self.link_count += 1
            if self.link_count > MAX_OBJECTS or len(name) > 256:
                raise SceneError("Fluent HDF5 link budget exceeded.")
            if not isinstance(group.get(name, getlink=True), self.h5py.HardLink):
                raise SceneError("Fluent scenes do not follow HDF5 soft or external links.")
            obj = group[name]
            addr = self.h5py.h5o.get_info(obj.id).addr
            if addr in self.visited:
                continue
            self.visited.add(addr)
            if isinstance(obj, self.h5py.Group):
                self._preflight(obj, depth + 1)
            elif isinstance(obj, self.h5py.Dataset):
                _check_storage(obj)
            else:
                raise SceneError("Unsupported HDF5 object.")

    def group(self, parent, name: str):
        obj = parent.get(name)
        if not isinstance(obj, self.h5py.Group):
            raise SceneError(f"Missing Fluent group: {name}.")
        return obj

    def sections(self, group, limit: int = 1024):
        if not 0 < len(group) <= limit:
            raise SceneError("Fluent section count is invalid.")
        for name in group:
            if not name.isascii() or not name.isdecimal() or len(name) > 9 or name.startswith("0"):
                raise SceneError("Fluent section identifier is invalid.")
            yield name

    def array(self, group, name: str, kinds: str, *, rank: int, count: int):
        dataset = group.get(name)
        if (
            not isinstance(dataset, self.h5py.Dataset)
            or dataset.ndim != rank or dataset.shape is None
            or not 0 < math.prod(dataset.shape) <= count
            or dataset.dtype.kind not in kinds or (kinds != "S" and dataset.dtype.metadata)
            or dataset.dtype.itemsize > (4096 if kinds == "S" else 8)
        ):
            raise SceneError(f"Invalid Fluent dataset: {name}.")
        size = math.prod(dataset.shape) * dataset.dtype.itemsize
        if size > MAX_DATASET or self.bytes_read + size > MAX_TOTAL:
            raise SceneError("Fluent dataset budget exceeded.")
        self.bytes_read += size
        return dataset[()]

    def integer(self, obj, name: str) -> int:
        if name not in obj.attrs:
            raise SceneError(f"Missing Fluent identifier: {name}.")
        with closing(obj.attrs.get_id(name)) as attr:
            if (
                attr.shape not in {(), (1,)} or attr.dtype.kind not in "iu"
                or attr.dtype.itemsize > 8 or attr.dtype.metadata
            ):
                raise SceneError(f"Invalid Fluent identifier: {name}.")
        value = int(self.np.asarray(obj.attrs[name]).item())
        if not 0 < value <= 2**31 - 1:
            raise SceneError(f"Fluent identifier out of range: {name}.")
        return value

    def length_unit(self, mesh) -> str | None:
        if "units" not in mesh.attrs:
            return None
        with closing(mesh.attrs.get_id("units")) as attr:
            if (
                attr.shape not in {(), (1,)} or attr.dtype.kind != "S"
                or not 0 < attr.dtype.itemsize <= 32
            ):
                return None
        raw = bytes(self.np.asarray(mesh.attrs["units"]).item()).strip(b" \x00")
        if not raw or not all(32 <= c < 127 for c in raw):
            return None
        return raw.decode("ascii")

    def marker(self, *, results: bool, mesh_only: bool = False) -> str:
        if ("results" in self.root) != results or ("meshes" in self.root) == results:
            raise SceneError("The file does not have the expected Fluent CFF layout.")
        settings = self.group(self.root, "settings")
        solver = self.array(settings, "Solver", "S", rank=1, count=1)[0]
        if solver not in {b"ANSYS_FLUENT", b"ANSYS_FLUENT_MESHING"}:
            raise SceneError("The file does not declare a supported Fluent solver.")
        if results and solver != b"ANSYS_FLUENT":
            raise SceneError("Fluent results must declare the Fluent solver.")
        if not results and ("Rampant Variables" in settings) == mesh_only:
            raise SceneError("Fluent case and mesh roles disagree with the file contents.")
        return self.array(settings, "Version", "S", rank=1, count=1)[0].decode("ascii")


@contextmanager
def open_fluent(data: bytes):
    try:
        import h5py
        import numpy
    except (ImportError, OSError) as exc:
        raise SceneError("Install talosci[fluent] to view Fluent HDF5 scenes.") from exc
    if not data.startswith(b"\x89HDF\r\n\x1a\n"):
        raise SceneError("Fluent scene requires an HDF5 file.")
    _disable_plugins(h5py)
    try:
        with h5py.File(io.BytesIO(data), "r") as source:
            yield FluentFile(source, h5py, numpy)
    except SceneError:
        raise
    except (OSError, TypeError, ValueError, KeyError, RuntimeError, OverflowError) as exc:
        raise SceneError("Invalid or unsupported Fluent HDF5 data.") from exc
