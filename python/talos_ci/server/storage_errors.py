"""Report storage durability failures without exposing server paths."""

import logging
from uuid import uuid4

from fastapi import Request
from fastapi.responses import JSONResponse

from talos_ci._native import StorageDurabilityError

logger = logging.getLogger(__name__)


def describe_storage_failure(operation: str, exc: StorageDurabilityError) -> str:
    """Log the full failure and return a message that is safe to show or store."""
    reference = uuid4().hex
    logger.error(
        "storage failure %s during %s (phase=%s, os_code=%s, installed=%s, recorded=%s)",
        reference,
        operation,
        exc.phase,
        exc.os_code,
        exc.installed,
        exc.recorded,
        exc_info=exc,
    )
    return (
        "Talos could not confirm that the data was stored durably. "
        f"Check the current branch before retrying. Reference: {reference}"
    )


async def storage_failure_response(
    request: Request, exc: StorageDurabilityError
) -> JSONResponse:
    detail = describe_storage_failure(f"{request.method} {request.url.path}", exc)
    return JSONResponse({"detail": detail}, status_code=500)
