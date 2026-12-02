//! In-memory spend ledger: nonce replay protection, per-intent and per-UTC-day totals.
//! Stub note: state is process-local. Persist it (e.g. sqlite) before running more than one
//! JANUS instance or relying on limits across restarts.

use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct Ledger {
    used_nonces: HashSet<String>,
    per_intent: HashMap<String, u64>,
    day: i64,
    day_spent: u64,
}

impl Ledger {
    pub fn new() -> Self {
        Self::default()
    }

    fn roll(&mut self, now_unix: i64) {
        let d = now_unix.div_euclid(86_400);
        if d != self.day {
            self.day = d;
            self.day_spent = 0;
        }
    }

    pub fn nonce_used(&self, nonce: &str) -> bool {
        self.used_nonces.contains(nonce)
    }

    pub fn spent_on_intent(&self, intent_id: &str) -> u64 {
        *self.per_intent.get(intent_id).unwrap_or(&0)
    }

    pub fn spent_today(&mut self, now_unix: i64) -> u64 {
        self.roll(now_unix);
        self.day_spent
    }

    /// Burn the nonce (always, even if the proposal is later rejected or fails).
    pub fn burn_nonce(&mut self, nonce: &str) {
        self.used_nonces.insert(nonce.to_string());
    }

    /// Reserve spend *before* broadcasting so concurrent proposals cannot exceed limits.
    pub fn reserve(&mut self, intent_id: &str, amount: u64, now_unix: i64) {
        self.roll(now_unix);
        self.day_spent = self.day_spent.saturating_add(amount);
        *self.per_intent.entry(intent_id.to_string()).or_insert(0) += amount;
    }

    /// Release a reservation when nothing was broadcast (no tx hash).
    pub fn release(&mut self, intent_id: &str, amount: u64, now_unix: i64) {
        self.roll(now_unix);
        self.day_spent = self.day_spent.saturating_sub(amount);
        if let Some(v) = self.per_intent.get_mut(intent_id) {
            *v = v.saturating_sub(amount);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_rolls_over() {
        let mut l = Ledger::new();
        l.reserve("a", 10, 86_400 * 5 + 10);
        assert_eq!(l.spent_today(86_400 * 5 + 20), 10);
        assert_eq!(l.spent_today(86_400 * 6 + 1), 0);
        assert_eq!(l.spent_on_intent("a"), 10);
    }

    #[test]
    fn release_undoes_reserve() {
        let mut l = Ledger::new();
        l.reserve("a", 10, 100);
        l.release("a", 10, 100);
        assert_eq!(l.spent_today(100), 0);
        assert_eq!(l.spent_on_intent("a"), 0);
    }
}
