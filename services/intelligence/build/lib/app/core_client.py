"""Read-only access to the core API on behalf of one user.

Every request goes to ``/internal/v1/delegated/...`` and carries

* the service signature (same HMAC scheme as core → intelligence, with the
  query string included in the signed path), and
* the user's delegation token, minted by the core for this one question.

The core replays the request through its ordinary handlers as that user, so
this client can never see more than the user can. It holds no data of its own.
"""

from __future__ import annotations

import json
import time
from dataclasses import dataclass
from typing import Any
from urllib.parse import urlencode

import httpx2

from .internal_auth import SIGNATURE_HEADER, TIMESTAMP_HEADER, sign

DELEGATED_PREFIX = "/internal/v1/delegated/"
DELEGATION_HEADER = "x-delegation-token"


@dataclass
class CoreError(Exception):
    """A lookup the core refused or could not answer."""

    status: int
    message: str

    def __str__(self) -> str:
        return f"{self.status}: {self.message}"


class CoreClient:
    def __init__(
        self,
        base_url: str,
        secret: bytes,
        delegation_token: str,
        transport: httpx2.AsyncBaseTransport | None = None,
    ) -> None:
        self._secret = secret
        self._token = delegation_token
        # The core lives on the private network: never go through a proxy.
        self._http = httpx2.AsyncClient(
            base_url=base_url.rstrip("/"),
            timeout=httpx2.Timeout(20.0, connect=3.0),
            trust_env=False,
            transport=transport,
        )

    async def aclose(self) -> None:
        await self._http.aclose()

    async def get(self, path: str, params: dict[str, Any] | None = None) -> Any:
        clean = {k: v for k, v in (params or {}).items() if v is not None and v != ""}
        query = f"?{urlencode(clean)}" if clean else ""
        return await self._send("GET", f"{DELEGATED_PREFIX}{path}{query}", b"")

    async def post(self, path: str, body: dict[str, Any]) -> Any:
        return await self._send("POST", f"{DELEGATED_PREFIX}{path}", json.dumps(body).encode())

    async def _send(self, method: str, path: str, body: bytes) -> Any:
        ts = int(time.time())
        headers = {
            TIMESTAMP_HEADER: str(ts),
            SIGNATURE_HEADER: sign(self._secret, ts, method, path, body),
            DELEGATION_HEADER: self._token,
        }
        if body:
            headers["content-type"] = "application/json"
        try:
            res = await self._http.request(method, path, content=body or None, headers=headers)
        except httpx2.HTTPError as e:
            raise CoreError(503, "the core API is unreachable") from e
        if res.status_code >= 400:
            try:
                message = res.json()["error"]["message"]
            except (ValueError, KeyError, TypeError):
                message = res.reason_phrase or "error"
            raise CoreError(res.status_code, str(message))
        if not res.content:
            return None
        return res.json()
