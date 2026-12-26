# Parity map — upstream RawRoute tests -> rawroute-rs slices

Upstream: rasyidrafi/rawroute@9e065d1c, 143 test files. Migration is proven
slice by slice against these behaviors, not by line count. Status:
[x] covered by Rust test, [~] partial, [ ] not yet.

## Slice 0/1 (now): passthrough + rules + budget core
- [x] tests/unit/gateway/stream-usage.test.ts (behavior: final usage event
  preserved byte-faithful) -> crates/rawroute-server/tests/passthrough.rs
- [x] tests/unit/gateway/prompt-cache.test.ts (prompt_cache_key untouched in
  body) -> passthrough.rs asserts upstream received identical body bytes
- [x] budget admission overshoot (tests/server/budget-routing.test.ts area;
  upstream reserveBudgetAdmission is non-atomic, ours is atomic = intentional
  divergence) -> rawroute-core concurrent_reservations_cannot_overshoot
- [x] routing weights/stickiness (tests/unit/model-resolution.test.ts,
  combo.test.ts, alias.test.ts areas) -> rawroute-rules route test +
  core script_cannot_invent_candidates
- [ ] packages/gateway-ai/.../request-transforms.test.ts — declarative ops
  (set/merge/append/prepend/filter, protected paths rejected) -> slice 2
- [ ] gateway/admission.test.ts — drain/shutdown semantics -> slice 2
- [ ] tests/retry.test.ts + retry-affinity — 24 dispatch cap, backoff,
  Retry-After, affinity -> slice 2/3

## Slice 2: auth + text gateway
tests/unit/auth.test.ts, workspace/repository + model-shares,
provider-credential-scheduler/transport/combo, api-key-rotation,
compatibility/normalize, model-compatibility, catalog-*, http.test.ts,
logging/request-logs, analytics/usage-* (projection, limits, metrics).

## Slice 3: DB ownership + Codex accounts
platform-database, local-db/store, identity-persistence, bootstrap,
codex-credentials(+migration), codex/login(+races), codex usage/reset/
subscription/model-discovery, response-state (continuations 30m/32MiB).

## Slice 4: realtime + storage + tools
codex/realtime/skydive/voice/speech/transcription, gateway/realtime-*,
realtime-relay, storage-* (protocol/signature/security/multipart/streams),
executor.test.ts, images.test.ts.

## Slice 5: console parity
tests/components/*, dashboard/*, budgets-view, aliases-view,
provider-navigation, dashboard-apps (upstream CI currently red on
dashboard page count 34 vs 35 — do not inherit that failure).

Rule: a slice merges only when its parity rows flip to [x] with Rust tests
named after the upstream behavior, exact-head CI green, Dot+Gemini >=95.
