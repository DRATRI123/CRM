#!/usr/bin/env python3
"""Load test for the CRM API — standard library only.

It signs up a throw-away user (or signs in with --email/--password), creates
a company, seeds leads, then drives a realistic mix of reads and writes from N worker
threads for a fixed time. It reports throughput, latency percentiles and the
error rate per scenario and fails (exit code 1) when a threshold is missed.

    python3 infra/loadtest/loadtest.py --base http://127.0.0.1:8080 \
        --concurrency 32 --duration 60 --seed 500

Point it at a staging stack, never at production: it creates data.
Registration is rate limited per IP (10 an hour), so reuse the printed user
across runs with --email/--password/--company. Access tokens live 15 minutes;
keep --duration below that. API keys are limited to 600 requests a minute.
"""

from __future__ import annotations

import argparse
import http.client
import json
import random
import statistics
import sys
import threading
import time
import uuid
from collections import defaultdict
from dataclasses import dataclass, field
from urllib.parse import urlsplit


@dataclass
class Client:
    """One keep-alive connection per worker."""

    base: str
    headers: dict[str, str]
    timeout: float = 30.0
    _conn: http.client.HTTPConnection | None = field(default=None, repr=False)

    def _connect(self) -> http.client.HTTPConnection:
        u = urlsplit(self.base)
        cls = http.client.HTTPSConnection if u.scheme == "https" else http.client.HTTPConnection
        return cls(u.hostname, u.port, timeout=self.timeout)

    def request(self, method: str, path: str, body: object | None = None, extra: dict[str, str] | None = None):
        data = None if body is None else json.dumps(body).encode()
        headers = {**self.headers, **(extra or {})}
        if data is not None:
            headers["content-type"] = "application/json"
        for attempt in (1, 2):
            if self._conn is None:
                self._conn = self._connect()
            try:
                self._conn.request(method, path, body=data, headers=headers)
                res = self._conn.getresponse()
                raw = res.read()
                return res.status, (json.loads(raw) if raw and raw[:1] in b"{[" else raw)
            except (http.client.HTTPException, ConnectionError, OSError):
                self._conn.close()
                self._conn = None
                if attempt == 2:
                    raise
        raise AssertionError("unreachable")


def setup(args) -> dict[str, str]:
    """Return the request headers: a signed-in user's session (the UI path) or an API key."""
    if args.api_key:
        if not args.company:
            sys.exit("--api-key needs --company")
        print(f"using the API key (limited to {600} requests a minute)", file=sys.stderr)
        return {"authorization": f"Bearer {args.api_key}", "x-company-id": args.company}
    anon = Client(args.base, {})
    if args.email:
        s, r = anon.request("POST", "/api/v1/auth/login", {"email": args.email, "password": args.password})
        if s != 200 or "access_token" not in r:
            sys.exit(f"login failed: {s} {r}")
    else:
        email = f"loadtest-{uuid.uuid4().hex[:10]}@example.test"
        password = "Load-test-" + uuid.uuid4().hex
        s, r = anon.request(
            "POST", "/api/v1/auth/register", {"email": email, "full_name": "Load Test", "password": password}
        )
        if s != 201:
            sys.exit(f"register failed: {s} {r}")
        print(f"registered {email} / {password}", file=sys.stderr)
    headers = {"authorization": f"Bearer {r['access_token']}"}
    company = args.company
    if not company:
        s, r = Client(args.base, headers).request(
            "POST", "/api/v1/companies", {"name": f"Load Test {uuid.uuid4().hex[:6]}"}
        )
        if s != 201:
            sys.exit(f"create company failed: {s} {r}")
        company = r["id"]
        print(f"created company {company}", file=sys.stderr)
    return {**headers, "x-company-id": company}


def seed(client: Client, n: int) -> list[str]:
    s, r = client.request("GET", "/api/v1/leads?per_page=100&status=all")
    ids = [x["id"] for x in r.get("data", [])] if s == 200 else []
    for i in range(max(0, n - len(ids))):
        s, r = client.request("POST", "/api/v1/leads", lead(i))
        if s != 201:
            sys.exit(f"seeding failed: {s} {r}")
        ids.append(r["id"])
    return ids


FIRST = ["Asha", "Ravi", "Meera", "Kiran", "Dev", "Nisha", "Arjun", "Priya", "Vikram", "Lata"]
LAST = ["Patel", "Shah", "Mehta", "Desai", "Joshi", "Rao", "Iyer", "Nair", "Gupta", "Kapoor"]
WORDS = ["Pat", "Sha", "Ra", "Me", "Jo", "ar", "ta"]


def lead(i: int) -> dict:
    first, last = random.choice(FIRST), random.choice(LAST)
    return {
        "full_name": f"{first} {last}",
        "email": f"{first.lower()}.{last.lower()}.{i}.{uuid.uuid4().hex[:6]}@example.test",
        "company_name": f"{last} Traders",
        "estimated_value": str(random.randint(5, 500) * 1000),
    }


# (name, weight, fn(client, ids) -> status)
def scenarios():
    return [
        ("leads.list", 35, lambda c, ids: c.request("GET", "/api/v1/leads?per_page=25")[0]),
        ("leads.search", 15, lambda c, ids: c.request("GET", f"/api/v1/leads?q={random.choice(WORDS)}&per_page=25")[0]),
        ("leads.get", 20, lambda c, ids: c.request("GET", f"/api/v1/leads/{random.choice(ids)}")[0]),
        ("customers.list", 10, lambda c, ids: c.request("GET", "/api/v1/customers?per_page=25")[0]),
        ("tasks.list", 5, lambda c, ids: c.request("GET", "/api/v1/tasks?per_page=25")[0]),
        (
            "leads.create",
            10,
            lambda c, ids: c.request(
                "POST", "/api/v1/leads", lead(random.randint(0, 10**6)), {"idempotency-key": uuid.uuid4().hex}
            )[0],
        ),
        ("notifications", 5, lambda c, ids: c.request("GET", "/api/v1/notifications?per_page=20")[0]),
    ]


def pct(sorted_ms: list[float], p: float) -> float:
    if not sorted_ms:
        return 0.0
    k = min(len(sorted_ms) - 1, max(0, round(p / 100 * len(sorted_ms)) - 1))
    return sorted_ms[k]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--base", default="http://127.0.0.1:8080")
    ap.add_argument("--concurrency", type=int, default=16)
    ap.add_argument("--duration", type=float, default=30, help="seconds")
    ap.add_argument("--seed", type=int, default=300, help="leads to have before the run")
    ap.add_argument("--email", help="sign in as this user instead of registering one")
    ap.add_argument("--password")
    ap.add_argument("--company", help="use this company instead of creating one")
    ap.add_argument("--api-key", help="send requests with this key (600 a minute) instead of a session")
    ap.add_argument("--p95-ms", type=float, default=300)
    ap.add_argument("--p99-ms", type=float, default=1000)
    ap.add_argument("--max-error-rate", type=float, default=0.01)
    ap.add_argument("--json", help="also write the results to this file")
    args = ap.parse_args()

    headers = setup(args)
    ids = seed(Client(args.base, headers), args.seed)
    if not ids:
        sys.exit("no leads to read")

    table = scenarios()
    names = [s[0] for s in table]
    weights = [s[1] for s in table]
    fns = {s[0]: s[2] for s in table}
    lock = threading.Lock()
    lat: dict[str, list[float]] = defaultdict(list)
    errs: dict[str, int] = defaultdict(int)
    codes: dict[int, int] = defaultdict(int)
    stop = time.monotonic() + args.duration

    def worker():
        c = Client(args.base, headers)
        local_lat, local_err, local_codes = defaultdict(list), defaultdict(int), defaultdict(int)
        while time.monotonic() < stop:
            name = random.choices(names, weights)[0]
            t0 = time.perf_counter()
            try:
                status = fns[name](c, ids)
            except Exception:  # noqa: BLE001 — a transport failure counts as an error
                status = 0
            local_lat[name].append((time.perf_counter() - t0) * 1000)
            local_codes[status] += 1
            if not 200 <= status < 300:
                local_err[name] += 1
        with lock:
            for k, v in local_lat.items():
                lat[k].extend(v)
            for k, v in local_err.items():
                errs[k] += v
            for k, v in local_codes.items():
                codes[k] += v

    started = time.monotonic()
    threads = [threading.Thread(target=worker, daemon=True) for _ in range(args.concurrency)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    elapsed = time.monotonic() - started

    rows, all_ms, total_err = [], [], 0
    for name in names:
        ms = sorted(lat.get(name, []))
        all_ms.extend(ms)
        total_err += errs.get(name, 0)
        if ms:
            rows.append(
                {
                    "scenario": name,
                    "requests": len(ms),
                    "errors": errs.get(name, 0),
                    "p50_ms": round(pct(ms, 50), 1),
                    "p95_ms": round(pct(ms, 95), 1),
                    "p99_ms": round(pct(ms, 99), 1),
                    "mean_ms": round(statistics.fmean(ms), 1),
                }
            )
    all_ms.sort()
    total = len(all_ms)
    summary = {
        "concurrency": args.concurrency,
        "seconds": round(elapsed, 1),
        "requests": total,
        "rps": round(total / elapsed, 1) if elapsed else 0,
        "error_rate": round(total_err / total, 4) if total else 1,
        "p50_ms": round(pct(all_ms, 50), 1),
        "p95_ms": round(pct(all_ms, 95), 1),
        "p99_ms": round(pct(all_ms, 99), 1),
        "status_codes": {str(k): v for k, v in sorted(codes.items())},
    }

    print(f"\n{'scenario':<16}{'reqs':>8}{'errs':>6}{'p50':>9}{'p95':>9}{'p99':>9}{'mean':>9}")
    for r in rows:
        print(
            f"{r['scenario']:<16}{r['requests']:>8}{r['errors']:>6}{r['p50_ms']:>9}{r['p95_ms']:>9}"
            f"{r['p99_ms']:>9}{r['mean_ms']:>9}"
        )
    print(f"\n{total} requests in {summary['seconds']}s = {summary['rps']} req/s at concurrency {args.concurrency}")
    print(
        f"p50 {summary['p50_ms']} ms · p95 {summary['p95_ms']} ms · p99 {summary['p99_ms']} ms · "
        f"errors {summary['error_rate']:.2%} · codes {summary['status_codes']}"
    )

    failures = []
    if summary["p95_ms"] > args.p95_ms:
        failures.append(f"p95 {summary['p95_ms']} ms > {args.p95_ms} ms")
    if summary["p99_ms"] > args.p99_ms:
        failures.append(f"p99 {summary['p99_ms']} ms > {args.p99_ms} ms")
    if summary["error_rate"] > args.max_error_rate:
        failures.append(f"error rate {summary['error_rate']:.2%} > {args.max_error_rate:.2%}")
    if args.json:
        with open(args.json, "w") as f:
            json.dump({"summary": summary, "scenarios": rows, "failures": failures}, f, indent=2)
    if failures:
        print("FAIL: " + "; ".join(failures))
        return 1
    print("PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
