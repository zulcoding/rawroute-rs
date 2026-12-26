// Hot-reloadable routing policy. The script recommends; the engine enforces.
// Author in JS (TS with rules.d.ts for editor/agent type-checking).
function route(ctxJson) {
  const ctx = JSON.parse(ctxJson);
  return JSON.stringify({
    prefer_sticky_session: true,
    candidates: ctx.candidates.map((c) => ({
      id: c.id,
      weight: c.cache_affinity * 100 + c.quota_remaining * 10 - c.failure_rate * 50,
    })),
  });
}
