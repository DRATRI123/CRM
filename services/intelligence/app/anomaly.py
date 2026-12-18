"""Anomaly detection for business time series.

A point is unusual when it sits far from the series' typical level, measured
robustly (median and median absolute deviation), so one spike cannot hide
another. Seasonality is not modelled: callers pass a single grain (days,
weeks or months) and short series are left alone rather than guessed at.
"""

from __future__ import annotations

from dataclasses import dataclass
from statistics import median

# 0.6745 scales MAD to a standard deviation for normal data (Iglewicz & Hoaglin).
_MAD_SCALE = 0.6745
DEFAULT_THRESHOLD = 3.5
MIN_POINTS = 6


@dataclass(frozen=True)
class Anomaly:
    index: int
    value: float
    expected: float
    score: float
    direction: str  # "high" or "low"


def detect(values: list[float], threshold: float = DEFAULT_THRESHOLD) -> tuple[float, list[Anomaly]]:
    """Return (typical level, unusual points), most unusual first."""
    if len(values) < MIN_POINTS:
        return (median(values) if values else 0.0, [])
    level = median(values)
    mad = median(abs(v - level) for v in values)
    if mad == 0:
        # Flat series: anything different from the usual value stands out,
        # scored by its distance relative to the level itself.
        scale = abs(level) or 1.0
        found = [
            Anomaly(i, v, level, abs(v - level) / scale * 10, "high" if v > level else "low")
            for i, v in enumerate(values)
            if v != level
        ]
        # Only flag rare departures from a flat line.
        if len(found) > len(values) // 4:
            return (level, [])
        return (level, sorted(found, key=lambda a: -a.score))
    found = []
    for i, v in enumerate(values):
        score = _MAD_SCALE * abs(v - level) / mad
        if score >= threshold:
            found.append(Anomaly(i, v, level, round(score, 2), "high" if v > level else "low"))
    return (level, sorted(found, key=lambda a: -a.score))
