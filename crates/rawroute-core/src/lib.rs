//! Domain types and invariants. Scripts recommend; this crate enforces.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub cache_affinity: f64,
    #[serde(default)]
    pub quota_remaining: f64,
    #[serde(default)]
    pub failure_rate: f64,
    #[serde(default)]
    pub cost_per_1k_micro: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingContext {
    pub workspace_id: String,
    pub model: String,
    #[serde(default)]
    pub session_hash: String,
    #[serde(default)]
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateWeight {
    pub id: String,
    pub weight: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoutingDecision {
    #[serde(default)]
    pub prefer_sticky_session: bool,
    #[serde(default)]
    pub candidates: Vec<CandidateWeight>,
    #[serde(default)]
    pub model: Option<String>,
}

/// Order host-offered candidates by script weights. Unknown ids are dropped;
/// candidates the script omitted keep their relative order at the end.
/// The script can never invent a provider, key, or account.
pub fn order_candidates(candidates: &[Candidate], decision: &RoutingDecision) -> Vec<Candidate> {
    let weights: HashMap<&str, f64> = decision
        .candidates
        .iter()
        .filter(|w| w.weight.is_finite())
        .map(|w| (w.id.as_str(), w.weight))
        .collect();
    let mut indexed: Vec<(usize, &Candidate)> = candidates.iter().enumerate().collect();
    indexed.sort_by(|(ia, a), (ib, b)| {
        let wa = weights
            .get(a.id.as_str())
            .copied()
            .unwrap_or(f64::NEG_INFINITY);
        let wb = weights
            .get(b.id.as_str())
            .copied()
            .unwrap_or(f64::NEG_INFINITY);
        wb.partial_cmp(&wa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(ia.cmp(ib))
    });
    indexed.into_iter().map(|(_, c)| c.clone()).collect()
}

/// Money in integer micro-units. No floats in the ledger.
pub type MicroUnits = i64;

/// Atomic budget reservation: concurrent requests cannot overshoot.
/// Reserve an estimate before dispatch, settle actuals after, release on error.
pub struct BudgetLedger {
    inner: Mutex<HashMap<String, Account>>,
}
#[derive(Default)]
struct Account {
    limit: MicroUnits,
    settled: MicroUnits,
    reserved: MicroUnits,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BudgetError {
    Exceeded,
    UnknownReservation,
}

impl BudgetLedger {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }
    pub fn set_limit(&self, key: &str, limit: MicroUnits) {
        self.inner
            .lock()
            .unwrap()
            .entry(key.to_string())
            .or_default()
            .limit = limit;
    }
    pub fn reserve(&self, key: &str, estimate: MicroUnits) -> Result<MicroUnits, BudgetError> {
        let mut map = self.inner.lock().unwrap();
        let acct = map.entry(key.to_string()).or_default();
        if acct.limit > 0 && acct.settled + acct.reserved + estimate > acct.limit {
            return Err(BudgetError::Exceeded);
        }
        acct.reserved += estimate;
        Ok(estimate)
    }
    pub fn settle(&self, key: &str, reserved: MicroUnits, actual: MicroUnits) {
        let mut map = self.inner.lock().unwrap();
        if let Some(acct) = map.get_mut(key) {
            acct.reserved = (acct.reserved - reserved).max(0);
            acct.settled += actual;
        }
    }
    pub fn release(&self, key: &str, reserved: MicroUnits) {
        let mut map = self.inner.lock().unwrap();
        if let Some(acct) = map.get_mut(key) {
            acct.reserved = (acct.reserved - reserved).max(0);
        }
    }
}
impl Default for BudgetLedger {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cand(id: &str) -> Candidate {
        Candidate {
            id: id.into(),
            provider: "p".into(),
            model: "m".into(),
            kind: String::new(),
            cache_affinity: 0.0,
            quota_remaining: 0.0,
            failure_rate: 0.0,
            cost_per_1k_micro: 0,
        }
    }
    #[test]
    fn script_cannot_invent_candidates() {
        let cands = vec![cand("a"), cand("b")];
        let decision = RoutingDecision {
            prefer_sticky_session: true,
            candidates: vec![
                CandidateWeight {
                    id: "evil".into(),
                    weight: 999.0,
                },
                CandidateWeight {
                    id: "b".into(),
                    weight: 1.0,
                },
            ],
            model: None,
        };
        let ordered = order_candidates(&cands, &decision);
        assert_eq!(
            ordered.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["b", "a"]
        );
    }
    #[test]
    fn concurrent_reservations_cannot_overshoot() {
        let ledger = BudgetLedger::new();
        ledger.set_limit("k", 100);
        assert!(ledger.reserve("k", 60).is_ok());
        assert_eq!(ledger.reserve("k", 60), Err(BudgetError::Exceeded));
        ledger.settle("k", 60, 55);
        assert!(ledger.reserve("k", 45).is_ok());
        assert_eq!(ledger.reserve("k", 1), Err(BudgetError::Exceeded));
    }
}
