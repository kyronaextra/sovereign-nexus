//! Durable spend ledger backed by SQLite: nonce replay protection, per-decree and per-UTC-day
//! totals. State survives restarts. `:memory:` is supported for tests.
//!
//! The `reserve`/`release` split mirrors the in-flight lifecycle: `vault.rs` reserves before
//! settlement and releases if nothing was broadcast. Nonces are burned on first sight (accepted or
//! rejected) and never reused.

use rusqlite::{params, Connection};
use std::collections::HashSet;

#[derive(Debug)]
pub struct Ledger {
    conn: Connection,
    /// Hot cache of burned nonces so the common rejection path needs no query.
    used_nonces: HashSet<String>,
}

impl Ledger {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS used_nonce (nonce TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS intent_spend (intent TEXT PRIMARY KEY, units INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS daily_spend (day INTEGER PRIMARY KEY, units INTEGER NOT NULL);",
        )?;
        let mut used_nonces = HashSet::new();
        {
            let mut st = conn.prepare("SELECT nonce FROM used_nonce")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            for row in rows {
                used_nonces.insert(row?);
            }
        }
        Ok(Self { conn, used_nonces })
    }

    pub fn open_memory() -> rusqlite::Result<Self> {
        Self::open(":memory:")
    }

    fn roll(&self, now_unix: i64) -> rusqlite::Result<i64> {
        // Zero any earlier day so the current day's total starts fresh.
        self.conn.execute("DELETE FROM daily_spend WHERE day <> ?1", params![now_unix.div_euclid(86_400)])?;
        Ok(now_unix.div_euclid(86_400))
    }

    pub fn nonce_used(&self, nonce: &str) -> bool {
        self.used_nonces.contains(nonce)
    }

    pub fn spent_on_intent(&self, intent_id: &str) -> u64 {
        self.conn
            .query_row("SELECT units FROM intent_spend WHERE intent = ?1", params![intent_id], |r| r.get::<_, i64>(0))
            .map(|v| v.max(0) as u64)
            .unwrap_or(0)
    }

    pub fn spent_today(&mut self, now_unix: i64) -> u64 {
        let day = self.roll(now_unix).unwrap_or(now_unix.div_euclid(86_400));
        self.conn
            .query_row("SELECT units FROM daily_spend WHERE day = ?1", params![day], |r| r.get::<_, i64>(0))
            .map(|v| v.max(0) as u64)
            .unwrap_or(0)
    }

    /// Burn the nonce. Always called (even on rejection or failure); the burn is durable.
    pub fn burn_nonce(&mut self, nonce: &str) {
        if self.used_nonces.insert(nonce.to_string()) {
            let _ = self.conn.execute("INSERT OR IGNORE INTO used_nonce (nonce) VALUES (?1)", params![nonce]);
        }
    }

    /// Reserve spend *before* broadcasting so concurrent proposals cannot exceed limits.
    pub fn reserve(&mut self, intent_id: &str, amount: u64, now_unix: i64) {
        let day = self.roll(now_unix).unwrap_or(now_unix.div_euclid(86_400));
        let _ = self.conn.execute(
            "INSERT INTO intent_spend (intent, units) VALUES (?1, ?2)
             ON CONFLICT(intent) DO UPDATE SET units = units + ?2",
            params![intent_id, amount as i64],
        );
        let _ = self.conn.execute(
            "INSERT INTO daily_spend (day, units) VALUES (?1, ?2)
             ON CONFLICT(day) DO UPDATE SET units = units + ?2",
            params![day, amount as i64],
        );
    }

    /// Release a reservation when nothing was broadcast (no tx hash).
    pub fn release(&mut self, intent_id: &str, amount: u64, now_unix: i64) {
        let day = self.roll(now_unix).unwrap_or(now_unix.div_euclid(86_400));
        let _ = self.conn.execute(
            "UPDATE intent_spend SET units = MAX(0, units - ?2) WHERE intent = ?1",
            params![intent_id, amount as i64],
        );
        let _ = self.conn.execute(
            "UPDATE daily_spend SET units = MAX(0, units - ?2) WHERE day = ?1",
            params![day, amount as i64],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_rolls_over() {
        let mut l = Ledger::open_memory().unwrap();
        l.reserve("a", 10, 86_400 * 5 + 10);
        assert_eq!(l.spent_today(86_400 * 5 + 20), 10);
        assert_eq!(l.spent_today(86_400 * 6 + 1), 0);
        assert_eq!(l.spent_on_intent("a"), 10);
    }

    #[test]
    fn release_undoes_reserve() {
        let mut l = Ledger::open_memory().unwrap();
        l.reserve("a", 10, 100);
        l.release("a", 10, 100);
        assert_eq!(l.spent_today(100), 0);
        assert_eq!(l.spent_on_intent("a"), 0);
    }

    // FIX (E): nonces, intent spend and daily spend survive a close/reopen.
    #[test]
    fn survives_reopen() {
        let dir = std::env::temp_dir().join(format!("janus-ledger-{}-{}", std::process::id(), 1));
        let path = dir.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&path);
        {
            let mut l = Ledger::open(&path).unwrap();
            l.burn_nonce("deadbeef");
            l.reserve("intent-x", 42, 1000);
        }
        let mut l2 = Ledger::open(&path).unwrap();
        assert!(l2.nonce_used("deadbeef"));
        assert_eq!(l2.spent_on_intent("intent-x"), 42);
        assert_eq!(l2.spent_today(1001), 42);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn burn_is_idempotent() {
        let mut l = Ledger::open_memory().unwrap();
        l.burn_nonce("n1");
        l.burn_nonce("n1");
        assert!(l.nonce_used("n1"));
    }
}
