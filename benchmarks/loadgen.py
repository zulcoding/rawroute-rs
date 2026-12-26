#!/usr/bin/env python3
"""Concurrent loadgen: POST /v1/responses, report latency percentiles.
Usage: loadgen.py <base_url> <requests> <concurrency>"""
import concurrent.futures, json, statistics, sys, time, urllib.request

def one(base):
    req = urllib.request.Request(base + "/v1/responses",
        data=json.dumps({"model": "gpt-6.2-sol", "input": "bench", "stream": True}).encode(),
        headers={"content-type": "application/json", "authorization": "Bearer bench"})
    t0 = time.perf_counter()
    with urllib.request.urlopen(req, timeout=30) as r:
        data = r.read()
    assert b"response.completed" in data, data[:200]
    return (time.perf_counter() - t0) * 1000

def pct(xs, p):
    xs = sorted(xs); return xs[min(len(xs) - 1, int(len(xs) * p / 100))]

if __name__ == "__main__":
    base, n, c = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    t0 = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(c) as ex:
        lat = list(ex.map(lambda _: one(base), range(n)))
    wall = time.perf_counter() - t0
    print(json.dumps({"base": base, "n": n, "concurrency": c,
        "rps": round(n / wall, 1), "p50_ms": round(pct(lat, 50), 3),
        "p95_ms": round(pct(lat, 95), 3), "p99_ms": round(pct(lat, 99), 3),
        "max_ms": round(max(lat), 3), "mean_ms": round(statistics.mean(lat), 3)}))
