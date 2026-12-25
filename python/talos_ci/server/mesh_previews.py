"""Mesh preview options, admission and JSON or binary responses."""

from __future__ import annotations

from collections.abc import Callable, Iterator
from contextlib import contextmanager
from threading import BoundedSemaphore
from typing import Annotated, Any, Literal, NamedTuple

from fastapi import Depends, HTTPException, Query, Response
from fastapi.exceptions import RequestValidationError

from talos_ci import _native
from talos_ci.cad_preview import preview_file, stl_preview
from talos_ci.cad_tools import ensure_step_cache, is_step_path
from talos_ci.vcs import TalosRepository

MAX_JSON_TRIANGLES = 200_000
MAX_BINARY_TRIANGLES = 2_000_000
LARGE_PREVIEW_SLOTS = 2
LARGE_PREVIEW_WAIT_SECONDS = 30.0

_large_previews = BoundedSemaphore(LARGE_PREVIEW_SLOTS)


class PreviewOptions(NamedTuple):
    """Validated wire format and detail for one preview request."""

    format: Literal["json", "binary"]
    max_triangles: int
    original: bool


def preview_options(
    format: Literal["json", "binary"] = "json",
    max_triangles: Annotated[int, Query(ge=100, le=MAX_BINARY_TRIANGLES)] = 40_000,
    original: bool = False,
) -> PreviewOptions:
    if format == "json" and max_triangles > MAX_JSON_TRIANGLES:
        raise RequestValidationError(
            [
                {
                    "type": "less_than_equal",
                    "loc": ("query", "max_triangles"),
                    "msg": f"Input should be less than or equal to {MAX_JSON_TRIANGLES}"
                    " unless format is binary",
                    "input": str(max_triangles),
                    "ctx": {"le": MAX_JSON_TRIANGLES},
                }
            ]
        )
    return PreviewOptions(format, max_triangles, original)


PreviewQuery = Annotated[PreviewOptions, Depends(preview_options)]


@contextmanager
def _admitted(options: PreviewOptions) -> Iterator[None]:
    if options.max_triangles <= MAX_JSON_TRIANGLES:
        yield
        return
    if not _large_previews.acquire(timeout=LARGE_PREVIEW_WAIT_SECONDS):
        raise HTTPException(
            503, "Too many detailed previews are being prepared.", headers={"Retry-After": "5"}
        )
    try:
        yield
    finally:
        _large_previews.release()


def render_preview(options: PreviewOptions, build: Callable[[int, bool], Any]) -> Response:
    """Build a native preview within its limits and encode it in the requested format."""
    with _admitted(options):
        try:
            preview = build(options.max_triangles, options.original)
            if options.format == "json":
                return Response(preview.to_json(), media_type="application/json")
            return Response(
                preview.to_bytes(),
                media_type="application/octet-stream",
                headers={"X-Content-Type-Options": "nosniff"},
            )
        except _native.PreviewLimitError as exc:
            raise HTTPException(413, str(exc)) from exc


def snapshot_preview(
    repository: TalosRepository,
    rev: str,
    path: str,
    options: PreviewOptions,
    *,
    quality: str,
    part: str | None,
) -> Response:
    """Render a mesh or CAD file from the snapshot that `rev` names when the request starts."""
    snapshot = repository.get_snapshot(rev)["id"]
    if is_step_path(path):
        cache_dir, manifest = ensure_step_cache(repository, snapshot, path, quality=quality)
        source = preview_file(cache_dir, manifest, part)
        response = render_preview(
            options,
            lambda budget, original: stl_preview(source, max_triangles=budget, original=original),
        )
    else:
        response = render_preview(
            options,
            lambda budget, original: repository._native.preview_at_rev(
                snapshot, path, budget, original
            ),
        )
    response.headers["X-Talos-Snapshot"] = snapshot
    return response


def content_preview(
    repository: TalosRepository, content_hash: str, options: PreviewOptions
) -> Response:
    """Render stored mesh content that is addressed by its immutable hash."""
    return render_preview(
        options,
        lambda budget, original: repository._native.preview_content(
            content_hash, budget, original
        ),
    )
