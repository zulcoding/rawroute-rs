//! QuickJS policy engine. Scripts recommend decisions; the engine enforces
//! invariants (see rawroute-core). Default-deny sandbox: no fs/net/env/import,
//! memory + stack limits, wall-clock interrupt per call.
use rawroute_core::{RoutingContext, RoutingDecision};
use rquickjs::{Context, Function, Runtime};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct RuleEngine {
    context: Context,
    _runtime: Runtime,
    deadline: Arc<Mutex<Option<Instant>>>,
    pub version_hash: String,
    call_budget: Duration,
}

fn sha256_hex(data: &[u8]) -> String {
    // Small self-contained SHA-256 is overkill for slice 0; use a stable
    // FNV-1a fingerprint for version identity, replaced by SHA-256 later.
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in data {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("fnv1a:{hash:016x}")
}

impl RuleEngine {
    pub fn load(source: &str) -> anyhow::Result<Self> {
        Self::load_with_budget(source, Duration::from_millis(25))
    }
    pub fn load_with_budget(source: &str, call_budget: Duration) -> anyhow::Result<Self> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(16 * 1024 * 1024);
        runtime.set_max_stack_size(512 * 1024);
        let deadline: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        let dl = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(
            move || matches!(*dl.lock().unwrap(), Some(t) if Instant::now() >= t),
        )));
        let context = Context::full(&runtime)?;
        context.with(|ctx| -> anyhow::Result<()> {
            ctx.eval::<(), _>("globalThis.eval = undefined; globalThis.Function = undefined;")?;
            ctx.eval::<(), _>(source)?;
            Ok(())
        })?;
        Ok(Self {
            context,
            _runtime: runtime,
            deadline,
            version_hash: sha256_hex(source.as_bytes()),
            call_budget,
        })
    }

    /// Call `route(ctx)` in the script. Slice 0 passes JSON strings across the
    /// boundary (measured in bench); native-value passing is a later slice.
    pub fn route(&self, ctx: &RoutingContext) -> anyhow::Result<RoutingDecision> {
        let input = serde_json::to_string(ctx)?;
        *self.deadline.lock().unwrap() = Some(Instant::now() + self.call_budget);
        let out: Result<String, _> = self.context.with(|ctx| {
            let route: Function = ctx.globals().get("route")?;
            route.call((input.as_str(),))
        });
        *self.deadline.lock().unwrap() = None;
        let out = out.map_err(|e| anyhow::anyhow!("rule route() failed: {e}"))?;
        Ok(serde_json::from_str(&out)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rawroute_core::Candidate;
    const RULE: &str = r#"
        function route(ctxJson) {
          const ctx = JSON.parse(ctxJson);
          return JSON.stringify({
            prefer_sticky_session: true,
            candidates: ctx.candidates.map(c => ({
              id: c.id,
              weight: c.cache_affinity * 100 + c.quota_remaining * 10 - c.failure_rate * 50
            }))
          });
        }"#;
    fn ctx() -> RoutingContext {
        RoutingContext {
            workspace_id: "w".into(),
            model: "gpt-6.2-sol".into(),
            session_hash: "s".into(),
            candidates: vec![Candidate {
                id: "a".into(),
                provider: "codex".into(),
                model: "gpt-6.2-sol".into(),
                kind: "codex".into(),
                cache_affinity: 0.9,
                quota_remaining: 0.5,
                failure_rate: 0.01,
                cost_per_1k_micro: 0,
            }],
        }
    }
    #[test]
    fn route_returns_weights() {
        let engine = RuleEngine::load(RULE).unwrap();
        let decision = engine.route(&ctx()).unwrap();
        assert!(decision.prefer_sticky_session);
        assert_eq!(decision.candidates.len(), 1);
        assert!(decision.candidates[0].weight > 90.0);
    }
    #[test]
    fn infinite_loop_is_interrupted() {
        let engine = RuleEngine::load_with_budget(
            "function route() { while (true) {} }",
            Duration::from_millis(50),
        )
        .unwrap();
        assert!(engine.route(&ctx()).is_err());
    }
    #[test]
    fn no_host_access() {
        let engine = RuleEngine::load(
            "function route() { return JSON.stringify({candidates: [], model: typeof process}); }",
        )
        .unwrap();
        let decision = engine.route(&ctx()).unwrap();
        assert_eq!(decision.model.as_deref(), Some("undefined"));
    }
}
