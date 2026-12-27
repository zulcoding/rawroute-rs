# RawRoute benchmark — let the benchmark decide

Source: Sol High branch 2026-12-27 (Bun 1.5 AOT). Execution was BLOCKED in
that environment; this repo owns execution. No fabricated results: estimates
and hypotheses stay labeled, raw tables only from runs.

## Candidates
- A0 existing RawRoute Bun 1.4 (baseline) · A1 Bun 1.5 JIT · A2 Bun 1.5 AOT
- B1 Bun AOT + Rust N-API · B2 Bun AOT + coarse-grained Rust N-API
- C0 native Rust, no WASM (ceiling) · C1 Rust + Wasmtime policies
- Current repo = C0/C1 track with QuickJS dynamic rules (path D) first.

Bun AOT published (not RawRoute): Express startup 22.4ms AOT vs 77.8ms JIT,
peak mem 53 vs 88 MiB, warm throughput AOT ~89 (JIT=100) — startup/memory win,
sustained throughput not guaranteed. AOT experimental.

## Decision rules
- Bun AOT meets every gate -> retain TypeScript architecture.
- Rust N-API fixes remaining bottlenecks -> Option B.
- Option C >=30% lower CPU or >=25% lower p99 at same throughput -> Option C.
- WASM overhead excessive -> native decision tables + WASM for complex only.

## Gates (targets)
Gateway overhead p99 <=2ms, p99.9 <=5ms; simple policy p99 <=100us;
complex policy p99 <=500us; added streaming jitter p99 <=1ms; 60+min streams;
protocol fidelity 100%; lost durable ledger records 0; retry after partial
delivery 0; DuckDB-induced p99 degradation <=10% (DuckDB optional, never in
request/settlement path).

## Workloads
W01 HTTP passthrough, W02 SSE passthrough, W03 SSE usage extraction,
W04 OpenAI<->Anthropic translation, W05 bodies 8KB-1MB, W06 routing
10-10,000 accounts, W07 complex policy, W08 SQLite ledger writes
(WAL, synchronous=FULL, batch 1/32/128/512, flush 5/20/100ms),
W09 DuckDB interference D0-D4, W10 60min reasoning streams,
W11 policy replacement under load, W12 cancellation/backpressure,
W13 provider failure/retries, W14 24h soak.
Boundary micro P01-P09: JIT/AOT fn, N-API scalar/buffer/batched,
native Rust, Wasmtime typed/linear-memory/JSON.

## Protocol
Deterministic mock provider, no real AI provider. Warm-up >=60s, measure
>=180s, >=5 reps, seeded randomized order, CPU affinity, separate loadgen
cores/host, release builds, SHA-256-pinned fixtures, raw JSONL + histograms,
open-loop load (no coordinated omission). Record CPU/req, RSS, p50/p95/p99/
p99.9, TTFT, throughput, jitter, allocations, GC, connection reuse,
boundary-crossing cost. Exact versions/hardware/commands in every report.

## Harness in this repo
benchmarks/mock_upstream.py — deterministic Responses SSE mock.
benchmarks/loadgen.py — open-loop-ish concurrent load, latency percentiles.
Slice 0 measures C-track passthrough overhead vs direct-to-mock.

## Results log

### 2026-12-27 Mia Bun lane (evidence e0d88060)
- A2 Bun 1.5 AOT: startup 7.69ms, peak RSS 23.9-24.5MiB, c1 overhead +0.30ms (best, suggestive)
- A1 Bun 1.5 JIT: startup 9.42ms, peak RSS 29.5-30.9MiB
- A0 Bun 1.4: startup 10.29ms, peak RSS 29.8-32.2MiB
- Concurrency >=10 fixture-bound (mock/loadgen), not gate-deciding.
- Rust lane CI smoke same day: rules avg 5.5us, passthrough overhead p50 +0.32ms c10.
- Reading: AOT startup/RSS clearly better than JIT/1.4; per-request overhead
  Bun AOT vs Rust indistinguishable at this harness quality. B-vs-C decision
  needs Slice 0 proper off-box benchmark (async loadgen, separate cores,
  warm-up/reps per protocol above). No stack pivot on smoke numbers.

### 2026-12-27 varza Rust lane (head c2d3e74, rustc 1.101.0, EPYC 9D25 4-core/7.8GiB)
- Loadgen n=2000, warm-up 500@c20, 3 reps interleaved, mock backlog512 wrapper
  (stock mock backlog=5 resets at c50/c100; repo file unchanged).
- c10 direct rps 883 p50 5.560ms -> via rps 699 p50 6.714ms (dp50 +1.15ms)
- c50 direct p50 36.4ms -> via 72.0ms; c100 direct p50 83.7 -> via 111.5ms
- Server RSS ~11MiB after load. QuickJS rules avg 13.7-17.8us (3 runs).
- Caveat: mock+loadgen+server one 4-core VM, Python harness dominates;
  p99<=2ms gate neither proven nor refuted. Not full BENCHMARK.md protocol.
- Mia verdict same day: GO Bun 1.5 AOT now for easy update, Rust later
  option; final call after Slice 0 proper off-box bench.
