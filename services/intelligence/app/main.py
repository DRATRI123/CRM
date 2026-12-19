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
from .assistant import ChatRequest, ChatResponse, answer
from .config import assistant_credentials_present, get_settings
from .core_client import CoreClient
from .forecast import ForecastRequest, ForecastResponse, forecast
from .internal_auth import require_internal_signature

VERSION = "0.1.0"
# The Anthropic key an administrator saved in the app; sent by the core API on
# signed internal calls only, never logged.
ANTHROPIC_KEY_HEADER = "x-anthropic-api-key"
log = logging.getLogger("intelligence")

_CODES = {
    400: "bad_request",
    401: "unauthenticated",
    403: "forbidden",
    404: "not_found",
    422: "validation_failed",
    503: "unavailable",
}


def create_app(messages_api=None, core_transport=None) -> FastAPI:
    """Build the app. Tests may pass a stand-in model API and core transport."""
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

    def model_api(request: Request):
        """The Messages API to use: the test double, a key the core API sends
        (set by an administrator in the app), or the ANTHROPIC_API_KEY env."""
        if messages_api is not None:
            return messages_api
        key = request.headers.get(ANTHROPIC_KEY_HEADER, "").strip()
        if not key and not assistant_credentials_present():
            return None
        # Imported lazily: the forecast endpoints do not need the SDK.
        from anthropic import AsyncAnthropic

        if key:
            clients: dict[str, AsyncAnthropic] = app.state.__dict__.setdefault("keyed_anthropic", {})
            if key not in clients:
                if len(clients) >= 4:
                    clients.clear()
                clients[key] = AsyncAnthropic(api_key=key, timeout=120.0)
            return clients[key].beta.messages
        if not hasattr(app.state, "anthropic"):
            app.state.anthropic = AsyncAnthropic(timeout=120.0)
        return app.state.anthropic.beta.messages

    @internal.post("/assistant/status", tags=["internal"])
    async def assistant_status(request: Request) -> dict[str, bool]:
        """Whether the assistant can answer (a model credential is configured)."""
        return {"available": model_api(request) is not None}

    @internal.post("/assistant/chat", tags=["internal"], response_model=ChatResponse)
    async def assistant_chat(req: ChatRequest, request: Request) -> ChatResponse:
        """Answer one question, reading data only as the asking user."""
        api = model_api(request)
        if api is None:
            raise StarletteHTTPException(503, "the assistant has no model credential configured")
        core = CoreClient(
            settings.core_api_url,
            settings.internal_secret.get_secret_value().encode(),
            req.delegation_token,
            transport=core_transport,
        )
        try:
            return await answer(
                req,
                api,
                core,
                model=settings.assistant_model,
                effort=settings.assistant_effort,
                max_rounds=settings.assistant_max_rounds,
            )
        finally:
            await core.aclose()

    app.include_router(internal)
    return app
