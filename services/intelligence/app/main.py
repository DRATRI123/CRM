"""FastAPI application factory.

Run with: uvicorn --factory app.main:create_app
"""

from __future__ import annotations

import logging
import uuid

from fastapi import APIRouter, Depends, FastAPI, Request
from fastapi.responses import JSONResponse
from starlette.exceptions import HTTPException as StarletteHTTPException

from . import __doc__ as service_doc
from .config import get_settings
from .forecast import ForecastRequest, ForecastResponse, forecast
from .internal_auth import require_internal_signature

VERSION = "0.1.0"
log = logging.getLogger("intelligence")

_CODES = {
    400: "bad_request",
    401: "unauthenticated",
    403: "forbidden",
    404: "not_found",
    422: "validation_failed",
}


def create_app() -> FastAPI:
    settings = get_settings()
    logging.basicConfig(level=settings.log_level, format="%(asctime)s %(levelname)s %(name)s %(message)s")

    app = FastAPI(
        title="CRM Intelligence Service",
        description=service_doc,
        version=VERSION,
        # Internal service: no public interactive docs in production.
        docs_url=None if settings.env == "production" else "/docs",
        redoc_url=None,
    )

    @app.middleware("http")
    async def request_id(request: Request, call_next):
        rid = request.headers.get("x-request-id") or str(uuid.uuid4())
        if len(rid) > 64 or not all(c.isalnum() or c in "-_." for c in rid):
            rid = str(uuid.uuid4())
        request.state.request_id = rid
        response = await call_next(request)
        response.headers["x-request-id"] = rid
        return response

    @app.exception_handler(StarletteHTTPException)
    async def http_error(request: Request, exc: StarletteHTTPException) -> JSONResponse:
        # Same envelope as the core API.
        return JSONResponse(
            status_code=exc.status_code,
            content={
                "error": {
                    "code": _CODES.get(exc.status_code, "internal"),
                    "message": str(exc.detail),
                    "request_id": getattr(request.state, "request_id", None),
                }
            },
        )

    @app.get("/health/live", tags=["health"])
    async def live() -> dict[str, str]:
        return {"status": "ok"}

    @app.get("/health/ready", tags=["health"])
    async def ready() -> dict[str, str]:
        return {"status": "ok"}

    internal = APIRouter(prefix="/internal/v1", dependencies=[Depends(require_internal_signature)])

    @internal.post("/ping", tags=["internal"])
    async def ping() -> dict[str, str]:
        """Round-trip check used by the core API to verify signing configuration."""
        return {"status": "ok", "service": "intelligence", "version": VERSION}

    @internal.post("/forecast", tags=["internal"], response_model=ForecastResponse)
    async def forecast_series(req: ForecastRequest) -> ForecastResponse:
        """Project a monthly series forward with prediction intervals."""
        return forecast(req.series, req.horizon)

    app.include_router(internal)
    return app
