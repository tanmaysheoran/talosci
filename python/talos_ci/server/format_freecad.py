import subprocess
import sys
from pathlib import Path
from threading import BoundedSemaphore

from fastapi import HTTPException

from talos_ci._optional import install_hint
from talos_ci.server.format_scene import SceneError

_WORKER = Path(__file__).with_name("format_freecad_worker.py")
_WORKER_SLOT = BoundedSemaphore(1)


def freecad_scene(data: bytes) -> str:
    """Tessellate a validated FCStd document in a short-lived child process."""
    if not _WORKER_SLOT.acquire(blocking=False):
        raise HTTPException(503, "FreeCAD tessellation is busy.", headers={"Retry-After": "5"})
    try:
        result = subprocess.run(
            [sys.executable, "-IB", str(_WORKER)],
            input=data,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            timeout=25,
            check=False,
        )
    except subprocess.TimeoutExpired as exc:
        raise SceneError("FreeCAD BRep tessellation exceeded its time limit.") from exc
    except OSError as exc:
        raise SceneError("Could not start the FreeCAD BRep tessellation worker.") from exc
    finally:
        _WORKER_SLOT.release()
    if result.returncode == 2:
        raise SceneError(
            "FreeCAD analytic BRep previews require the optional 'cad' component.\n"
            + install_hint("cad").rstrip()
        )
    if result.returncode == 3:
        raise SceneError("FreeCAD BRep previews require process CPU and address-space limits.")
    if result.returncode != 0:
        raise SceneError("FreeCAD BRep could not be tessellated within preview limits.")
    try:
        return result.stdout.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise SceneError("FreeCAD BRep worker returned invalid scene data.") from exc
