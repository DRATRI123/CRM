import json
import time

from app.forecast import forecast
from app.internal_auth import sign

from .conftest import SECRET


def test_linear_growth_is_continued():
    series = [100.0 + 10 * i for i in range(12)]
    r = forecast(series, 3)
    assert r.method == "holt_damped"
    assert [p.step for p in r.points] == [1, 2, 3]
    # Next values sit near the line (220, 230, 240), damped slightly below it.
    for p, expected in zip(r.points, (220, 230, 240), strict=True):
        assert expected - 15 <= p.value <= expected + 1
        assert p.lower <= p.value <= p.upper
    assert r.mape is not None and r.mape < 2


def test_intervals_widen_and_never_go_negative_for_counts():
    series = [3, 0, 5, 1, 4, 0, 6, 2, 1, 0, 3, 2]
    r = forecast([float(x) for x in series], 6)
    widths = [p.upper - p.lower for p in r.points]
    assert widths == sorted(widths)
    assert all(p.lower >= 0 and p.value >= 0 for p in r.points)


def test_short_and_flat_series():
    r = forecast([10.0, 20.0, 30.0], 2)
    assert r.method == "mean"
    assert r.points[0].value == 20.0 and r.points[0].lower < 20 < r.points[0].upper
    flat = forecast([5.0] * 6, 2)
    assert flat.method == "flat"
    assert all(p.value == p.lower == p.upper == 5.0 for p in flat.points)


def _signed(client, body: dict):
    raw = json.dumps(body).encode()
    ts = int(time.time())
    headers = {
        "content-type": "application/json",
        "x-internal-timestamp": str(ts),
        "x-internal-signature": sign(SECRET.encode(), ts, "POST", "/internal/v1/forecast", raw),
    }
    return client.post("/internal/v1/forecast", content=raw, headers=headers)


def test_forecast_endpoint_is_signed_and_validated(client):
    assert client.post("/internal/v1/forecast", json={"series": [1, 2, 3]}).status_code == 401
    ok = _signed(client, {"series": [12, 15, 14, 18, 21, 19, 24], "horizon": 3})
    assert ok.status_code == 200
    body = ok.json()
    assert body["method"] == "holt_damped" and len(body["points"]) == 3
    assert _signed(client, {"series": [1, 2], "horizon": 3}).status_code == 422
    assert _signed(client, {"series": [1, 2, 3], "horizon": 99}).status_code == 422
