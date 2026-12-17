"""Verification of HMAC-signed service-to-service requests.

Wire contract (mirrored in backend/src/internal_auth.rs — keep in sync):

    X-Internal-Timestamp: <unix seconds>
    X-Internal-Signature: v1=<hex(HMAC-SHA256(secret, canonical))>

    canonical = f"{timestamp}\\n{METHOD}\\n{path}\\n{hex(sha256(body))}"

Requests outside the allowed clock skew are rejected to limit replay.
"""

from __future__ import annotations

import hashlib
import hmac
import time

from fastapi import HTTPException, Request, status

TIMESTAMP_HEADER = "x-internal-timestamp"
SIGNATURE_HEADER = "x-internal-signature"
SCHEME = "v1="


def canonical_string(timestamp: int, method: str, path: str, body: bytes) -> bytes:
    body_hash = hashlib.sha256(body).hexdigest()
    return f"{timestamp}\n{method.upper()}\n{path}\n{body_hash}".encode()


def sign(secret: bytes, timestamp: int, method: str, path: str, body: bytes) -> str:
    mac = hmac.new(secret, canonical_string(timestamp, method, path, body), hashlib.sha256)
    return SCHEME + mac.hexdigest()


def verify(
    secret: bytes,
    timestamp_header: str | None,
    signature_header: str | None,
    method: str,
    path: str,
    body: bytes,
    max_skew: int,
    now: int | None = None,
) -> None:
    """Raise HTTP 401 unless the signature is valid and fresh."""
    unauthorized = HTTPException(status.HTTP_401_UNAUTHORIZED, detail="invalid internal signature")
    if not timestamp_header or not signature_header or not timestamp_header.isdigit():
        raise unauthorized
    ts = int(timestamp_header)
    current = int(time.time()) if now is None else now
    if abs(current - ts) > max_skew:
        raise unauthorized
    expected = sign(secret, ts, method, path, body)
    if not hmac.compare_digest(expected, signature_header):
        raise unauthorized


async def require_internal_signature(request: Request) -> None:
    """FastAPI dependency guarding every /internal route."""
    from .config import get_settings

    settings = get_settings()
    body = await request.body()
    verify(
        settings.internal_secret.get_secret_value().encode(),
        request.headers.get(TIMESTAMP_HEADER),
        request.headers.get(SIGNATURE_HEADER),
        request.method,
        request.url.path,
        body,
        settings.signature_max_skew_secs,
    )
