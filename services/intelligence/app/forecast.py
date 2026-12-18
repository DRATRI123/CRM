"""Short-horizon forecasting of monthly business series.

Holt's linear exponential smoothing with a damped trend: the smoothing
parameters are chosen by grid search on one-step-ahead squared error over
the history, and prediction intervals widen with the horizon from the
residual spread. Pure Python: series are short (months), so no numeric
libraries are needed.
"""

from __future__ import annotations

import math
from dataclasses import dataclass

from pydantic import BaseModel, Field, field_validator

Z95 = 1.959964


class ForecastRequest(BaseModel):
    series: list[float] = Field(..., min_length=3, max_length=240)
    horizon: int = Field(3, ge=1, le=24)

    @field_validator("series")
    @classmethod
    def _finite(cls, v: list[float]) -> list[float]:
        if any(not math.isfinite(x) for x in v):
            raise ValueError("series values must be finite numbers")
        return v


class ForecastPoint(BaseModel):
    step: int
    value: float
    lower: float
    upper: float


class ForecastResponse(BaseModel):
    method: str
    alpha: float | None = None
    beta: float | None = None
    phi: float | None = None
    mape: float | None = None
    points: list[ForecastPoint]


@dataclass
class _Fit:
    sse: float
    alpha: float
    beta: float
    phi: float
    level: float
    trend: float
    errors: list[float]
    fitted: list[float]


def _holt(series: list[float], alpha: float, beta: float, phi: float) -> _Fit:
    level = series[0]
    trend = series[1] - series[0]
    errors: list[float] = []
    fitted: list[float] = []
    for x in series[1:]:
        pred = level + phi * trend
        fitted.append(pred)
        errors.append(x - pred)
        new_level = alpha * x + (1 - alpha) * (level + phi * trend)
        trend = beta * (new_level - level) + (1 - beta) * phi * trend
        level = new_level
    return _Fit(sum(e * e for e in errors), alpha, beta, phi, level, trend, errors, fitted)


def _grid() -> list[tuple[float, float, float]]:
    steps = [i / 10 for i in range(1, 10)]
    return [(a, b, p) for a in steps for b in steps if b <= a for p in (0.8, 0.9, 0.98)]


def _mape(series: list[float], fitted: list[float]) -> float | None:
    pairs = [(x, f) for x, f in zip(series[1:], fitted, strict=True) if x != 0]
    if not pairs:
        return None
    return round(100 * sum(abs((x - f) / x) for x, f in pairs) / len(pairs), 1)


def forecast(series: list[float], horizon: int) -> ForecastResponse:
    nonneg = all(x >= 0 for x in series)
    clamp = (lambda v: max(0.0, v)) if nonneg else (lambda v: v)
    if len(set(series)) == 1:
        # A flat history: the honest projection is the same value, with no spread.
        v = series[0]
        return ForecastResponse(
            method="flat",
            mape=0.0 if v != 0 else None,
            points=[ForecastPoint(step=h, value=v, lower=v, upper=v) for h in range(1, horizon + 1)],
        )
    if len(series) < 4:
        # Too short to fit a trend: the mean, with the spread of the history.
        mean = sum(series) / len(series)
        sd = math.sqrt(sum((x - mean) ** 2 for x in series) / (len(series) - 1))
        return ForecastResponse(
            method="mean",
            points=[
                ForecastPoint(
                    step=h,
                    value=round(mean, 2),
                    lower=round(clamp(mean - Z95 * sd), 2),
                    upper=round(mean + Z95 * sd, 2),
                )
                for h in range(1, horizon + 1)
            ],
        )
    best = min((_holt(series, a, b, p) for a, b, p in _grid()), key=lambda f: f.sse)
    n = len(best.errors)
    sigma = math.sqrt(best.sse / max(1, n - 2))
    points = []
    damp = 0.0
    for h in range(1, horizon + 1):
        damp += best.phi**h
        value = best.level + damp * best.trend
        # Variance of the h-step error for damped Holt, approximated by its leading terms.
        var_factor = 1 + sum((best.alpha * (1 + best.beta * j)) ** 2 for j in range(1, h))
        half = Z95 * sigma * math.sqrt(var_factor)
        points.append(
            ForecastPoint(
                step=h,
                value=round(clamp(value), 2),
                lower=round(clamp(value - half), 2),
                upper=round(clamp(value + half), 2),
            )
        )
    return ForecastResponse(
        method="holt_damped",
        alpha=best.alpha,
        beta=best.beta,
        phi=best.phi,
        mape=_mape(series, best.fitted),
        points=points,
    )
