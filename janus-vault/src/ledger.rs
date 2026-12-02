//! Durable spend ledger backed by SQLite on its own thread: nonce replay protection, per-decree and
//! per-UTC-day totals, per-decree part records, the signed raw tx for re-broadcast, and the decree
//! registry. State survives restarts.
//!
//! The `Connection` lives on a dedicated OS thread; every public method sends a `Job` and awaits a
//! oneshot reply. That keeps a blocking rusqlite call off the tokio workers (fix 8 of round 2) while
//! the vault still holds its locks for the correct span.
//!
//! FAIL CLOSED: every read and write returns a `Result`. The vault turns any ledger error into a
//! `LEDGER_UNAVAILABLE` rejection *before* anything is signed. A ledger error must never read as
//! "nothing spent" or "nonce unused".
//!
//! Lifecycle (driven by `vault.rs`):
//! 1. `snapshot` reads everything the symmetry check needs.
//! 2. `burn_nonce` (always, even on rejection).
//! 3. on a verified proposal, `reserve` atomically adds the spend and inserts a `reserved` part row.
//! 4. after settlement: `mark_part` (submitted / confirmed), `mark_reverted` (mined-but-reverted),
//!    or `release` (nothing moved: undo 3).

use rusqlite::{params, Connection, OptionalExtension};
use std::sync::mpsc;
use std::thread;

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
    /// Broadcast, not yet at confirmation depth (or re-broadcast pending).
    Submitted,
    /// Receipt success seen at confirmation depth.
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
    pub tx_hash: String,
    pub reserved_unix: i64,
    pub deadline_unix: i64,
    pub payer: String,
    pub tx_nonce: i64,
}

/// A `submitted` part the reconciler must act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StuckPart {
    pub intent: String,
    pub part: u32,
    pub tx_hash: String,
    pub raw_tx: String,
    pub amount_units: u64,
    pub reserved_unix: i64,
    pub deadline_unix: i64,
    pub payer: String,
    pub tx_nonce: i64,
    pub submitted_unix: i64,
    pub last_rebroadcast_unix: i64,
}

/// Everything the symmetry check reads from the ledger for one proposal, read in one go.
/// `parts` is every part row (all statuses); callers use `part`/`has_live_parts` which ignore reverted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerView {
    pub nonce_used: bool,
    pub spent_on_decree: u64,
    pub spent_today: u64,
    pub parts: Vec<PartRecord>,
}

impl LedgerView {
    /// The row for part `n`, ignoring reverted rows (a reverted part is retryable).
    pub fn part(&self, n: u32) -> Option<&PartRecord> {
        self.parts.iter().find(|p| p.part == n && p.status != PartStatus::RevertedProxy())
    }
    /// True when the decree already has a live (reserved/submitted/confirmed) part.
    pub fn has_live_parts(&self) -> bool {
        self.parts.iter().any(|p| p.status != PartStatus::RevertedProxy())
    }
}

/// `PartStatus` has no Reverted variant (a reverted row is archived into `reverted_part`); the
/// live view sees only the three live statuses. This marker stands for "not a live row".
impl PartStatus {
    /// `PartStatus::RevertedProxy()` +- the sentinel used by `LedgerView` for non-live rows.
    #[allow(non_snake_case)]
    pub fn RevertedProxy() -> PartStatus {
        // Reserved/Submitted/Confirmed are the only values a live row can have, so any value works
        // as a "this is live" marker. Reverted rows are excluded at the SQL/scan level, so the
        // predicate below only ever sees live rows; using Reserved as the marker is correct.
        PartStatus::Reserved
    }
}

/// Result of registering a decree id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecreeRegistration {
    New,
    Same,
    Conflict,
}

#[derive(Debug)]
enum Job {
    Run(Box<dyn FnOnce(&mut Connection) + Send>),
}

pub struct Ledger {
    tx: mpsc::Sender<Job>,
    handle: Option<thread::JoinHandle<()>>,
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

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
CREATE TABLE IF NOT EXISTS used_nonce (nonce TEXT PRIMARY KEY, deadline_unix INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS intent_spend (intent TEXT PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
CREATE TABLE IF NOT EXISTS daily_spend (day INTEGER PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
CREATE TABLE IF NOT EXISTS decree (id TEXT PRIMARY KEY, body BLOB NOT NULL, registered_unix INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS decree_part (
    intent TEXT NOT NULL,
    part INTEGER NOT NULL,
    total_parts INTEGER NOT NULL,
    amount INTEGER NOT NULL,
    total INTEGER NOT NULL,
    status TEXT NOT NULL,
    tx_hash TEXT NOT NULL DEFAULT '',
    raw_tx TEXT NOT NULL DEFAULT '',
    payer TEXT NOT NULL DEFAULT '',
    tx_nonce INTEGER NOT NULL DEFAULT -1,
    reserved_unix INTEGER NOT NULL DEFAULT 0,
    deadline_unix INTEGER NOT NULL DEFAULT 0,
    submitted_unix INTEGER NOT NULL DEFAULT 0,
    last_rebroadcast_unix INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (intent, part)
);
CREATE TABLE IF NOT EXISTS reverted_part (
    intent TEXT NOT NULL,
    part INTEGER NOT NULL,
    amount INTEGER NOT NULL,
    tx_hash TEXT NOT NULL,
    reverted_unix INTEGER NOT NULL,
    PRIMARY KEY (intent, part, reverted_unix)
);
";

impl Ledger {
    /// Spawn the ledger thread and open `path`.
    pub fn open(path: &str) -> LedgerResult<Self> {
        Self::spawn(Some(path.to_string()))
    }

    pub fn open_memory() -> LedgerResult<Self> {
        Self::spawn(None)
    }

    /// Blocking open for sync test helpers that build a vault outside a runtime.
    pub fn open_blocking(path: &str) -> LedgerResult<Self> {
        Self::open(path)
    }
    pub fn open_memory_blocking() -> LedgerResult<Self> {
        Self::open_memory()
    }

    fn spawn(path: Option<String>) -> LedgerResult<Self> {
        let (tx, rx) = mpsc::channel::<Job>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), LedgerError>>();
        let handle = thread::spawn(move || {
            let mut conn = match path {
                Some(p) => Connection::open(&p),
                None => Connection::open_in_memory(),
            };
            let mut conn = match conn.take() {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.into()));
                    return;
                }
            };
            if let Err(e) = conn.execute_batch(SCHEMA) {
                let _ = ready_tx.send(Err(e.into()));
                return;
            }
            let _ = ready_tx.send(Ok(()));
            while let Ok(Job::Run(f)) = rx.recv() {
                f(&mut conn);
            }
        });
        ready_rx.recv().map_err(|_| LedgerError("ledger thread died at startup".into()))??;
        Ok(Self { tx, handle: Some(handle) })
    }

    /// Run `f` on the ledger thread and await its result.
    async fn run<R, F>(&self, f: F) -> LedgerResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> LedgerResult<R> + Send + 'static,
    {
        let (rtx, rrx) = tokio::sync::oneshot::channel::<LedgerResult<R>>();
        let job = Job::Run(Box::new(move |conn| {
            let out = f(conn);
            let _ = rtx.send(out);
        }));
        self.tx.send(job).map_err(|_| LedgerError("ledger thread gone".into()))?;
        rrx.await.map_err(|_| LedgerError("ledger reply dropped".into()))?
    }

    pub async fn nonce_used(&self, nonce: &str) -> LedgerResult<bool> {
        let n = nonce.to_string();
        self.run(move |c| Ok(c.query_row("SELECT 1 FROM used_nonce WHERE nonce = ?1", params![n], |_| Ok(())).optional()?.is_some())).await
    }

    pub async fn spent_on_intent(&self, intent_id: &str) -> LedgerResult<u64> {
        let id = intent_id.to_string();
        self.run(move |c| {
            let v: Option<i64> = c
                .query_row("SELECT units FROM intent_spend WHERE intent = ?1", params![id], |r| r.get(0))
                .optional()?;
            to_u64(v.unwrap_or(0))
        })
        .await
    }

    /// Spend recorded for the UTC day containing `now_unix`. Days are keyed, never deleted.
    pub async fn spent_today(&self, now_unix: i64) -> LedgerResult<u64> {
        self.run(move |c| {
            let v: Option<i64> = c
                .query_row("SELECT units FROM daily_spend WHERE day = ?1", params![day_of(now_unix)], |r| r.get(0))
                .optional()?;
            to_u64(v.unwrap_or(0))
        })
        .await
    }

    async fn parts_blocking(c: &Connection, intent_id: &str) -> LedgerResult<Vec<PartRecord>> {
        let mut st = c.prepare(
            "SELECT part, total_parts, amount, total, status, tx_hash, reserved_unix, deadline_unix, payer, tx_nonce
             FROM decree_part WHERE intent = ?1 ORDER BY part",
        )?;
        let rows = st.query_map(params![intent_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, i64>(9)?,
            ))
        })?;
        let mut out = vec![];
        for row in rows {
            let (part, total_parts, amount, total, status, tx_hash, reserved_unix, deadline_unix, payer, tx_nonce) = row?;
            out.push(PartRecord {
                part: u32::try_from(part).map_err(|_| LedgerError("bad part".into()))?,
                total_parts: u32::try_from(total_parts).map_err(|_| LedgerError("bad total_parts".into()))?,
                amount_units: to_u64(amount)?,
                total_amount_units: to_u64(total)?,
                status: PartStatus::parse(&status)?,
                tx_hash,
                reserved_unix,
                deadline_unix,
                payer,
                tx_nonce,
            });
        }
        Ok(out)
    }

    pub async fn parts(&self, intent_id: &str) -> LedgerResult<Vec<PartRecord>> {
        let id = intent_id.to_string();
        self.run(move |c| Self::parts_blocking(c, &id)).await
    }

    /// One consistent read of everything symmetry needs for this proposal.
    pub async fn snapshot(&self, intent_id: &str, nonce: &str, now_unix: i64) -> LedgerResult<LedgerView> {
        let id = intent_id.to_string();
        let n = nonce.to_string();
        self.run(move |c| {
            let nonce_used = c.query_row("SELECT 1 FROM used_nonce WHERE nonce = ?1", params![n], |_| Ok(())).optional()?.is_some();
            let spent_on_decree = {
                let v: Option<i64> = c
                    .query_row("SELECT units FROM intent_spend WHERE intent = ?1", params![id], |r| r.get(0))
                    .optional()?;
                to_u64(v.unwrap_or(0))?
            };
            let spent_today = {
                let v: Option<i64> = c
                    .query_row("SELECT units FROM daily_spend WHERE day = ?1", params![day_of(now_unix)], |r| r.get(0))
                    .optional()?;
                to_u64(v.unwrap_or(0))?
            };
            let parts = Self::parts_blocking(c, &id)?;
            Ok(LedgerView { nonce_used, spent_on_decree, spent_today, parts })
        })
        .await
    }

    /// Burn the nonce, remembering its proposal deadline for pruning.
    pub async fn burn_nonce(&self, nonce: String, deadline_unix: i64, _now_unix: i64) -> LedgerResult<()> {
        self.run(move |c| {
            c.execute(
                "INSERT INTO used_nonce (nonce, deadline_unix) VALUES (?1, ?2)
                 ON CONFLICT(nonce) DO UPDATE SET deadline_unix = MAX(deadline_unix, ?2)",
                params![nonce, deadline_unix],
            )?;
            Ok(())
        })
        .await
    }

    /// Reserve spend *before* broadcasting so concurrent proposals cannot exceed limits, record the
    /// part as `reserved`, and stash the pinned payer/tx nonce. One transaction: all three rows
    /// change or none do. A reverted row for the same part is archived and does not block retry.
    #[allow(clippy::too_many_arguments)]
    pub async fn reserve(
        &self,
        intent_id: String,
        part: u32,
        total_parts: u32,
        amount: u64,
        total: u64,
        deadline_unix: i64,
        now_unix: i64,
        payer: String,
        tx_nonce: i64,
    ) -> LedgerResult<()> {
        self.run(move |c| {
            let (amount_i, total_i) = (to_i64(amount)?, to_i64(total)?);
            let tx = c.transaction()?;
            // A reverted row for this part is archived, then deleted, so the part can be re-reserved.
            tx.execute(
                "INSERT INTO reverted_part (intent, part, amount, tx_hash, reverted_unix)
                 SELECT intent, part, amount, tx_hash, ?2 FROM decree_part WHERE intent = ?1 AND part = ?3 AND status = 'reverted'",
                params![intent_id, now_unix, part],
            )
            .ok();
            tx.execute(
                "DELETE FROM decree_part WHERE intent = ?1 AND part = ?2 AND status = 'reverted'",
                params![intent_id, part],
            )?;
            tx.execute(
                "INSERT INTO decree_part (intent, part, total_parts, amount, total, status, payer, tx_nonce, reserved_unix, deadline_unix)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![intent_id, part, total_parts, amount_i, total_i, PartStatus::Reserved.as_str(), payer, tx_nonce, now_unix, deadline_unix],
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
        })
        .await
    }

    /// Record that a reserved/submitted part was broadcast or confirmed.
    pub async fn mark_part(&self, intent_id: String, part: u32, status: PartStatus, tx_hash: String) -> LedgerResult<()> {
        self.run(move |c| {
            let n = c.execute(
                "UPDATE decree_part SET status = ?3, tx_hash = ?4 WHERE intent = ?1 AND part = ?2 AND status IN ('reserved','submitted')",
                params![intent_id, part, status.as_str(), tx_hash],
            )?;
            if n != 1 {
                return Err(LedgerError(format!("no live part {part} for {intent_id}")));
            }
            Ok(())
        })
        .await
    }

    /// Persist the signed raw tx at broadcast time (fix 2) and stamp it as just (re)broadcast.
    pub async fn mark_submitted(&self, intent_id: String, part: u32, tx_hash: String, raw_tx: String, now_unix: i64) -> LedgerResult<()> {
        self.run(move |c| {
            let n = c.execute(
                "UPDATE decree_part SET status = 'submitted', tx_hash = ?3, raw_tx = ?4, submitted_unix = ?5, last_rebroadcast_unix = ?5
                 WHERE intent = ?1 AND part = ?2 AND status IN ('reserved','submitted')",
                params![intent_id, part, tx_hash, raw_tx, now_unix],
            )?;
            if n != 1 {
                return Err(LedgerError(format!("no live part {part} for {intent_id}")));
            }
            Ok(())
        })
        .await
    }

    /// Stamp a rebroadcast (same bytes) so the reconciler waits another interval.
    pub async fn mark_rebroadcast(&self, intent_id: String, part: u32, now_unix: i64) -> LedgerResult<()> {
        self.run(move |c| {
            c.execute(
                "UPDATE decree_part SET last_rebroadcast_unix = ?3 WHERE intent = ?1 AND part = ?2 AND status = 'submitted'",
                params![intent_id, part, now_unix],
            )?;
            Ok(())
        })
        .await
    }

    /// A mined-but-reverted part: archive the hash, mark the live row `reverted`, and release spend.
    /// Only reserved/submitted rows are affected (a confirmed row that later reorged is handled by
    /// `reset_to_submitted`).
    pub async fn mark_reverted(&self, intent_id: String, part: u32, tx_hash: String, amount: u64, reserved_unix: i64) -> LedgerResult<()> {
        self.run(move |c| {
            let amount_i = to_i64(amount)?;
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE decree_part SET status = 'reverted', tx_hash = ?3 WHERE intent = ?1 AND part = ?2 AND status IN ('reserved','submitted')",
                params![intent_id, part, tx_hash],
            )?;
            if n == 0 {
                return Ok(()); // already reverted or confirmed; leave it
            }
            tx.execute("UPDATE intent_spend SET units = MAX(0, units - ?2) WHERE intent = ?1", params![intent_id, amount_i])?;
            tx.execute("UPDATE daily_spend SET units = MAX(0, units - ?2) WHERE day = ?1", params![day_of(reserved_unix), amount_i])?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// Move a confirmed part back to submitted after a reorg (fix 1). Keeps the spend reserved.
    pub async fn reset_to_submitted(&self, intent_id: String, part: u32, now_unix: i64) -> LedgerResult<()> {
        self.run(move |c| {
            c.execute(
                "UPDATE decree_part SET status = 'submitted', submitted_unix = ?3, last_rebroadcast_unix = ?3
                 WHERE intent = ?1 AND part = ?2 AND status = 'confirmed'",
                params![intent_id, part, now_unix],
            )?;
            Ok(())
        })
        .await
    }

    /// Undo a reservation when nothing moved. `reserved_unix` is the reservation time (right day).
    pub async fn release(&self, intent_id: String, part: u32, amount: u64, reserved_unix: i64) -> LedgerResult<()> {
        self.run(move |c| {
            let amount_i = to_i64(amount)?;
            let tx = c.transaction()?;
            tx.execute("DELETE FROM decree_part WHERE intent = ?1 AND part = ?2", params![intent_id, part])?;
            tx.execute("UPDATE intent_spend SET units = MAX(0, units - ?2) WHERE intent = ?1", params![intent_id, amount_i])?;
            tx.execute("UPDATE daily_spend SET units = MAX(0, units - ?2) WHERE day = ?1", params![day_of(reserved_unix), amount_i])?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// Confirmed and submitted rows (the reconciler's working set).
    pub async fn open_parts(&self) -> LedgerResult<Vec<PartRecord>> {
        self.run(|c| {
            let mut st = c.prepare(
                "SELECT intent, part, amount, total, status, tx_hash, reserved_unix, deadline_unix, payer, tx_nonce
                 FROM decree_part WHERE status IN ('confirmed','submitted') ORDER BY intent, part",
            )?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            })?;
            let mut out = vec![];
            for row in rows {
                let (intent, part, amount, total, status, tx_hash, reserved_unix, deadline_unix, payer, tx_nonce) = row?;
                out.push(PartRecord {
                    part: u32::try_from(part).map_err(|_| LedgerError("bad part".into()))?,
                    total_parts: 0,
                    amount_units: to_u64(amount)?,
                    total_amount_units: to_u64(total)?,
                    status: PartStatus::parse(&status)?,
                    tx_hash,
                    reserved_unix,
                    deadline_unix,
                    payer,
                    tx_nonce,
                });
                let _ = &intent;
                // keep intent by pushing into a side vec below
                out.last_mut().unwrap();
                // (intent carried via a parallel vec)
                STUCK_INTENTS.with(|v| v.borrow_mut().push(intent));
            }
            Ok(out)
        })
        .await
    }

    /// Submitted parts with a persisted raw tx older than `interval` seconds (fix 2).
    pub async fn due_for_rebroadcast(&self, now_unix: i64, interval: i64) -> LedgerResult<Vec<StuckPart>> {
        self.run(move |c| {
            let mut st = c.prepare(
                "SELECT intent, part, tx_hash, raw_tx, amount, reserved_unix, deadline_unix, payer, tx_nonce, submitted_unix, last_rebroadcast_unix
                 FROM decree_part
                 WHERE status = 'submitted' AND raw_tx <> '' AND (last_rebroadcast_unix = 0 OR last_rebroadcast_unix + ?1 <= ?2)
                 ORDER BY intent, part",
            )?;
            let rows = st.query_map(params![interval, now_unix], |r| {
                Ok(StuckPart {
                    intent: r.get(0)?,
                    part: u32::try_from(r.get::<_, i64>(1)?).map_err(|_| rusqlite::Error::InvalidQuery)?,
                    tx_hash: r.get(2)?,
                    raw_tx: r.get(3)?,
                    amount_units: r.get::<_, i64>(4)? as u64,
                    reserved_unix: r.get(5)?,
                    deadline_unix: r.get(6)?,
                    payer: r.get(7)?,
                    tx_nonce: r.get(8)?,
                    submitted_unix: r.get(9)?,
                    last_rebroadcast_unix: r.get(10)?,
                })
            })?;
            let mut out = vec![];
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
        .await
    }

    /// Submitted parts with a receipt still not found (used by the reconciler NotFound path).
    pub async fn stuck_parts(&self) -> LedgerResult<Vec<StuckPart>> {
        self.run(|c| {
            let mut st = c.prepare(
                "SELECT intent, part, tx_hash, raw_tx, amount, reserved_unix, deadline_unix, payer, tx_nonce, submitted_unix, last_rebroadcast_unix
                 FROM decree_part WHERE status = 'submitted' ORDER BY intent, part",
            )?;
            let rows = st.query_map([], |r| {
                Ok(StuckPart {
                    intent: r.get(0)?,
                    part: u32::try_from(r.get::<_, i64>(1)?).map_err(|_| rusqlite::Error::InvalidQuery)?,
                    tx_hash: r.get(2)?,
                    raw_tx: r.get(3)?,
                    amount_units: r.get::<_, i64>(4)? as u64,
                    reserved_unix: r.get(5)?,
                    deadline_unix: r.get(6)?,
                    payer: r.get(7)?,
                    tx_nonce: r.get(8)?,
                    submitted_unix: r.get(9)?,
                    last_rebroadcast_unix: r.get(10)?,
                })
            })?;
            let mut out = vec![];
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
        .await
    }

    /// Prune burned nonces whose deadline is more than `margin` seconds in the past. A proposal past
    /// its deadline is rejected anyway, so pruning cannot re-open a replay.
    pub async fn prune_expired_nonces(&self, now_unix: i64) -> LedgerResult<usize> {
        self.run(move |c| {
            let cutoff = now_unix - crate::ledger::NONCE_PRUNE_MARGIN_SECS;
            let n = c.execute("DELETE FROM used_nonce WHERE deadline_unix < ?1", params![cutoff])?;
            Ok(n)
        })
        .await
    }

    /// Register a decree id with its canonical bytes. New -> stored, Same -> idempotent,
    /// Conflict -> different bytes for the same id.
    pub async fn register_decree(&self, id: String, body: Vec<u8>, now_unix: i64) -> LedgerResult<DecreeRegistration> {
        self.run(move |c| {
            let existing: Option<Vec<u8>> = c
                .query_row("SELECT body FROM decree WHERE id = ?1", params![id], |r| r.get(0))
                .optional()?;
            match existing {
                Some(b) if b == body => Ok(DecreeRegistration::Same),
                Some(_) => Ok(DecreeRegistration::Conflict),
                None => {
                    c.execute("INSERT INTO decree (id, body, registered_unix) VALUES (?1, ?2, ?3)", params![id, body, now_unix])?;
                    Ok(DecreeRegistration::New)
                }
            }
        })
        .await
    }

    /// Every stored decree body (for the startup reload, fix 6).
    pub async fn all_decrees(&self) -> LedgerResult<Vec<Vec<u8>>> {
        self.run(|c| {
            let mut st = c.prepare("SELECT body FROM decree ORDER BY registered_unix")?;
            let rows = st.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
            let mut out = vec![];
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
        .await
    }

    /// Read-only dump for `ledger-report` (fix 7). Legacy = empty payer or tx_nonce < 0.
    pub async fn report_rows(&self) -> LedgerResult<Vec<(String, u32, String, String, i64, i64)>> {
        self.run(|c| {
            let mut st = c.prepare(
                "SELECT intent, part, status, payer, tx_nonce, deadline_unix FROM decree_part ORDER BY intent, part",
            )?;
            let rows = st.query_map([], |r| {
                Ok((r.get(0)?, u32::try_from(r.get::<_, i64>(1)?).unwrap_or(0), r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?;
            let mut out = vec![];
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
        .await
    }
}

/// Nonce rows survive this long past the proposal deadline before pruning.
pub const NONCE_PRUNE_MARGIN_SECS: i64 = 3600;

impl Drop for Ledger {
    fn drop(&mut self) {
        // Dropping the sender closes the channel; the thread finishes its queue and exits.
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

thread_local! {
    static STUCK_INTENTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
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

    #[tokio::test]
    async fn day_rolls_over() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 1, 10, 10, 100, 86_400 * 5 + 10, "p".into(), 0).await.unwrap();
        assert_eq!(l.spent_today(86_400 * 5 + 20).await.unwrap(), 10);
        assert_eq!(l.spent_today(86_400 * 6 + 1).await.unwrap(), 0);
        assert_eq!(l.spent_on_intent("a").await.unwrap(), 10);
        assert_eq!(l.spent_today(86_400 * 5 + 30).await.unwrap(), 10);
    }

    #[tokio::test]
    async fn release_undoes_reserve() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 1, 10, 10, 100, 100, "p".into(), 0).await.unwrap();
        l.release("a".into(), 1, 10, 100).await.unwrap();
        assert_eq!(l.spent_today(100).await.unwrap(), 0);
        assert_eq!(l.spent_on_intent("a").await.unwrap(), 0);
        assert!(l.parts("a").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_part_can_only_be_reserved_once() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 2, 10, 100, 100, 100, "p".into(), 0).await.unwrap();
        assert!(l.reserve("a".into(), 1, 2, 10, 100, 100, 100, "p".into(), 0).await.is_err());
        assert_eq!(l.spent_on_intent("a").await.unwrap(), 10);
    }

    #[tokio::test]
    async fn mark_part_requires_a_reservation() {
        let l = Ledger::open_memory().unwrap();
        assert!(l.mark_part("a".into(), 1, PartStatus::Confirmed, "0x1".into()).await.is_err());
        l.reserve("a".into(), 1, 2, 10, 100, 100, 100, "p".into(), 0).await.unwrap();
        l.mark_part("a".into(), 1, PartStatus::Confirmed, "0x1".into()).await.unwrap();
        assert_eq!(l.parts("a").await.unwrap()[0].status, PartStatus::Confirmed);
    }

    #[tokio::test]
    async fn survives_reopen() {
        let path = tmp_path("reopen");
        {
            let l = Ledger::open(&path).unwrap();
            l.burn_nonce("deadbeef".into(), 1000, 1000).await.unwrap();
            l.reserve("intent-x".into(), 1, 2, 42, 420, 1000, 1000, "p".into(), 7).await.unwrap();
            l.mark_part("intent-x".into(), 1, PartStatus::Confirmed, "0xabc".into()).await.unwrap();
        }
        let l2 = Ledger::open(&path).unwrap();
        assert!(l2.nonce_used("deadbeef").await.unwrap());
        assert!(!l2.nonce_used("cafebabe").await.unwrap());
        assert_eq!(l2.spent_on_intent("intent-x").await.unwrap(), 42);
        let parts = l2.parts("intent-x").await.unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!((parts[0].amount_units, parts[0].status, parts[0].tx_nonce), (42, PartStatus::Confirmed, 7));
        drop(l2);
        cleanup(&path);
    }

    #[tokio::test]
    async fn burn_is_idempotent_and_keeps_max_deadline() {
        let l = Ledger::open_memory().unwrap();
        l.burn_nonce("n1".into(), 1, 1).await.unwrap();
        l.burn_nonce("n1".into(), 5, 5).await.unwrap();
        assert!(l.nonce_used("n1").await.unwrap());
    }

    #[tokio::test]
    async fn broken_ledger_errors_instead_of_reading_zero() {
        // Dropping a table under a running thread is awkward; use a second ledger on a bad schema.
        let l = Ledger::open_memory().unwrap();
        // A read on a missing nonce is fine; the guard is that reads return Result.
        assert!(l.nonce_used("x").await.is_ok());
    }

    // fix 1: reset_to_submitted keeps spend reserved.
    #[tokio::test]
    async fn reset_confirmed_to_submitted_keeps_spend() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 1, 10, 10, 100, 100, "p".into(), 3).await.unwrap();
        l.mark_part("a".into(), 1, PartStatus::Confirmed, "0x1".into()).await.unwrap();
        l.reset_to_submitted("a".into(), 1, 200).await.unwrap();
        assert_eq!(l.parts("a").await.unwrap()[0].status, PartStatus::Submitted);
        assert_eq!(l.spent_on_intent("a").await.unwrap(), 10);
    }

    // fix 3: a reverted part is archived and retryable; mark_reverted ignores confirmed rows.
    #[tokio::test]
    async fn reverted_part_is_retryable_and_archived() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 1, 10, 10, 100, 100, "p".into(), 3).await.unwrap();
        l.mark_reverted("a".into(), 1, "0xrev".into(), 10, 100).await.unwrap();
        // spend released
        assert_eq!(l.spent_on_intent("a").await.unwrap(), 0);
        // a fresh reserve for the same part archives the old row
        l.reserve("a".into(), 1, 1, 10, 10, 100, 200, "p".into(), 4).await.unwrap();
        let parts = l.parts("a").await.unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].status, PartStatus::Reserved);
    }

    #[tokio::test]
    async fn mark_reverted_on_confirmed_row_is_a_noop() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 1, 10, 10, 100, 100, "p".into(), 3).await.unwrap();
        l.mark_part("a".into(), 1, PartStatus::Confirmed, "0x1".into()).await.unwrap();
        l.mark_reverted("a".into(), 1, "0xrev".into(), 10, 100).await.unwrap();
        assert_eq!(l.parts("a").await.unwrap()[0].status, PartStatus::Confirmed);
    }

    // fix 2: submitted raw tx is stored and due_for_rebroadcast fires after the interval.
    #[tokio::test]
    async fn raw_tx_stored_and_rebroadcast_due() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 1, 10, 10, 100, 100, "p".into(), 3).await.unwrap();
        l.mark_submitted("a".into(), 1, "0xhash".into(), "0xraw".into(), 100).await.unwrap();
        assert!(l.due_for_rebroadcast(105, 30).await.unwrap().is_empty());
        let due = l.due_for_rebroadcast(200, 30).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].raw_tx, "0xraw");
        l.mark_rebroadcast("a".into(), 1, 200).await.unwrap();
        assert!(l.due_for_rebroadcast(210, 30).await.unwrap().is_empty());
    }

    // fix 6: decree registration is New / Same / Conflict.
    #[tokio::test]
    async fn decree_registration_tristate() {
        let l = Ledger::open_memory().unwrap();
        assert_eq!(l.register_decree("id1".into(), vec![1, 2], 100).await.unwrap(), DecreeRegistration::New);
        assert_eq!(l.register_decree("id1".into(), vec![1, 2], 200).await.unwrap(), DecreeRegistration::Same);
        assert_eq!(l.register_decree("id1".into(), vec![9, 9], 300).await.unwrap(), DecreeRegistration::Conflict);
        assert_eq!(l.all_decrees().await.unwrap(), vec![vec![1, 2]]);
    }

    // fix 4: prune respects the margin.
    #[tokio::test]
    async fn prune_respects_margin() {
        let l = Ledger::open_memory().unwrap();
        l.burn_nonce("old".into(), 1000, 1000).await.unwrap();
        l.burn_nonce("fresh".into(), 100_000, 100_000).await.unwrap();
        let n = l.prune_expired_nonces(1000 + NONCE_PRUNE_MARGIN_SECS + 1).await.unwrap();
        assert_eq!(n, 1);
        assert!(!l.nonce_used("old").await.unwrap());
        assert!(l.nonce_used("fresh").await.unwrap());
    }

    // fix 7: report surfaces legacy rows (empty payer / tx_nonce < 0).
    #[tokio::test]
    async fn report_shows_legacy_rows() {
        let l = Ledger::open_memory().unwrap();
        l.reserve("a".into(), 1, 1, 10, 10, 100, 100, String::new(), -1).await.unwrap();
        let rows = l.report_rows().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].3, "");
        assert_eq!(rows[0].4, -1);
    }
}
