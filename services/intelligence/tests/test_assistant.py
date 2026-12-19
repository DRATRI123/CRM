"""Assistant loop tests with a scripted model and a mock core API.

The mock core plays the security boundary: it checks the signature and the
delegation token on every call and refuses what the "user" may not see, so
these tests show what the model is told when access is denied, and that the
token itself never reaches the model.
"""

from __future__ import annotations

import asyncio
import json
import time
from datetime import date
from typing import Any

import httpx2
import pytest
from anthropic.types.beta import BetaMessage
from fastapi.testclient import TestClient

from app.anomaly import detect
from app.assistant import ChatMessage, ChatRequest, Context, _history, answer
from app.core_client import CoreClient
from app.internal_auth import sign, verify

from .conftest import SECRET

TOKEN = "delegation-token-for-priya-0123456789"  # noqa: S105 (test value)


def msg(content: list[dict[str, Any]], stop: str) -> BetaMessage:
    return BetaMessage.model_validate(
        {
            "id": "msg_test",
            "type": "message",
            "role": "assistant",
            "model": "claude-opus-5-5",
            "content": content,
            "stop_reason": stop,
            "stop_sequence": None,
            "usage": {"input_tokens": 100, "output_tokens": 20},
        }
    )


def tool_call(name: str, args: dict[str, Any], id_: str = "tu_1") -> dict[str, Any]:
    return {"type": "tool_use", "id": id_, "name": name, "input": args}


class ScriptedModel:
    """Stands in for ``AsyncAnthropic().beta.messages``; records every request."""

    def __init__(self, replies: list[BetaMessage]) -> None:
        self.replies = list(replies)
        self.requests: list[dict[str, Any]] = []

    async def create(self, **kwargs: Any) -> BetaMessage:
        self.requests.append(kwargs)
        return self.replies.pop(0) if len(self.replies) > 1 else self.replies[0]


class MockCore:
    """Verifies every delegated call; serves only what Priya may see."""

    def __init__(self) -> None:
        self.calls: list[tuple[str, str, Any]] = []

    def handler(self, request: httpx2.Request) -> httpx2.Response:
        body = request.content
        path = request.url.raw_path.decode()
        verify(
            SECRET.encode(),
            request.headers.get("x-internal-timestamp"),
            request.headers.get("x-internal-signature"),
            request.method,
            path,
            body,
            300,
        )
        assert request.headers.get("x-delegation-token") == TOKEN
        parsed = json.loads(body) if body else None
        self.calls.append((request.method, path, parsed))
        rest = path.removeprefix("/internal/v1/delegated/")
        if rest == "analytics/query":
            if parsed["source"] == "leave":
                return httpx2.Response(403, json={"error": {"message": "forbidden: hr.leave.view"}})
            grain = parsed.get("group_by")
            if grain == "day":
                values = [5, 6, 5, 4, 6, 5, 5, 40, 6, 5]
                points = [
                    {"key": f"2026-12-{i + 1:02d}", "label": None, "value": str(v)}
                    for i, v in enumerate(values)
                ]
            else:
                points = []
            return httpx2.Response(
                200, json={"kind": "count", "currency": None, "total": "9", "points": points}
            )
        if rest.startswith("leads?"):
            return httpx2.Response(200, json={"data": [{"id": "1", "name": "Joshi Clinic"}], "total": 1})
        return httpx2.Response(404, json={"error": {"message": "not found"}})


def request(question: str = "How many leads came in this month?") -> ChatRequest:
    return ChatRequest(
        messages=[ChatMessage(role="user", content=question)],
        delegation_token=TOKEN,
        context=Context(
            user_name="Priya Shah",
            company_name="Shree Ayurveda",
            currency="INR",
            timezone="Asia/Kolkata",
            today=date(2026, 12, 18),
            locale="en",
        ),
    )


def run(model: ScriptedModel, core: MockCore, req: ChatRequest | None = None, rounds: int = 8):
    client = CoreClient(
        "http://core.test", SECRET.encode(), TOKEN, transport=httpx2.MockTransport(core.handler)
    )

    async def go():
        try:
            return await answer(
                req or request(), model, client, model="claude-opus-5-5", effort="medium", max_rounds=rounds
            )
        finally:
            await client.aclose()

    return asyncio.run(go())


def test_tool_loop_reads_through_the_core_and_returns_a_chart():
    model = ScriptedModel(
        [
            msg(
                [tool_call("query_metrics", {"source": "leads", "range": "this_month", "title": "Leads"})],
                "tool_use",
            ),
            msg([{"type": "text", "text": "**9 leads** arrived this month."}], "end_turn"),
        ]
    )
    core = MockCore()
    res = run(model, core)
    assert res.reply == "**9 leads** arrived this month."
    assert res.outcome == "complete"
    assert [t.model_dump() for t in res.tools] == [{"name": "query_metrics", "ok": True}]
    assert res.artifacts[0]["kind"] == "metric" and res.artifacts[0]["spec"]["range"] == {
        "preset": "this_month"
    }
    assert core.calls[0][:2] == ("POST", "/internal/v1/delegated/analytics/query")
    assert res.usage.input_tokens == 200 and res.usage.output_tokens == 40
    # The tool result went back to the model in one user message.
    second = model.requests[1]["messages"]
    assert second[-1]["role"] == "user" and second[-1]["content"][0]["tool_use_id"] == "tu_1"
    # Model settings: cached stable prompt, context after it, fallbacks on.
    first = model.requests[0]
    assert first["system"][0]["cache_control"] == {"type": "ephemeral"}
    assert "Today: 2026-12-18" in first["system"][1]["text"]
    assert first["fallbacks"] == "default" and first["output_config"] == {"effort": "medium"}


def test_refused_lookups_are_reported_not_guessed():
    model = ScriptedModel(
        [
            msg([tool_call("query_metrics", {"source": "leave", "measure": "days"})], "tool_use"),
            msg([{"type": "text", "text": "You don't have access to leave records."}], "end_turn"),
        ]
    )
    res = run(model, MockCore())
    result = model.requests[1]["messages"][-1]["content"][0]
    assert result["is_error"] is True and "not allowed" in result["content"]
    assert [t.model_dump() for t in res.tools] == [{"name": "query_metrics", "ok": False}]
    assert res.artifacts == [], "nothing from a refused lookup is shown"


def test_the_delegation_token_never_reaches_the_model():
    model = ScriptedModel(
        [
            msg([tool_call("search_records", {"entity": "lead", "text": "Joshi"})], "tool_use"),
            msg([{"type": "text", "text": "Found Joshi Clinic."}], "end_turn"),
        ]
    )
    core = MockCore()
    run(model, core)
    assert core.calls[0][1] == "/internal/v1/delegated/leads?q=Joshi&per_page=10"
    sent = json.dumps(
        [r["messages"] for r in model.requests] + [r["system"] for r in model.requests], default=str
    )
    assert TOKEN not in sent


def test_bad_arguments_never_reach_the_core():
    model = ScriptedModel(
        [
            msg([tool_call("get_record", {"entity": "lead", "id": "../../me/sessions"})], "tool_use"),
            msg([{"type": "text", "text": "That id is not valid."}], "end_turn"),
        ]
    )
    core = MockCore()
    run(model, core)
    assert core.calls == []
    assert "invalid arguments" in model.requests[1]["messages"][-1]["content"][0]["content"]


def test_rounds_are_capped_and_the_last_one_must_answer():
    # Two tool rounds allowed, then the third request withholds tools.
    model = ScriptedModel(
        [
            msg([tool_call("list_data_sources", {})], "tool_use"),
            msg([tool_call("list_data_sources", {})], "tool_use"),
            msg([{"type": "text", "text": "Here is what I found."}], "end_turn"),
        ]
    )
    res = run(model, MockCore(), rounds=2)
    assert [r["tool_choice"] for r in model.requests] == [
        {"type": "auto"},
        {"type": "auto"},
        {"type": "none"},
    ]
    assert res.reply == "Here is what I found."


def test_refusal_and_truncation_are_marked():
    refused = run(ScriptedModel([msg([], "refusal")]), MockCore())
    assert refused.outcome == "refused" and refused.reply
    cut = run(ScriptedModel([msg([{"type": "text", "text": "Partial"}], "max_tokens")]), MockCore())
    assert cut.outcome == "truncated" and cut.reply.startswith("Partial")


def test_anomalies_are_found_in_the_users_own_series():
    model = ScriptedModel(
        [
            msg([tool_call("find_anomalies", {"source": "orders", "group_by": "day"})], "tool_use"),
            msg([{"type": "text", "text": "8 December stands out."}], "end_turn"),
        ]
    )
    run(model, MockCore())
    payload = json.loads(model.requests[1]["messages"][-1]["content"][0]["content"])
    assert payload["unusual"][0]["bucket"] == "2026-12-08" and payload["unusual"][0]["direction"] == "high"
    assert payload["typical"] == 5.0


def test_detector():
    level, found = detect([10, 11, 9, 10, 12, 10, 11, 2])
    assert level == 10 and [a.index for a in found] == [7] and found[0].direction == "low"
    assert detect([1, 2, 3])[1] == [], "short series are not judged"
    assert detect([4.0] * 10)[1] == []
    _, flat = detect([4.0] * 9 + [12.0])
    assert [a.index for a in flat] == [9]


def test_history_alternates_from_the_first_question():
    msgs = [
        ChatMessage(role="assistant", content="stray"),
        ChatMessage(role="user", content="a"),
        ChatMessage(role="user", content="b"),
        ChatMessage(role="assistant", content="c"),
        ChatMessage(role="user", content="d"),
    ]
    assert _history(msgs) == [
        {"role": "user", "content": "a\n\nb"},
        {"role": "assistant", "content": "c"},
        {"role": "user", "content": "d"},
    ]


def _signed_post(client: TestClient, path: str, body: dict[str, Any], extra: dict[str, str] | None = None):
    raw = json.dumps(body).encode()
    ts = int(time.time())
    return client.post(
        path,
        content=raw,
        headers={
            "content-type": "application/json",
            "x-internal-timestamp": str(ts),
            "x-internal-signature": sign(SECRET.encode(), ts, "POST", path, raw),
            **(extra or {}),
        },
    )


def test_endpoint_needs_a_signature_and_a_model(monkeypatch: pytest.MonkeyPatch):
    monkeypatch.setenv("INTELLIGENCE_INTERNAL_SECRET", SECRET)
    monkeypatch.setenv("INTELLIGENCE_ENV", "test")
    monkeypatch.delenv("ANTHROPIC_API_KEY", raising=False)
    monkeypatch.delenv("ANTHROPIC_AUTH_TOKEN", raising=False)
    from app.config import get_settings
    from app.main import create_app

    get_settings.cache_clear()
    body = json.loads(request().model_dump_json())
    plain = TestClient(create_app())
    assert plain.post("/internal/v1/assistant/chat", json=body).status_code == 401
    assert _signed_post(plain, "/internal/v1/assistant/status", {}).json() == {"available": False}
    # A key saved in the app arrives with the signed call and switches it on.
    keyed = {"x-anthropic-api-key": "sk-ant-test-key"}
    assert _signed_post(plain, "/internal/v1/assistant/status", {}, keyed).json() == {"available": True}
    r = _signed_post(plain, "/internal/v1/assistant/chat", body)
    assert r.status_code == 503 and r.json()["error"]["code"] == "unavailable"

    model = ScriptedModel([msg([{"type": "text", "text": "Hello Priya."}], "end_turn")])
    wired = TestClient(
        create_app(messages_api=model, core_transport=httpx2.MockTransport(MockCore().handler))
    )
    assert _signed_post(wired, "/internal/v1/assistant/status", {}).json() == {"available": True}
    r = _signed_post(wired, "/internal/v1/assistant/chat", body)
    assert r.status_code == 200 and r.json()["reply"] == "Hello Priya."
    bad = dict(body, messages=[{"role": "assistant", "content": "no question"}])
    assert _signed_post(wired, "/internal/v1/assistant/chat", bad).status_code == 422
