import time

import pytest
from fastapi import HTTPException

from app.internal_auth import canonical_string, sign, verify

from .conftest import SECRET

# Shared cross-language test vector — backend/src/internal_auth.rs asserts the same value.
EXPECTED_VECTOR = "v1=0a96384591161b72a0c529c65a509c51bda907faf40ea0b0a6b6228218e2b5cb"


def test_cross_language_vector_is_stable():
    sig = sign(b"test-secret", 1700000000, "POST", "/internal/v1/ping", b'{"hello":"world"}')
    assert sig == EXPECTED_VECTOR


def test_canonical_string_format():
    c = canonical_string(1, "post", "/p", b"")
    assert c == b"1\nPOST\n/p\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"


def test_verify_rejects_stale_and_tampered():
    now = 1_700_000_000
    good = sign(b"k", now, "POST", "/x", b"{}")
    verify(b"k", str(now), good, "POST", "/x", b"{}", 300, now=now)
    bad_cases = [
        (str(now - 301), good, "POST", b"{}"),  # too old
        (str(now), good, "POST", b"{ }"),  # body tampered
        (str(now), good, "DELETE", b"{}"),  # method changed
        (str(now), good.replace("v1=", "v2="), "POST", b"{}"),  # wrong scheme
        (None, good, "POST", b"{}"),  # missing timestamp
        ("12abc", good, "POST", b"{}"),  # malformed timestamp
    ]
    for ts, sig, method, body in bad_cases:
        with pytest.raises(HTTPException):
            verify(b"k", ts, sig, method, "/x", body, 300, now=now)


def test_internal_route_requires_signature(client):
    r = client.post("/internal/v1/ping")
    assert r.status_code == 401
    assert r.json()["error"]["code"] == "unauthenticated"
    assert r.json()["error"]["request_id"]


def test_internal_route_accepts_valid_signature(client):
    ts = int(time.time())
    body = b""
    sig = sign(SECRET.encode(), ts, "POST", "/internal/v1/ping", body)
    r = client.post(
        "/internal/v1/ping",
        content=body,
        headers={"x-internal-timestamp": str(ts), "x-internal-signature": sig},
    )
    assert r.status_code == 200
    assert r.json()["service"] == "intelligence"


def test_health(client):
    assert client.get("/health/live").json() == {"status": "ok"}


def test_rejects_placeholder_secret(monkeypatch):
    from pydantic import ValidationError

    from app.config import Settings

    monkeypatch.setenv("INTELLIGENCE_INTERNAL_SECRET", "change-me" + "x" * 40)
    with pytest.raises(ValidationError):
        Settings()  # type: ignore[call-arg]
