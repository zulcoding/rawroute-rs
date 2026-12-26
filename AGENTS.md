# AGENTS.md

- One slice = one crate/PR. Scoped tests first (`cargo test -p <crate>`).
- Gate: Dot + Gemini review >= 95/100, exact-head CI green, then merge.
  Deploy/publish/spend/secrets = Rizky approval only.
- Scripts recommend, engine enforces. Never put secrets in rule context.
  Money is integer micro-units; budget reservation must stay atomic.
- Fast path (byte passthrough) and translation path stay separate.
  Never buffer/re-serialize streams on the fast path.
- No Rust builds on the Muse VM; CI builds. Keep `cargo check -p` fast:
  small crates, no heavy dependencies without justification.
