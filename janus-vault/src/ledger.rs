//! Durable spend ledger backed by SQLite: nonce replay protection, per-decree and per-UTC-day
//! totals, and the per-decree part records the two-part split check needs. State survives
//! restarts. `:memory:` is supported for tests and the verify-only `check` harness.
//!
//! FAIL CLOSED: every read and write returns a `Result`. The vault turns any ledger error into a
//! `LEDGER_UNAVAILABLE` rejection *before* anything is signed. A ledger error must never read as
//! "nothing spent" or "nonce unused".
//!
//! Lifecycle (driven by `vault.rs`, all under the vault mutex):
//! 1. `snapshot` reads everything the symmetry check needs.
//! 2. `burn_nonce` (always, even on rejection).
//! 3. on a verified proposal, `reserve` atomically adds the spend and inserts a `reserved` part row.
//! 4. after settlement: `mark_part` (submitted / confirmed) or `release` (nothing moved: undo 3).

use rusqlite::{params, Connection, OptionalExtension};

pub type LedgerResult<T> = Result<T, LedgerError>;

#[derive(Debug, thiserror::Error)]
#[error("ledger: {0}")]
pub struct LedgerError(String);

impl From<rusqlite::Error> for LedgerError {
    fn from(e: rusqlite::Error) -> Self {
        LedgerError(e.to_string())
    }
}

/// State of one part of a decree's payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartStatus {
    /// Verified and reserved; settlement in flight.
    Reserved,
    /// Broadcast, no successful receipt yet.
    Submitted,
    /// Receipt status = success.
    Confirmed,
}

impl PartStatus {
    fn as_str(self) -> &'static str {
        match self {
            PartStatus::Reserved => "reserved",
            PartStatus::Submitted => "submitted",
            PartStatus::Confirmed => "confirmed",
        }
    }
    fn parse(s: &str) -> LedgerResult<Self> {
        match s {
            "reserved" => Ok(PartStatus::Reserved),
            "submitted" => Ok(PartStatus::Submitted),
            "confirmed" => Ok(PartStatus::Confirmed),
            other => Err(LedgerError(format!("unknown part status {other:?}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartRecord {
    pub part: u32,
    pub total_parts: u32,
    pub amount_units: u64,
    pub total_amount_units: u64,
    pub status: PartStatus,
}

/// Everything the symmetry check reads from the ledger for one proposal, read in one go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerView {
    pub nonce_used: bool,
    pub spent_on_decree: u64,
    pub spent_today: u64,
    /// Part rows already recorded for this decree (any status).
    pub parts: Vec<PartRecord>,
}

impl LedgerView {
    pub fn part(&self, n: u32) -> Option<&PartRecord> {
        self.parts.iter().find(|p| p.part == n)
    }
}

#[derive(Debug)]
pub struct Ledger {
    conn: Connection,
}

fn day_of(now_unix: i64) -> i64 {
    now_unix.div_euclid(86_400)
}

fn to_i64(v: u64) -> LedgerResult<i64> {
    i64::try_from(v).map_err(|_| LedgerError(format!("amount {v} does not fit the ledger")))
}

fn to_u64(v: i64) -> LedgerResult<u64> {
    u64::try_from(v).map_err(|_| LedgerError(format!("negative ledger value {v}")))
}

impl Ledger {
    pub fn open(path: &str) -> LedgerResult<Self> {
        let conn = Connection::open(path)?;
        // synchronous = FULL: a committed spend/nonce survives power loss, not just a process crash.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             CREATE TABLE IF NOT EXISTS used_nonce (nonce TEXT PRIMARY KEY, seen_unix INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS intent_spend (intent TEXT PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
             CREATE TABLE IF NOT EXISTS daily_spend (day INTEGER PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
             CREATE TABLE IF NOT EXISTS decree_part (
                 intent TEXT NOT NULL,
                 part INTEGER NOT NULL,
                 total_parts INTEGER NOT NULL,
                 amount INTEGER NOT NULL,
                 total INTEGER NOT NULL,
                 status TEXT NOT NULL,
                 tx_hash TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (intent, part)
             );",
        )?;
        Ok(Self { conn })
    }

    pub fn open_memory() -> LedgerResult<Self> {
        Self::open(":memory:")
    }

    pub fn nonce_used(&self, nonce: &str) -> LedgerResult<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM used_nonce WHERE nonce = ?1", params![nonce], |_| Ok(())).optional()?.is_some())
    }

    pub fn spent_on_intent(&self, intent_id: &str) -> LedgerResult<u64> {
        let v: Option<i64> = self.conn
            .query_row("SELECT units FROM intent_spend WHERE intent = ?1", params![intent_id], |r| r.get(0))
            .optional()?;
        to_u64(v.unwrap_or(0))
    }

    /// Spend recorded for the UTC day containing `now_unix`. Days are keyed, never deleted, so a
    /// clock that steps backwards cannot zero the total.
    pub fn spent_today(&self, now_unix: i64) -> LedgerResult<u64> {
        let v: Option<i64> = self.conn
            .query_row("SELECT units FROM daily_spend WHERE day = ?1", params![day_of(now_unix)], |r| r.get(0))
            .optional()?;
        to_u64(v.unwrap_or(0))
    }

    pub fn parts(&self, intent_id: &str) -> LedgerResult<Vec<PartRecord>> {
        let mut st = self.conn.prepare(
            "SELECT part, total_parts, amount, total, status FROM decree_part WHERE intent = ?1 ORDER BY part",
        )?;
        let rows = st.query_map(params![intent_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?))
        })?;
        let mut out = vec![];
        for row in rows {
            let (part, total_parts, amount, total, status) = row?;
            out.push(PartRecord {
                part: u32::try_from(part).map_err(|_| LedgerError("bad part".into()))?,
                total_parts: u32::try_from(total_parts).map_err(|_| LedgerError("bad total_parts".into()))?,
                amount_units: to_u64(amount)?,
                total_amount_units: to_u64(total)?,
                status: PartStatus::parse(&status)?,
            });
        }
        Ok(out)
    }

    /// One consistent read of everything symmetry needs for this proposal.
    pub fn snapshot(&self, intent_id: &str, nonce: &str, now_unix: i64) -> LedgerResult<LedgerView> {
        Ok(LedgerView {
            nonce_used: self.nonce_used(nonce)?,
            spent_on_decree: self.spent_on_intent(intent_id)?,
            spent_today: self.spent_today(now_unix)?,
            parts: self.parts(intent_id)?,
        })
    }

    /// Burn the nonce. Always called (even on rejection or failure); the burn is durable.
    pub fn burn_nonce(&mut self, nonce: &str, now_unix: i64) -> LedgerResult<()> {
        self.conn.execute("INSERT OR IGNORE INTO used_nonce (nonce, seen_unix) VALUES (?1, ?2)", params![nonce, now_unix])?;
        Ok(())
    }

    /// Reserve spend *before* broadcasting so concurrent proposals cannot exceed limits, and record
    /// the part as `reserved`. One transaction: either all three rows change or none do. Fails if
    /// the part is already recorded (a part can only be paid once per decree).
    pub fn reserve(&mut self, intent_id: &str, part: u32, total_parts: u32, amount: u64, total: u64, now_unix: i64) -> LedgerResult<()> {
        let (amount_i, total_i) = (to_i64(amount)?, to_i64(total)?);
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO decree_part (intent, part, total_parts, amount, total, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![intent_id, part, total_parts, amount_i, total_i, PartStatus::Reserved.as_str()],
        )?;
        tx.execute(
            "INSERT INTO intent_spend (intent, units) VALUES (?1, ?2)
             ON CONFLICT(intent) DO UPDATE SET units = units + ?2",
            params![intent_id, amount_i],
        )?;
        tx.execute(
            "INSERT INTO daily_spend (day, units) VALUES (?1, ?2)
             ON CONFLICT(day) DO UPDATE SET units = units + ?2",
            params![day_of(now_unix), amount_i],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Record that a reserved part was broadcast or confirmed.
    pub fn mark_part(&mut self, intent_id: &str, part: u32, status: PartStatus, tx_hash: &str) -> LedgerResult<()> {
        let n = self.conn.execute(
            "UPDATE decree_part SET status = ?3, tx_hash = ?4 WHERE intent = ?1 AND part = ?2",
            params![intent_id, part, status.as_str(), tx_hash],
        )?;
        if n != 1 {
            return Err(LedgerError(format!("no reserved part {part} for {intent_id}")));
        }
        Ok(())
    }

    /// Undo a reservation when nothing moved (not sent, or mined-but-reverted). `reserved_unix` is
    /// the time the reservation was made, so the right day is decremented.
    pub fn release(&mut self, intent_id: &str, part: u32, amount: u64, reserved_unix: i64) -> LedgerResult<()> {
        let amount_i = to_i64(amount)?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM decree_part WHERE intent = ?1 AND part = ?2", params![intent_id, part])?;
        tx.execute("UPDATE intent_spend SET units = MAX(0, units - ?2) WHERE intent = ?1", params![intent_id, amount_i])?;
        tx.execute("UPDATE daily_spend SET units = MAX(0, units - ?2) WHERE day = ?1", params![day_of(reserved_unix), amount_i])?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_path(tag: &str) -> String {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("janus-ledger-{tag}-{}-{nanos}.sqlite", std::process::id())).to_string_lossy().into_owned()
    }

    fn cleanup(path: &str) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{path}{suffix}"));
        }
    }

    #[test]
    fn day_rolls_over() {
        let mut l = Ledger::open_memory().unwrap();
        l.reserve("a", 1, 1, 10, 10, 86_400 * 5 + 10).unwrap();
        assert_eq!(l.spent_today(86_400 * 5 + 20).unwrap(), 10);
        assert_eq!(l.spent_today(86_400 * 6 + 1).unwrap(), 0);
        assert_eq!(l.spent_on_intent("a").unwrap(), 10);
        // A clock that steps back into day 5 still sees day 5's spend (days are never deleted).
        assert_eq!(l.spent_today(86_400 * 5 + 30).unwrap(), 10);
    }

    #[test]
    fn release_undoes_reserve() {
        let mut l = Ledger::open_memory().unwrap();
        l.reserve("a", 1, 1, 10, 10, 100).unwrap();
        l.release("a", 1, 10, 100).unwrap();
        assert_eq!(l.spent_today(100).unwrap(), 0);
        assert_eq!(l.spent_on_intent("a").unwrap(), 0);
        assert!(l.parts("a").unwrap().is_empty());
    }

    #[test]
    fn a_part_can_only_be_reserved_once() {
        let mut l = Ledger::open_memory().unwrap();
        l.reserve("a", 1, 2, 10, 100, 100).unwrap();
        assert!(l.reserve("a", 1, 2, 10, 100, 100).is_err());
        // the failed second reserve changed nothing (transaction rolled back)
        assert_eq!(l.spent_on_intent("a").unwrap(), 10);
        assert_eq!(l.spent_today(100).unwrap(), 10);
    }

    #[test]
    fn mark_part_requires_a_reservation() {
        let mut l = Ledger::open_memory().unwrap();
        assert!(l.mark_part("a", 1, PartStatus::Confirmed, "0x1").is_err());
        l.reserve("a", 1, 2, 10, 100, 100).unwrap();
        l.mark_part("a", 1, PartStatus::Confirmed, "0x1").unwrap();
        assert_eq!(l.parts("a").unwrap()[0].status, PartStatus::Confirmed);
    }

    // FIX (E): nonces, intent spend, daily spend and part records survive a close/reopen.
    #[test]
    fn survives_reopen() {
        let path = tmp_path("reopen");
        {
            let mut l = Ledger::open(&path).unwrap();
            l.burn_nonce("deadbeef", 1000).unwrap();
            l.reserve("intent-x", 1, 2, 42, 420, 1000).unwrap();
            l.mark_part("intent-x", 1, PartStatus::Confirmed, "0xabc").unwrap();
        }
        let l2 = Ledger::open(&path).unwrap();
        assert!(l2.nonce_used("deadbeef").unwrap());
        assert!(!l2.nonce_used("cafebabe").unwrap());
        assert_eq!(l2.spent_on_intent("intent-x").unwrap(), 42);
        assert_eq!(l2.spent_today(1001).unwrap(), 42);
        let parts = l2.parts("intent-x").unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!((parts[0].amount_units, parts[0].total_amount_units, parts[0].status), (42, 420, PartStatus::Confirmed));
        drop(l2);
        cleanup(&path);
    }

    #[test]
    fn burn_is_idempotent() {
        let mut l = Ledger::open_memory().unwrap();
        l.burn_nonce("n1", 1).unwrap();
        l.burn_nonce("n1", 2).unwrap();
        assert!(l.nonce_used("n1").unwrap());
    }

    // Fail closed: an unwritable ledger is an error, never a silent "nothing spent".
    #[test]
    fn broken_ledger_errors_instead_of_reading_zero() {
        let mut l = Ledger::open_memory().unwrap();
        l.conn.execute_batch("DROP TABLE intent_spend; DROP TABLE used_nonce;").unwrap();
        assert!(l.spent_on_intent("a").is_err());
        assert!(l.nonce_used("n").is_err());
        assert!(l.burn_nonce("n", 1).is_err());
        assert!(l.reserve("a", 1, 1, 1, 1, 1).is_err());
    }
}
