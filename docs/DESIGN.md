# RawRoute → Rust + script rules — design (2026-12-27)

Status: design only. No code/publish/deploy without Rizky GO.
Dot/Gemini mailbox review: NOT sent yet — mailbox down 2026-12-27 00:2x WIB
(`mailbox_cli.py ping` SSH banner timeout; mailbox.halotec.my.id unreachable).
Send full-context review when mailbox recovers; anti-duplicate: none sent.
Source inventoried: `rasyidrafi/rawroute@9e065d1c` (same commit live on Oracle
`ccs.rizeva.my.id`, verified `/api/live` ok 2026-12-27 00:2x WIB) +
`rawroute-deployment@e1af8521`. Local clones: `research/`.

## 1. What RawRoute is today (verified from repo)

- One Bun 1.4.2 process + one SQLite DB (`/data/rawroute.sqlite`), React console
  served by the same process. ~74k lines TS/TSX total, ~24.5k of it tests.
  Server side ≈ 28.6k lines: gateway-ai 24.4k, platform 2.1k, gateway-storage
  (S3) 1.4k, gateway-tools (Executor) 0.3k, observability 0.4k. Web/UI ≈ 14k.
- Owners with a strict DAG (console → gateways → platform → observability/UI):
  console, gateway-ai, gateway-tools, gateway-storage, platform, observability, UI.
- 55 gateway-ai routes + platform/tools/storage/console routes. Surfaces:
  - Gateway: `/v1/*` (OpenAI-compatible), `/openai/v1/*`, `/v1beta/*` (Gemini),
    `/backend-api/codex/*`, `/model/info`. Chat/Responses, streaming SSE,
    gateway-owned Responses continuations, prompt-cache keys, request transforms,
    retry/fallback, provider-credential scheduler (rotation), combos, aliases,
    model shares with conditions.
  - Codex OAuth accounts: device login, usage/reset radar, auto-redeem, voice
    preference; realtime (WebSocket + WebRTC SDP, client_secrets, hangup,
    per-account reservation, force-stop/retry in admin), Codex Live, Skydive
    (experimental, via vendored Rosetta fork `vendor/rosetta-ai`, branch `rawroute`),
    audio transcription/speech, image generation (unmetered).
  - Admin/workspace: admin password auth (scrypt, HMAC session, forced first
    change from `123456`), workspaces, gateway API keys (+rotate), providers +
    provider API keys (reorder/account), model catalog/pricing (catalog/custom/
    tier multiplier, pricing jobs), budgets (window/bypass/unlimited/beyond-limits),
    limits, usage analytics + request logs, public dashboard/usage.
  - Optional: Executor tools gateway, S3 Storage Gateway (own listener :9000,
    encrypted persistent key beside DB).
- Persistence: document store inside SQLite — `rawroute_documents(path,
  collection_path, document_id, data JSON, updated_at)` + indexes, plus typed
  projection tables (`usage_buckets`, schema markers, `storage_records`).
  Collections include providers, models, apiKeys, budgets/budgetWindows,
  combos, aliases, codexCredentials, usageEvents, modelPricingJobs, workspaces,
  routing revisions, audit. One connection, serialized transaction queue.
  Provider credentials live in DB documents (no envelope encryption found;
  storage gateway has its own encryption key) — the DB file is a secret.
- Deployment: Docker image `rasyidrafi/rawroute` (amd64 published; Oracle arm64
  built locally), Compose + Caddy in deployment repo, bridge sidecar for catalog.
  Known pain from memory: ~270s gateway cutoff seen on Astra Max via Halotec CCS;
  Halotec copy down since 2026-12-26 23:00 WIB, Oracle copy is fresh/empty-ish.

Implication: this is a big, behavior-dense system. A blind rewrite loses the
24.5k lines of tests' worth of edge cases (Codex OAuth races, realtime
reservations, budget ledger, streaming usage). Strangler migration, parity
checklist driven, is the only sane path.

## 2. Script language decision

Rules are **pure decisions**: host pre-fetches context (workspace, key, model,
candidate providers/accounts with health/quota, budget state, usage, request
metadata) → script returns a decision (allow/deny, ordered/filtered candidates,
allowlisted transforms, price multiplier within caps). No script IO needed.
That makes async support a non-requirement and sandbox + familiarity decisive.

| Engine | Lang | Sandbox/limits | Hot reload | Fit |
|---|---|---|---|---|
| **rquickjs (QuickJS-NG)** | JS ES2020+ | Default-deny (nothing registered = no fs/net); memory limit, interrupt handler (wall-clock), stack limit | Re-eval source, atomic swap | **Recommended.** Rizky + agents write JS/TS best; JSON-native; async available later; ~1MB class binary. C dep cross-compiles arm64/x86 via cc. API still moving (0.15 breaking) → pin version. Regex/JSON.parse can overshoot interrupt → cap input sizes. |
| Rhai | JS+Rust-like, dynamic | Pure Rust, strongest in-process safety story, max-operations/size/call limits, AST cache | Compile AST, swap | Runner-up. Sync only (fine here), but a new language for Rizky/agents, weaker string/JSON ergonomics, no types. Pick if pure-Rust/no-C is a hard requirement. |
| Rune | Rust-like dynamic, async | Instruction budgets/memory limits, but own site: not yet safe for untrusted code; 0.14 early, compiler can miscompile | Built-in | Reject for a gateway that holds provider keys. |
| mlua (Luau) | Lua + types | Excellent: sandbox mode, memory limit, interrupt/yield, async via coroutines | Re-load chunk | Technically strong, but Lua syntax/1-indexing/JSON awkwardness vs Rizky's JS/TS fluency. |
| Boa | JS, pure Rust | Instruction counter; conformance/perf weaker, bigger binary | Re-eval | Only if JS + pure-Rust both mandatory; QuickJS is better JS. |
| Starlark (starlark-rust) | Python-like config | Deterministic, no IO by design; tick/heap limits not hard guarantees; API explicitly unstable, ~115 crates | Re-eval | Great for config, poor for transforms/bispro logic; unfamiliar. |
| WASM (wasmtime + WIT) | Any, typed | Strongest isolation, fuel/epoch + memory caps | Swap component | Overkill now: compile step per rule edit kills "easy change"; TS→component still experimental. Keep as future untrusted-plugin tier. |

**Decision: QuickJS via `rquickjs` (pinned), plain JS rule files + a shipped
`rules.d.ts`** so editors/agents type-check rules; Rust validates every decision
with serde against a strict schema. Optional later: erasable-syntax TS stripped
at load (oxc) — not in slice 0, avoid the extra dependency until proven needed.

### Rule engine design (safety invariants)

- Scripts are admin-trusted (same trust as config) but still sandboxed:
  no fs/net/env/process/import/require; strip `eval`/`Function`; host functions
  only `log()`, `hash()`, `glob()`. Limits: 16MB heap, 512KB stack,
  interrupt at 25ms, input/output JSON size caps. Eval budget target p99 < 5ms.
- **No secrets in context.** Candidates carry ids/provider/model/health/quota —
  never API keys or OAuth tokens. Script can only reorder/filter candidates the
  host offered; it cannot invent a provider, key, or account.
- **Host enforces money.** Script returns multiplier/addon within host caps;
  ledger math stays in Rust in integer micro-units. Budget hard caps cannot be
  raised by script. Deny is always honored; allow never overrides auth/budget.
- Determinism: host passes `ctx.now` and a request hash; weighted routing uses
  `hash(ctx.requestId)` instead of `Math.random` so decisions are reproducible
  and shadow-diffable.
- Hot reload: rules dir watch + admin API upload → parse/compile check + dry-run
  against fixture contexts → atomic swap `Arc<RuleSet>` (version + sha256 logged
  in request log/audit) → previous version retained for one-click rollback.
  Shadow mode: evaluate new rules beside live, log decision diffs, no effect.
- Execution: small pool of worker threads, each owning a QuickJS runtime/context
  per ruleset version (contexts are not shared across threads); channel in/out.
- Performance reality: QuickJS compiles source to bytecode once at load (not
  re-parsed per request) but has no JIT, so heavy JS runs roughly 10–30× slower
  than V8. That does not matter for rule hooks: filter/sort a handful of
  candidates + arithmetic is tens-to-hundreds of microseconds, once per request
  (never per token/SSE chunk), against upstream latency of seconds. Even at
  0.5ms CPU per eval, one core sustains ~2,000 rule evals/sec. The design keeps
  scripts away from heavy work: metadata-only context (no whole-prompt JSON
  transforms in script; allowlisted field transforms execute in Rust), input
  size caps, 25ms interrupt. Slice 0 must bench realistic + worst-case rules on
  arm64/x86 with a p99 < 5ms gate; if it fails, fall back to mlua/Luau or
  deno_core/V8 (much larger binary) before committing.
- Hooks (bispro surface): `route(ctx)` provider/fallback order + model mapping,
  `admit(ctx)` quota/rate-limit/budget soft rules, `transform(ctx)` allowlisted
  request fields (temperature cap, max_tokens, headers, system prompt suffix),
  `price(ctx)` multiplier/tier, `account(ctx)` rotation/reservation preference,
  `retry(ctx, failure)` retry-or-next-candidate policy. Each hook optional;
  missing hook = current built-in behavior (rules layer over defaults, never
  replace safety defaults).

Example:

```js
// rules/routing.js — hot-reloaded, no recompile
export function route(ctx) {
  if (ctx.model.startsWith("gpt-") && ctx.workspace.plan === "free")
    return { candidates: ctx.candidates.filter(c => c.tier === "standard"),
             model: "gpt-5-mini" };
  // cheapest healthy first, Codex accounts last during peak
  const peak = ctx.now.hour >= 19 && ctx.now.hour < 23;
  return { candidates: [...ctx.candidates].sort((a, b) =>
    (peak && a.kind === "codex") - (peak && b.kind === "codex") ||
    a.costPer1k - b.costPer1k) };
}
export function price(ctx) {
  return { multiplier: ctx.workspace.plan === "pro" ? 0.9 : 1.0 };
}
```

## 3. Rust architecture

Cargo workspace, one binary (plus static console assets embedded/served):

- `rawroute-core` — domain types, config, errors, money (integer micro-units).
- `rawroute-store` — rusqlite (bundled SQLite), single-writer actor queue
  (mirrors today's serialized transactions), document-store compat layer over
  the **same** `rawroute_documents` schema first; typed tables only via later
  offline migrations. WAL, busy_timeout, backup = file copy with writer stopped
  or `VACUUM INTO`.
- `rawroute-rules` — rquickjs pool, hooks, hot reload, shadow diff, audit.
- `rawroute-gateway` — axum + tokio; `/v1`, `/openai/v1`, `/v1beta`,
  `/backend-api/codex` proxying; reqwest upstream with per-route timeouts
  (fix the 270s cutoff class: configurable idle/total timeouts, SSE heartbeat
  passthrough, no buffering); streaming usage accounting; retry/fallback;
  admission (budgets/limits) before upstream, settlement after.
- `rawroute-providers` — API-key providers, model catalog/pricing import,
  Codex OAuth (device flow, token refresh, usage/reset), credential scheduler.
- `rawroute-admin` — admin/workspace API parity for the existing React console.
- `rawroute-realtime` — WS proxy, WebRTC SDP exchange, reservations, hangup
  (last; Rosetta-dependent pieces stay on Bun sidecar until ported).
- `rawroute-storage` / `rawroute-tools` — S3 gateway / Executor (last, optional).
- Console: **keep the React/TS console**, build static assets, Rust serves them.
  Rewriting 14k lines of UI buys nothing. Admin API contract is the parity seam.

Deployment: multi-arch (arm64 Oracle + x86 VPS) Docker image from CI
(cross-compile or buildx), same `/data` volume contract, `/api/live` health,
Caddy/NPM in front unchanged. Binary + assets ≈ tens of MB vs Bun image.

## 4. Migration plan (strangler, proxy-first)

Never two writers on one DB. Bun owns the DB until the ownership flip (phase 3);
Rust starts as front door + shadow.

- **Slice 0 — spike (GO needed):** axum front door proxying everything to Bun
  (SSE/WS passthrough proven), rusqlite read-only open of a DB copy, rquickjs
  rule eval + hot reload + bench on arm64/x86, golden parity harness reusing
  TS fixtures. Exit: proxy overhead + rule p99 measured, DB read compat proven.
- **Phase 1 — rules in shadow:** Rust evaluates routing/admit/price rules on
  live-shaped traffic (mirrored metadata, no secrets), diffs vs Bun decisions
  logged. Exit: bispro rules expressible, diffs explained.
- **Phase 2 — text gateway:** auth (workspace keys), model resolution/combos/
  aliases/shares, API-key providers, OpenAI chat/responses + Anthropic/Gemini
  translation subset, fallback/retry, budgets/limits, usage + request logs.
  Config read via Bun internal API/cache; writes still Bun. Exit: parity tests
  green on migrated routes, canary workspace on Rust path.
- **Phase 3 — DB ownership flip:** maintenance window, Rust takes the SQLite
  file (same schema), admin API parity for migrated domains, console served by
  Rust; Bun becomes sidecar for Codex/realtime/storage only, calling Rust
  internal API. Rollback = flip back (schema unchanged). Exit: Oracle cutover
  with backup/restore drill proven.
- **Phase 4 — Codex accounts:** OAuth device login, rotation/reservation,
  usage/reset radar/auto-redeem, images/audio. Exit: no Bun in account path.
- **Phase 5 — realtime + storage + tools:** WS/WebRTC, hangup/force-stop,
  S3 gateway, Executor. Retire Bun sidecar + Rosetta fork dependency (or keep
  Rosetta as a pinned sidecar if Skydive stays experimental).
- **Phase 6 — hardening:** typed-table migrations (usage/request logs),
  envelope encryption for provider credentials, multi-arch release images,
  load/soak test, docs.

Parity checklist (each phase gates on its slice): auth/session/password-change,
workspace isolation, key rotate/revoke, provider CRUD + reorder, catalog refresh,
pricing tiers/jobs, budgets (window/bypass/unlimited/beyond-limits), limits,
combos/aliases/shares, streaming + non-streaming usage accounting, Responses
continuations, prompt-cache keys, request-log grouping, Codex login races,
realtime reservation/hangup/retry, public dashboard, audit + operational logs,
storage S3 sigv4, executor proxy, backup/restore, arm64+x86 images.

Testing/gates: port TS tests as golden fixtures per route group; contract tests
against Bun responses (record/replay, secrets redacted); rule-engine fuzz +
limit tests (infinite loop, memory bomb, regex bomb); Dot+Gemini gate 95 per PR,
exact-head CI, auto-merge per standing rule; deploy/publish = Rizky GO.

## 5. Effort / risk (estimate, agent-assisted lanes)

- Slice 0 spike: 2–3 days. Phase 1–2 (rules + text gateway): 2–4 weeks.
  Full parity incl. Codex/realtime/storage: 6–10 weeks part-time with parallel
  lanes; calendar depends on review gates, not typing speed.
- Biggest risks: Rosetta protocol edge cases (Anthropic/Gemini/Codex quirks),
  undocumented Codex OAuth/realtime behavior, streaming usage/billing
  correctness, budget ledger races. Mitigation: strangler + golden tests +
  canary workspace; realtime/storage last and optional.
- Honest benefit check: upstream latency dominates, so Rust is not mainly a
  speed play. Wins are footprint (Oracle arm64), timeout/concurrency control,
  single-binary ops, and **hot-reloadable JS bispro rules** — the actual ask.
  If rules alone were the goal, embedding QuickJS in Bun would be cheaper;
  Rust pays off if RawRoute becomes long-lived infra.

## 6. Open decisions for Rizky

1. GO slice 0 spike (proxy + rusqlite read + rquickjs bench) — recommended.
2. Rule language: QuickJS/JS (recommended) vs Rhai (pure Rust).
3. Scope: full parity incl. S3 storage + Executor, or AI gateway only first?
4. Repo: new repo (e.g. `zulcoding/rawroute-rs`) vs fork of rasyidrafi/rawroute?
   License note: upstream repo has no license file — check before publishing ours.

## 7. Fast + ACP/Pi friendly (Rizky 2026-12-27)

### Hot path rules (gateway overhead target: <2ms p99 excl. upstream/rule)

- Stream passthrough: forward SSE/WS bytes as they arrive; parse only the
  usage tail. Never buffer, re-serialize, or gzip a stream. TCP_NODELAY,
  no proxy buffering (already the NPM setting on Oracle).
- No DB on the hot path: config/providers/models/keys live in an in-memory
  snapshot swapped atomically on change (ArcSwap); auth = hash lookup in
  memory; budget counters in memory (atomics), ledger/request-log writes go
  through an async channel, batched into SQLite by the single writer.
- Upstream: pooled keep-alive connections per provider (hyper/reqwest),
  HTTP/2 where upstream supports it, TLS session reuse, DNS cache, per-route
  idle timeout (not a hard total cap — kill the ~270s cutoff class; long
  reasoning streams stay alive while bytes flow, heartbeat-aware).
- Rules: pooled warm QuickJS contexts, bytecode compiled once per ruleset
  version, ctx passed as native values (no JSON stringify/parse round-trip),
  decision cache keyed by (workspace, model, health-epoch, hour-bucket) for
  pure routing rules, script returns weights/filters and Rust does the sort.
- Build: LTO, codegen-units=1, stripped, mimalloc; profile with a load test
  (mock upstream) in CI; bench gate p99 rule eval <5ms, proxy overhead <2ms.

### ACP/Pi as clients (Pi ACP Sol/Astra run through CCS today)

Pi/ACP pain observed in our own lanes: 503s from RawRoute, ~271s gateway cap
on long output, cache cold when session/prefix changes, thought-level
(xhigh/max) silently vanishing. The Rust gateway must therefore guarantee:

- Responses API parity: reasoning items, tool-call streaming, developer role,
  `prompt_cache_key` passthrough, gateway-owned continuations — byte-faithful.
- Cache-friendly routing: sticky account/provider per session hash so Pi
  follow-ups keep 91–99% cache hits; never rewrite the stable prefix;
  model IDs bare (`gpt-6.2-sol`) with `codex/` prefix optional, as today.
- Long streams: idle timeout only, SSE heartbeat passthrough, client
  disconnect cancels upstream promptly (no zombie reservations/billing).
- Honest errors Pi can retry on: 429 + Retry-After for quota, 503 only for
  real unavailability with `x-rawroute-retryable`, never 200-with-error-body;
  usage (input/cached/output/reasoning split) always in the final event so
  ACP wrappers don't need session-jsonl scraping.
- `/v1/models` carries contextWindow (272k cap for CCS models), reasoning
  support + thinkingLevelMap hints, and cost metadata, so Pi `models.json`
  can be generated from the gateway instead of hand-synced VM/laptop.
- Ship a Pi provider profile snippet (models.json) + a `rawroute doctor`
  check that verifies model/thought/cache from the client side.

### ACP/Pi as developers/operators (agents build and run this)

- Small crates, one slice = one crate/PR, contracts in `rawroute-core`;
  `cargo check -p <crate>` fast; scoped tests <30s; full CI on PR (no Rust
  builds on the Muse VM — CI/rizevarza lanes, per standing rule).
- Rules are agent-editable safely: `rules/*.js` in git + `rules.d.ts`,
  `rawroute rules check|test|bench|shadow` CLI with fixture contexts,
  dry-run admin endpoint returning decision + timing + diff vs live.
- Operability for agents: structured JSON logs with request/rule version,
  OpenAPI for admin API, `AGENTS.md` in repo with gates (gate 95, exact-head
  CI, deploy = Rizky GO), health/readiness + metrics endpoints, one-command
  local dev (mock upstream, seeded DB) so a Pi ACP subagent can verify a
  slice end-to-end without touching Oracle/Halotec.
- MCP server (later, optional): read-only status/usage/rules-shadow tools so
  Dot/Gemini/Pi can inspect the gateway without shell access; writes stay
  behind admin auth + Rizky gates.

### Alternatives if QuickJS is rejected (ranked for this gateway)

1. **mlua + Luau** — fastest safe interpreter option, native sandbox mode,
   memory limit + interrupt, type annotations, async via coroutines. Cost:
   Lua syntax (1-indexed, JSON awkward) for Rizky/agents. LuaJIT variant is
   JIT-fast but loses Luau's sandbox mode; not recommended with provider keys
   in-process.
2. **Rhai** — pure Rust, JS+Rust-like syntax, op/size limits, AST cache.
   Cost: new language, sync only, dynamic, weaker JSON/string ergonomics;
   likely not faster than QuickJS for these hooks.
3. **CEL + declarative config** — no full script: routing/pricing as data
   (YAML/TOML) + CEL expressions for predicates. Fastest and safest, typed,
   deterministic; agents write CEL fine. Cost: complex bispro/transforms hit
   CEL's ceiling and fall back to Rust releases.
4. **deno_core (V8)** — real JS + JIT, best conformance. Cost: ~49MB binary,
   prebuilt V8 download, fast-churning API, heavier sandbox plumbing.
5. **Boa** — pure-Rust JS. Cost: weaker conformance/perf than QuickJS; only
   wins if C dependencies are banned and JS is mandatory.
6. **WASM plugins (wasmtime/Extism)** — strongest isolation, typed WIT,
   near-native speed. Cost: compile step per rule change kills easy-change;
   keep as future untrusted-plugin tier, not bispro rules.
7. **Rune / Starlark** — rejected earlier (early/sandbox-not-ready;
   config-only + unstable API).

## 8. Sol High analysis cross-check (ChatGPT share 2026-12-27, verified items)

Source: Rizky shared Sol High repo analysis. Independently verified here:
latest upstream CI run on main `9e065d1c` = failure (Production image,
2026-12-26); `ther12k/rawroute` is a fork, last pushed 2026-11-28 (stale —
do not base migration on it); `reserveBudgetAdmission` exists in
`analytics.ts`; declarative request transforms exist (`request-transforms.ts`,
ops set/merge/append/prepend/…). Not independently verified: exact test
counts, Monoize/GProxy/TensorZero details, 24-dispatch cap, response-state
30min/32MiB cache — treat as Sol-reported, confirm in slice 0.

Adopted into design:
- **Monoize precedent**: a Rust gateway (Axum/Tokio/SQLite) already runs
  `rquickjs` JS scripting with memory limits + interrupt/deadline + controlled
  host functions — validates the QuickJS choice; study its pattern, don't adopt.
- **Budget reservation flaw**: current admission checks recorded spend without
  atomically reserving outstanding concurrent requests → overshoot possible.
  Rust version must do transactional reservation + settlement (improvement
  over parity, listed in parity checklist as intentional divergence).
- **Declarative transforms already exist** in RawRoute; script hooks layer
  above them (script decides, declarative ops execute in Rust) — matches the
  metadata-only/allowlisted-transform design.
- **Bridge stays TypeScript** (catalog/account intelligence sidecar, Unix
  socket); Rust gateway consumes it like today. RawRoute Simple / CLIProxyAPI
  architecture not merged in.
- **License**: no license file upstream — confirm terms with Rafi before any
  public Rust derivative (already in open decisions).
- Phase 0 addition: reconcile upstream, note red CI (1 failing dashboard
  page-count test per Sol), freeze contracts/fixtures before slice 1.

## 9. Alternative stack / Blood / Zig cross-check (Sol branch, 2026-12-27)

Sol scores (assessment, not benchmarks): Rust+compiled WASM 95, Rust+native
policy 94, Rust+QuickJS 93, Rust+Luau 93, pure Blood production 45 today
(pre-alpha v0.0.23, ownership gaps, unaudited TLS), pure Zig 81 (manual
memory, immature async networking, agent-coding risk), Rust+Tokio+Hyper 95.

Adopted:
- **Multi-runtime policy ABI** as the long-term shape: native decision tables
  (default fast path, compiled at config-change time — fastest script is no
  script), QuickJS/Luau dynamic rules, Wasmtime compiled WASM policies,
  Blood→WASM experimental track, Cor as future policy compiler target.
  Slice 0/1 still ships QuickJS only; ABI boundary is the RoutingDecision
  contract in rawroute-core.
- **Five execution paths** with p99 overhead targets (excl. upstream):
  A passthrough ≤0.5ms, B native policy ≤0.75ms, C WASM policy ≤1ms,
  D dynamic script ≤2ms, E translation ≤3ms. Bench decides, per Sol:
  same fixtures across Rust/QuickJS/Luau/WASM/Blood, p50/p95/p99, reload
  latency, concurrent SSE streams.
- Zig only as selective modules if profiling proves gain; Blood only behind
  the Rust security boundary, never holding credentials/DB/billing.
- Repo created per Rizky 2026-12-27: github.com/zulcoding/rawroute-rs
  (public, MIT), slice 0/1 scaffold pushed, CI builds/tests/benches.
