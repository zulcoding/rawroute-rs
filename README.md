# rawroute-rs

Programmable, self-hosted Rust AI gateway — clean-room rewrite of the
RawRoute concept (Bun/TS) with hot-reloadable JavaScript policy rules
(QuickJS via `rquickjs`). Built agent-first: Pi ACP / ACP clients are
first-class, and agents develop it slice by slice.

## Status: slice 0/1

First milestone: Rust-native OpenAI Responses passthrough that reliably runs
Pi ACP Sol/Astra sessions — prompt-cache preservation, long reasoning streams
(idle timeout, no total cap), measured p99 gateway overhead < 2ms.

Included now:
- `rawroute-core` — domain types, candidate ordering invariant (scripts
  cannot invent providers/keys), atomic budget reservation/settlement.
- `rawroute-rules` — QuickJS sandbox (16MB heap, 512KB stack, 25ms
  interrupt, no fs/net/env), `route(ctx)` weights hook.
- `rawroute-server` — axum: `/api/live`, `/rawroute/v1/capabilities`,
  `POST /v1/responses` byte passthrough with streaming + idle timeout.
- `rawroute-cli` — `rules check|bench` with fixture contexts.
- `rules/routing.js` + `rules/rules.d.ts` — edit rules without recompiling.

## Develop

```sh
cargo test --workspace
cargo run -p rawroute-cli -- rules check rules/routing.js fixtures/routing.json
cargo run --release -p rawroute-cli -- rules bench rules/routing.js fixtures/routing.json
RAWROUTE_UPSTREAM_BASE=https://api.openai.com cargo run -p rawroute-server
```

## Design

See `docs/DESIGN.md`. Script recommends, engine enforces: no secrets in rule
context, money math + hard caps in Rust, deterministic ctx, shadow mode and
versioned rollback for rule changes.
