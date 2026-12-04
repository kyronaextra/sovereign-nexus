//! Durable ledger backed by SQLite on a dedicated thread: nonce replay protection, the decree
//! registry, per-decree and per-UTC-day totals, per-decree part records and submitted-part
//! reconciliation. State survives restarts. `:memory:` is supported for tests and `check`.
//!
//! FAIL CLOSED: every read and write returns a `Result`. The vault turns any ledger error into a
//! `LEDGER_UNAVAILABLE` rejection *before* anything is signed. A ledger error must never read as
//! "nothing spent" or "nonce unused".
//!
//! Off the async runtime (fix 8): the `Connection` lives on its own thread. Each public method
//! sends a closure over an mpsc channel and awaits the reply, so a slow `synchronous = FULL` write
//! cannot stall a tokio worker. The atomic unit `verify + burn + reserve` is one `apply` closure
//! executed on that thread, so it stays atomic under the vault lock without an in-memory cache.

use rusqlite::{params, Connection, OptionalExtension};
use std::sync::mpsc;
use tokio::sync::oneshot;

pub type LedgerResult<T> = Result<T, LedgerError>;

#[derive(Debug, thiserror::Error)]
#[error("ledger: {0}")]
pub struct LedgerError(String);

impl From<rusqlite::Error> for LedgerError {
    fn from(e: rusqlite::Error) -> Self {
        LedgerError(e.to_string())
    }
}

impl LedgerError {
    pub fn from_msg(s: impl Into<String>) -> Self {
        LedgerError(s.into())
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
    /// Mined with receipt status = failure. Spend released; the hash is kept for the record.
    Reverted,
}

impl PartStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PartStatus::Reserved => "reserved",
            PartStatus::Submitted => "submitted",
            PartStatus::Confirmed => "confirmed",
            PartStatus::Reverted => "reverted",
        }
    }
    fn parse(s: &str) -> LedgerResult<Self> {
        match s {
            "reserved" => Ok(PartStatus::Reserved),
            "submitted" => Ok(PartStatus::Submitted),
            "confirmed" => Ok(PartStatus::Confirmed),
            "reverted" => Ok(PartStatus::Reverted),
            other => Err(LedgerError::from_msg(format!("unknown part status {other:?}"))),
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
}

impl PartRecord {
    /// A reverted part moved nothing and its spend was released: for the split rules it is as if
    /// it was never attempted, so the same part can be retried with a fresh proposal.
    pub fn is_live(&self) -> bool {
        self.status != PartStatus::Reverted
    }
}

/// Outcome of persisting a decree registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecreeRegistration {
    /// First time this id was seen.
    New,
    /// Same id, byte-identical decree (e.g. JANA re-registering after a JANUS restart).
    Same,
    /// Same id, different content: refused.
    Conflict,
}

/// Burned nonces are pruned only this long after their proposal deadline, so a wall clock that
/// steps backwards by less than this cannot re-open a pruned nonce for replay.
pub const NONCE_PRUNE_MARGIN_SECS: i64 = 3_600;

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
    /// The LIVE record for part `n` (reverted attempts are ignored: they moved nothing).
    pub fn part(&self, n: u32) -> Option<&PartRecord> {
        self.parts.iter().find(|p| p.part == n && p.is_live())
    }
    /// True when any part of the decree is reserved, submitted or confirmed.
    pub fn has_live_parts(&self) -> bool {
        self.parts.iter().any(PartRecord::is_live)
    }
}

/// A `submitted` part the reconciler must look up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuePart {
    pub intent: String,
    pub part: u32,
    pub amount_units: u64,
    pub tx_hash: String,
    pub reserved_unix: i64,
    pub deadline_unix: i64,
    /// Payer address (0x hex) and the payer nonce the tx was pinned to.
    pub payer: String,
    pub tx_nonce: i64,
    pub status: PartStatus,
    /// Signed raw tx (0x hex) kept for re-broadcast ('' for rows from before round 3).
    pub raw_tx: String,
    pub last_broadcast_unix: i64,
    /// Block the CONFIRMED receipt was in (0 when not confirmed).
    pub mined_block: u64,
}

/// One row of the read-only operator report (`janus-vault ledger-report`).
#[derive(Debug, Clone, serde::Serialize)]
pub struct ReportRow {
    pub intent: String,
    pub part: u32,
    pub status: String,
    pub amount_units: i64,
    pub tx_hash: String,
    pub payer: String,
    pub tx_nonce: i64,
    pub reserved_unix: i64,
    pub deadline_unix: i64,
    pub has_raw_tx: bool,
    /// Created before round 2/3: no payer / pinned nonce / raw tx, so the reconciler can never
    /// prove it dead or re-broadcast it. Needs an operator.
    pub legacy: bool,
    /// Lumina glyph trace of this open part (display only, derived from the row; nothing is stored).
    pub glyph_trace: String,
}

/// One unit of work for the ledger thread. The closure carries its own reply channel, so any
/// result type can come back without a per-type variant.
enum Job {
    Run(Box<dyn FnOnce(&mut Connection) + Send>),
    Shutdown,
}

fn day_of(now_unix: i64) -> i64 {
    now_unix.div_euclid(86_400)
}

fn to_i64(v: u64) -> LedgerResult<i64> {
    i64::try_from(v).map_err(|_| LedgerError::from_msg(format!("amount {v} does not fit the ledger")))
}

fn to_u64(v: i64) -> LedgerResult<u64> {
    u64::try_from(v).map_err(|_| LedgerError::from_msg(format!("negative ledger value {v}")))
}

pub struct Ledger {
    tx: mpsc::Sender<Job>,
    /// Join handle of the thread; kept so `Drop` can wait for the last commit.
    join: Option<std::thread::JoinHandle<()>>,
}

fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    // synchronous = FULL: a committed spend/nonce survives power loss, not just a process crash.
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = FULL;
         CREATE TABLE IF NOT EXISTS used_nonce (nonce TEXT PRIMARY KEY, deadline_unix INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS intent_spend (intent TEXT PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
         CREATE TABLE IF NOT EXISTS daily_spend (day INTEGER PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
         CREATE TABLE IF NOT EXISTS decree (id TEXT PRIMARY KEY, raw BLOB NOT NULL);
         CREATE TABLE IF NOT EXISTS decree_part (
             intent TEXT NOT NULL,
             part INTEGER NOT NULL,
             total_parts INTEGER NOT NULL,
             amount INTEGER NOT NULL,
             total INTEGER NOT NULL,
             status TEXT NOT NULL,
             tx_hash TEXT NOT NULL DEFAULT '',
             reserved_unix INTEGER NOT NULL DEFAULT 0,
             deadline_unix INTEGER NOT NULL DEFAULT 0,
             payer TEXT NOT NULL DEFAULT '',
             tx_nonce INTEGER NOT NULL DEFAULT -1,
             raw_tx TEXT NOT NULL DEFAULT '',
             last_broadcast_unix INTEGER NOT NULL DEFAULT 0,
             mined_block INTEGER NOT NULL DEFAULT 0,
             token TEXT NOT NULL DEFAULT '',
             PRIMARY KEY (intent, part)
         );
         -- Per-token daily spend. The older `daily_spend` table is no longer read or written
         -- (legacy rows mixed every token's units, which is meaningless once 18-dec WETH exists).
         -- Opening an older file therefore resets the daily counter (documented in OPERATIONS.md).
         CREATE TABLE IF NOT EXISTS daily_spend_token (
             day INTEGER NOT NULL,
             token TEXT NOT NULL,
             units INTEGER NOT NULL CHECK (units >= 0),
             PRIMARY KEY (day, token)
         );
         -- History of reverted attempts, kept when a reverted part is retried.
         CREATE TABLE IF NOT EXISTS reverted_part (
             intent TEXT NOT NULL,
             part INTEGER NOT NULL,
             amount INTEGER NOT NULL,
             tx_hash TEXT NOT NULL,
             reserved_unix INTEGER NOT NULL,
             archived_unix INTEGER NOT NULL
         );",
    )
}

/// Add columns that round-1 databases lack. Runs after `migrate`. Only "duplicate column" (the
/// column is already there) is ignored; any other error fails the open (fail closed).
fn upgrade(conn: &Connection) -> LedgerResult<()> {
    for stmt in [
        "ALTER TABLE used_nonce ADD COLUMN deadline_unix INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE decree_part ADD COLUMN reserved_unix INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE decree_part ADD COLUMN deadline_unix INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE decree_part ADD COLUMN payer TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE decree_part ADD COLUMN tx_nonce INTEGER NOT NULL DEFAULT -1",
        "ALTER TABLE decree_part ADD COLUMN raw_tx TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE decree_part ADD COLUMN last_broadcast_unix INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE decree_part ADD COLUMN mined_block INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE decree_part ADD COLUMN token TEXT NOT NULL DEFAULT ''",
    ] {
        if let Err(e) = conn.execute(stmt, []) {
            if !e.to_string().contains("duplicate column") {
                return Err(e.into());
            }
        }
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS daily_spend_token (
             day INTEGER NOT NULL,
             token TEXT NOT NULL,
             units INTEGER NOT NULL CHECK (units >= 0),
             PRIMARY KEY (day, token)
         );",
    )?;
    Ok(())
}

/// Lowercase 0x address key for per-token daily spend.
fn token_key(token: &str) -> String {
    token.trim().to_ascii_lowercase()
}

fn add_daily_token(tx: &rusqlite::Transaction, day: i64, token: &str, amount_i: i64) -> LedgerResult<()> {
    if token.is_empty() {
        return Err(LedgerError::from_msg("daily spend requires a token address"));
    }
    let cur: i64 =
        tx.query_row("SELECT units FROM daily_spend_token WHERE day = ?1 AND token = ?2", params![day, token], |r| r.get(0)).optional()?.unwrap_or(0);
    let next = cur.checked_add(amount_i).ok_or_else(|| LedgerError::from_msg("daily spend overflow (i64)"))?;
    tx.execute(
        "INSERT INTO daily_spend_token (day, token, units) VALUES (?1, ?2, ?3)
         ON CONFLICT(day, token) DO UPDATE SET units = ?3",
        params![day, token, next],
    )?;
    Ok(())
}

fn sub_daily_token(tx: &rusqlite::Transaction, day: i64, token: &str, amount_i: i64) -> LedgerResult<()> {
    if token.is_empty() {
        // Legacy in-flight row from before the per-token table: the old `daily_spend` counter is
        // no longer used, so there is nothing to decrement.
        return Ok(());
    }
    tx.execute("UPDATE daily_spend_token SET units = MAX(0, units - ?3) WHERE day = ?1 AND token = ?2", params![day, token, amount_i])?;
    Ok(())
}

fn part_token(tx: &rusqlite::Transaction, intent: &str, part: u32) -> LedgerResult<String> {
    let v: Option<String> = tx.query_row("SELECT token FROM decree_part WHERE intent = ?1 AND part = ?2", params![intent, part], |r| r.get(0)).optional()?;
    Ok(token_key(&v.unwrap_or_default()))
}

fn is_memory_db(path: &str) -> bool {
    path == ":memory:" || (path.starts_with("file:") && path.contains("mode=memory"))
}

/// The filesystem path SQLite will actually use, or None when there is nothing on disk to secure
/// (in-memory databases, or a `file:` URI we cannot map to a local path, e.g. one with a host).
/// A `file:` URI such as `file:/x/l.sqlite?mode=rwc` or `file:///x/l.sqlite` maps to `/x/l.sqlite`;
/// it must never be created as a literal file named `file:...`.
fn ledger_fs_path(path: &str) -> Option<std::path::PathBuf> {
    if is_memory_db(path) {
        return None;
    }
    let Some(rest) = path.strip_prefix("file:") else {
        return Some(std::path::PathBuf::from(path));
    };
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let rest = match rest.strip_prefix("//") {
        // file:///abs/path (empty authority) or file://localhost/abs/path
        Some(after) => {
            let (host, tail) = after.split_at(after.find('/').unwrap_or(after.len()));
            if host.is_empty() || host == "localhost" {
                tail
            } else {
                return None;
            }
        }
        None => rest,
    };
    if rest.is_empty() || rest.contains('%') {
        return None; // percent-encoded or empty: do not guess
    }
    Some(std::path::PathBuf::from(rest))
}

fn chmod_0600(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)?.permissions();
        perms.set_mode(0o600);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Tighten the db and its SQLite sidecars to 0600. Fails closed: any chmod error is returned, so a
/// ledger that cannot be locked down is never used.
fn chmod_ledger_sidecars(path: &std::path::Path) -> LedgerResult<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut os = path.as_os_str().to_owned();
        os.push(suffix);
        let p = std::path::PathBuf::from(os);
        if p.exists() {
            chmod_0600(&p).map_err(|e| LedgerError::from_msg(format!("chmod 0600 {}: {e}", p.display())))?;
        }
    }
    Ok(())
}

/// Create every missing parent directory as 0700 (not just the leaf), create a new ledger file as
/// 0600, and tighten the db plus SQLite sidecars. Existing directories are left alone (they may hold
/// other files). In-memory databases are a no-op.
fn secure_ledger_files(path: &str) -> LedgerResult<()> {
    let Some(p) = ledger_fs_path(path) else {
        return Ok(());
    };
    if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        if !dir.exists() {
            let mut b = std::fs::DirBuilder::new();
            b.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                b.mode(0o700);
            }
            b.create(dir).map_err(|e| LedgerError::from_msg(format!("create {}: {e}", dir.display())))?;
        }
    }
    if !p.exists() {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        o.open(&p).map_err(|e| LedgerError::from_msg(format!("create {}: {e}", p.display())))?;
    }
    chmod_ledger_sidecars(&p)
}

fn open_conn(path: &str) -> LedgerResult<Connection> {
    secure_ledger_files(path)?;
    let mut conn = Connection::open(path)?;
    migrate(&mut conn)?;
    upgrade(&conn)?;
    // SQLite may have just created -wal/-shm with the process umask (often 0644). Fail closed.
    if let Some(p) = ledger_fs_path(path) {
        chmod_ledger_sidecars(&p)?;
    }
    Ok(conn)
}

impl Ledger {
    fn spawn(path: &str) -> LedgerResult<Self> {
        let mut conn = open_conn(path)?;
        let (tx, rx) = mpsc::channel::<Job>();
        let join = std::thread::Builder::new()
            .name("janus-ledger".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    match job {
                        Job::Run(f) => f(&mut conn),
                        Job::Shutdown => break,
                    }
                }
            })
            .map_err(|e| LedgerError::from_msg(e.to_string()))?;
        Ok(Self { tx, join: Some(join) })
    }

    /// Open a file-backed ledger on its own thread.
    pub async fn open(path: &str) -> LedgerResult<Self> {
        let path = path.to_string();
        // The constructor opens synchronously on a blocking thread too, so `open` is cheap.
        tokio::task::spawn_blocking(move || Self::spawn(&path)).await.map_err(|e| LedgerError::from_msg(e.to_string()))?
    }

    pub async fn open_memory() -> LedgerResult<Self> {
        Self::open(":memory:").await
    }

    /// Synchronous open for non-async callers (tests, tools). Do not call on a tokio worker.
    pub fn open_blocking(path: &str) -> LedgerResult<Self> {
        Self::spawn(path)
    }

    pub fn open_memory_blocking() -> LedgerResult<Self> {
        Self::spawn(":memory:")
    }

    /// Run `f` on the ledger thread and await its result. A dead thread (e.g. after a panic) or a
    /// lost reply is an error, never a default value: callers fail closed with LEDGER_UNAVAILABLE.
    async fn run<T, F>(&self, f: F) -> LedgerResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> LedgerResult<T> + Send + 'static,
    {
        let (out, rx) = oneshot::channel();
        let job: Box<dyn FnOnce(&mut Connection) + Send> = Box::new(move |c| {
            let _ = out.send(f(c));
        });
        self.tx.send(Job::Run(job)).map_err(|_| LedgerError::from_msg("ledger thread gone"))?;
        rx.await.map_err(|_| LedgerError::from_msg("ledger reply lost"))?
    }

    async fn read<T, F>(&self, f: F) -> LedgerResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> LedgerResult<T> + Send + 'static,
    {
        self.run(f).await
    }

    async fn apply<F>(&self, f: F) -> LedgerResult<()>
    where
        F: FnOnce(&mut Connection) -> LedgerResult<()> + Send + 'static,
    {
        self.run(f).await
    }

    pub async fn nonce_used(&self, nonce: String) -> LedgerResult<bool> {
        self.read(move |c| Ok(c.query_row("SELECT 1 FROM used_nonce WHERE nonce = ?1", params![nonce], |_| Ok(())).optional()?.is_some())).await
    }

    pub async fn spent_on_intent(&self, intent: String) -> LedgerResult<u64> {
        self.read(move |c| {
            let v: Option<i64> = c.query_row("SELECT units FROM intent_spend WHERE intent = ?1", params![intent], |r| r.get(0)).optional()?;
            to_u64(v.unwrap_or(0))
        })
        .await
    }

    /// Spend recorded for the UTC day containing `now_unix`. Days are keyed, never deleted, so a
    /// clock that steps backwards cannot zero the total.
    pub async fn spent_today(&self, now_unix: i64, token: String) -> LedgerResult<u64> {
        let token = token_key(&token);
        self.read(move |c| {
            let v: Option<i64> =
                c.query_row("SELECT units FROM daily_spend_token WHERE day = ?1 AND token = ?2", params![day_of(now_unix), token], |r| r.get(0)).optional()?;
            to_u64(v.unwrap_or(0))
        })
        .await
    }

    fn parts_inner(c: &Connection, intent: &str) -> LedgerResult<Vec<PartRecord>> {
        let mut st = c.prepare("SELECT part, total_parts, amount, total, status, tx_hash, reserved_unix FROM decree_part WHERE intent = ?1 ORDER BY part")?;
        let rows = st.query_map(params![intent], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })?;
        let mut out = vec![];
        for row in rows {
            let (part, total_parts, amount, total, status, tx_hash, reserved_unix) = row?;
            out.push(PartRecord {
                part: u32::try_from(part).map_err(|_| LedgerError::from_msg("bad part"))?,
                total_parts: u32::try_from(total_parts).map_err(|_| LedgerError::from_msg("bad total_parts"))?,
                amount_units: to_u64(amount)?,
                total_amount_units: to_u64(total)?,
                status: PartStatus::parse(&status)?,
                tx_hash,
                reserved_unix,
            });
        }
        Ok(out)
    }

    pub async fn parts(&self, intent: String) -> LedgerResult<Vec<PartRecord>> {
        self.read(move |c| Self::parts_inner(c, &intent)).await
    }

    /// One consistent read of everything symmetry needs for this proposal.
    pub async fn snapshot(&self, intent: String, nonce: String, now_unix: i64, token: String) -> LedgerResult<LedgerView> {
        let token = token_key(&token);
        self.read(move |c| {
            let nonce_used = c.query_row("SELECT 1 FROM used_nonce WHERE nonce = ?1", params![nonce], |_| Ok(())).optional()?.is_some();
            let spent: Option<i64> = c.query_row("SELECT units FROM intent_spend WHERE intent = ?1", params![intent], |r| r.get(0)).optional()?;
            let today: Option<i64> =
                c.query_row("SELECT units FROM daily_spend_token WHERE day = ?1 AND token = ?2", params![day_of(now_unix), token], |r| r.get(0)).optional()?;
            Ok(LedgerView {
                nonce_used,
                spent_on_decree: to_u64(spent.unwrap_or(0))?,
                spent_today: to_u64(today.unwrap_or(0))?,
                parts: Self::parts_inner(c, &intent)?,
            })
        })
        .await
    }

    /// Burn the nonce, remembering the proposal deadline so the row can be pruned later.
    pub async fn burn_nonce(&self, nonce: String, deadline_unix: i64, now_unix: i64) -> LedgerResult<()> {
        let _ = now_unix;
        self.apply(move |c| {
            c.execute("INSERT OR IGNORE INTO used_nonce (nonce, deadline_unix) VALUES (?1, ?2)", params![nonce, deadline_unix])?;
            Ok(())
        })
        .await
    }

    /// Reserve spend *before* broadcasting so concurrent proposals cannot exceed limits, and record
    /// the part as `reserved`. One transaction: either all three rows change or none do. Fails if
    /// the part is already recorded (a part can only be paid once per decree).
    ///
    /// A previously REVERTED row for the same part is archived to `reverted_part` (its hash is
    /// kept) and replaced; any other existing row makes the reserve fail.
    #[allow(clippy::too_many_arguments)]
    pub async fn reserve(
        &self,
        intent: String,
        part: u32,
        total_parts: u32,
        amount: u64,
        total: u64,
        deadline_unix: i64,
        now_unix: i64,
        payer: String,
        tx_nonce: u64,
        token: String,
    ) -> LedgerResult<()> {
        let (amount_i, total_i, nonce_i) = (to_i64(amount)?, to_i64(total)?, to_i64(tx_nonce)?);
        let token = token_key(&token);
        if token.is_empty() {
            return Err(LedgerError::from_msg("reserve requires a token address"));
        }
        self.apply(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO reverted_part (intent, part, amount, tx_hash, reserved_unix, archived_unix)
                 SELECT intent, part, amount, tx_hash, reserved_unix, ?3 FROM decree_part
                 WHERE intent = ?1 AND part = ?2 AND status = 'reverted'",
                params![intent, part, now_unix],
            )?;
            tx.execute("DELETE FROM decree_part WHERE intent = ?1 AND part = ?2 AND status = 'reverted'", params![intent, part])?;
            tx.execute(
                "INSERT INTO decree_part (intent, part, total_parts, amount, total, status, reserved_unix, deadline_unix, payer, tx_nonce, token)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![intent, part, total_parts, amount_i, total_i, PartStatus::Reserved.as_str(), now_unix, deadline_unix, payer, nonce_i, token],
            )?;
            tx.execute(
                "INSERT INTO intent_spend (intent, units) VALUES (?1, ?2)
                 ON CONFLICT(intent) DO UPDATE SET units = units + ?2",
                params![intent, amount_i],
            )?;
            add_daily_token(&tx, day_of(now_unix), &token, amount_i)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// Record a status / hash change for a reserved part.
    pub async fn mark_part(&self, intent: String, part: u32, status: PartStatus, tx_hash: String) -> LedgerResult<()> {
        self.apply(move |c| {
            let n = c.execute(
                "UPDATE decree_part SET status = ?3, tx_hash = ?4 WHERE intent = ?1 AND part = ?2 AND status IN ('reserved', 'submitted')",
                params![intent, part, status.as_str(), tx_hash],
            )?;
            if n != 1 {
                return Err(LedgerError::from_msg(format!("no in-flight part {part} for {intent}")));
            }
            Ok(())
        })
        .await
    }

    /// Record a broadcast: status SUBMITTED, hash, the signed raw tx (for re-broadcast) and the
    /// broadcast time. Only from reserved/submitted.
    pub async fn mark_submitted(&self, intent: String, part: u32, tx_hash: String, raw_tx: String, now_unix: i64) -> LedgerResult<()> {
        self.apply(move |c| {
            let n = c.execute(
                "UPDATE decree_part SET status = 'submitted', tx_hash = ?3, raw_tx = ?4, last_broadcast_unix = ?5
                 WHERE intent = ?1 AND part = ?2 AND status IN ('reserved', 'submitted')",
                params![intent, part, tx_hash, raw_tx, now_unix],
            )?;
            if n != 1 {
                return Err(LedgerError::from_msg(format!("no in-flight part {part} for {intent}")));
            }
            Ok(())
        })
        .await
    }

    /// CONFIRMED at depth, remembering the block (for the reorg re-check). Only from in-flight.
    pub async fn mark_confirmed(&self, intent: String, part: u32, tx_hash: String, block: u64) -> LedgerResult<()> {
        let block_i = to_i64(block)?;
        self.apply(move |c| {
            let n = c.execute(
                "UPDATE decree_part SET status = 'confirmed', tx_hash = ?3, mined_block = ?4
                 WHERE intent = ?1 AND part = ?2 AND status IN ('reserved', 'submitted')",
                params![intent, part, tx_hash, block_i],
            )?;
            if n != 1 {
                return Err(LedgerError::from_msg(format!("no in-flight part {part} for {intent}")));
            }
            Ok(())
        })
        .await
    }

    /// Reorg: a CONFIRMED part whose receipt no longer holds goes back to SUBMITTED. The spend
    /// stays reserved (nothing is released here); the normal submitted path resolves it again.
    pub async fn reset_to_submitted(&self, intent: String, part: u32) -> LedgerResult<()> {
        self.apply(move |c| {
            let n = c.execute(
                "UPDATE decree_part SET status = 'submitted', mined_block = 0 WHERE intent = ?1 AND part = ?2 AND status = 'confirmed'",
                params![intent, part],
            )?;
            if n != 1 {
                return Err(LedgerError::from_msg(format!("no confirmed part {part} for {intent}")));
            }
            Ok(())
        })
        .await
    }

    /// Note a re-broadcast of the stored raw tx (the bytes are unchanged).
    pub async fn mark_rebroadcast(&self, intent: String, part: u32, now_unix: i64) -> LedgerResult<()> {
        self.apply(move |c| {
            c.execute(
                "UPDATE decree_part SET last_broadcast_unix = ?3 WHERE intent = ?1 AND part = ?2 AND status = 'submitted'",
                params![intent, part, now_unix],
            )?;
            Ok(())
        })
        .await
    }

    /// Mark a part reverted *and* release its spend in one transaction. The row stays so the
    /// reverted hash is preserved; a new part 1 can still be attempted later.
    pub async fn mark_reverted(&self, intent: String, part: u32, tx_hash: String, amount: u64, reserved_unix: i64) -> LedgerResult<()> {
        let amount_i = to_i64(amount)?;
        self.apply(move |c| {
            let tx = c.transaction()?;
            // Only a part that is in flight (reserved / submitted) can revert; never a confirmed one.
            let n = tx.execute(
                "UPDATE decree_part SET status = ?3, tx_hash = ?4 WHERE intent = ?1 AND part = ?2 AND status IN ('reserved', 'submitted')",
                params![intent, part, PartStatus::Reverted.as_str(), tx_hash],
            )?;
            if n != 1 {
                return Err(LedgerError::from_msg(format!("no in-flight part {part} for {intent} to mark reverted")));
            }
            let token = part_token(&tx, &intent, part)?;
            tx.execute("UPDATE intent_spend SET units = MAX(0, units - ?2) WHERE intent = ?1", params![intent, amount_i])?;
            sub_daily_token(&tx, day_of(reserved_unix), &token, amount_i)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// Undo a reservation when nothing moved (not sent, or reconciled away).
    pub async fn release(&self, intent: String, part: u32, amount: u64, reserved_unix: i64) -> LedgerResult<()> {
        let amount_i = to_i64(amount)?;
        self.apply(move |c| {
            let tx = c.transaction()?;
            let token = part_token(&tx, &intent, part)?;
            tx.execute("DELETE FROM decree_part WHERE intent = ?1 AND part = ?2", params![intent, part])?;
            tx.execute("UPDATE intent_spend SET units = MAX(0, units - ?2) WHERE intent = ?1", params![intent, amount_i])?;
            sub_daily_token(&tx, day_of(reserved_unix), &token, amount_i)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// The reconciler's work list: `submitted` parts with their deadline.
    pub async fn due_submitted(&self) -> LedgerResult<Vec<DuePart>> {
        self.read(|c| Self::due_rows(c, "status = 'submitted'", 0)).await
    }

    /// CONFIRMED parts mined at or above `min_block` (still inside the reorg window).
    pub async fn confirmed_since(&self, min_block: u64) -> LedgerResult<Vec<DuePart>> {
        let min = to_i64(min_block)?;
        self.read(move |c| Self::due_rows(c, "status = 'confirmed' AND mined_block >= ?1", min)).await
    }

    fn due_rows(c: &mut Connection, filter: &str, arg: i64) -> LedgerResult<Vec<DuePart>> {
        let sql = format!(
            "SELECT intent, part, amount, tx_hash, reserved_unix, deadline_unix, payer, tx_nonce, status, raw_tx,
                    last_broadcast_unix, mined_block
             FROM decree_part WHERE {filter} ORDER BY reserved_unix"
        );
        let mut st = c.prepare(&sql)?;
        let map = |r: &rusqlite::Row<'_>| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?),
                (r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, String>(6)?, r.get::<_, i64>(7)?),
                (r.get::<_, String>(8)?, r.get::<_, String>(9)?, r.get::<_, i64>(10)?, r.get::<_, i64>(11)?),
            ))
        };
        let rows = if filter.contains("?1") { st.query_map(params![arg], map)?.collect::<Vec<_>>() } else { st.query_map([], map)?.collect() };
        let mut out = vec![];
        for row in rows {
            let ((intent, part, amount, tx_hash), (reserved_unix, deadline_unix, payer, tx_nonce), (status, raw_tx, last, block)) = row?;
            out.push(DuePart {
                intent,
                part: u32::try_from(part).map_err(|_| LedgerError::from_msg("bad part"))?,
                amount_units: to_u64(amount)?,
                tx_hash,
                reserved_unix,
                deadline_unix,
                payer,
                tx_nonce,
                status: PartStatus::parse(&status)?,
                raw_tx,
                last_broadcast_unix: last,
                mined_block: to_u64(block)?,
            });
        }
        Ok(out)
    }

    /// Every persisted decree (raw bytes), for reloading the registry at startup.
    pub async fn all_decrees(&self) -> LedgerResult<Vec<Vec<u8>>> {
        self.read(|c| {
            let mut st = c.prepare("SELECT raw FROM decree ORDER BY id")?;
            let rows = st.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
    }

    /// READ-ONLY operator report: every in-flight part (reserved / submitted), with legacy rows
    /// (no payer, pinned nonce or raw tx) flagged. Opens the file read-only, runs no migration, writes
    /// nothing; a missing file is an error (it is never created).
    pub fn report_readonly(path: &str) -> LedgerResult<Vec<ReportRow>> {
        let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        let cols: Vec<String> = {
            let mut st = c.prepare("SELECT name FROM pragma_table_info('decree_part')")?;
            let v = st.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            v
        };
        let has = |n: &str| cols.iter().any(|c| c == n);
        // Older files lack some columns: read them as defaults instead of failing.
        let col = |n: &str, d: &str| if has(n) { n.to_string() } else { format!("{d} AS {n}") };
        let sql = format!(
            "SELECT intent, part, status, amount, tx_hash, {}, {}, {}, {}, {} FROM decree_part
             WHERE status IN ('reserved', 'submitted') ORDER BY reserved_unix",
            col("payer", "''"),
            col("tx_nonce", "-1"),
            col("reserved_unix", "0"),
            col("deadline_unix", "0"),
            col("raw_tx", "''"),
        );
        let mut st = c.prepare(&sql)?;
        let rows = st.query_map([], |r| {
            let (payer, tx_nonce, raw): (String, i64, String) = (r.get(5)?, r.get(6)?, r.get(9)?);
            let status: String = r.get(2)?;
            let legacy = payer.is_empty() || tx_nonce < 0 || (status == "submitted" && raw.is_empty());
            Ok(ReportRow {
                intent: r.get(0)?,
                part: r.get(1)?,
                glyph_trace: crate::lumina::Trace::from_open_part(&status, legacy).render(),
                legacy,
                status,
                amount_units: r.get(3)?,
                tx_hash: r.get(4)?,
                payer,
                tx_nonce,
                reserved_unix: r.get(7)?,
                deadline_unix: r.get(8)?,
                has_raw_tx: !raw.is_empty(),
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Drop burned nonces whose proposal deadline is in the past. A past-deadline proposal is
    /// rejected as `DEADLINE_INVALID` before the nonce matters, so pruning cannot re-open a replay.
    /// Returns how many rows were removed.
    /// Rows are kept for [`NONCE_PRUNE_MARGIN_SECS`] past their deadline (clock-step safety).
    pub async fn prune_expired_nonces(&self, now_unix: i64) -> LedgerResult<usize> {
        let cutoff = now_unix.saturating_sub(NONCE_PRUNE_MARGIN_SECS);
        self.run(move |c| Ok(c.execute("DELETE FROM used_nonce WHERE deadline_unix > 0 AND deadline_unix < ?1", params![cutoff])?)).await
    }

    /// Idempotent decree registration. Same id + identical bytes = ok; different bytes = error.
    /// A ledger I/O error is an `Err` (caller: LEDGER_UNAVAILABLE); a content conflict is
    /// `Ok(Conflict)` (caller: DECREE_ALREADY_REGISTERED). The two are never conflated.
    pub async fn register_decree(&self, id: String, raw: Vec<u8>) -> LedgerResult<DecreeRegistration> {
        self.run(move |c| {
            let existing: Option<Vec<u8>> = c.query_row("SELECT raw FROM decree WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
            match existing {
                Some(b) if b == raw => Ok(DecreeRegistration::Same),
                Some(_) => Ok(DecreeRegistration::Conflict),
                None => {
                    c.execute("INSERT INTO decree (id, raw) VALUES (?1, ?2)", params![id, raw])?;
                    Ok(DecreeRegistration::New)
                }
            }
        })
        .await
    }

    pub async fn decree_bytes(&self, id: String) -> LedgerResult<Option<Vec<u8>>> {
        self.read(move |c| Ok(c.query_row("SELECT raw FROM decree WHERE id = ?1", params![id], |r| r.get(0)).optional()?)).await
    }
}

impl Drop for Ledger {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "0x00000000000000000000000000000000000000aa";
    const T: &str = "0x75faf114eafb1bdbe2f0316df893fd58ce46aa4d";
    const T_WETH: &str = "0x980b62da83eff3d4576c647993b0c1d7faf17c73";

    async fn open_mem() -> Ledger {
        Ledger::open_memory().await.unwrap()
    }

    fn tmp_path(tag: &str) -> String {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("janus-ledger-{tag}-{}-{nanos}.sqlite", std::process::id())).to_string_lossy().into_owned()
    }

    fn cleanup(path: &str) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{path}{suffix}"));
        }
    }

    #[cfg(unix)]
    fn file_mode(path: &str) -> Option<u32> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o777)
    }

    const UMASK_CHILD_ENV: &str = "JANUS_LEDGER_TEST_UMASK";

    /// Body of the QA behavioral test: after real writes, db/-wal/-shm are 0600 and every newly
    /// created parent directory is 0700; reopening a 644 ledger tightens modes and keeps the data.
    #[cfg(unix)]
    async fn ledger_mode_behaviour(label: &str) {
        use std::os::unix::fs::PermissionsExt;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("janus-ledger-qa-{label}-{}-{nanos}", std::process::id()));
        let path = dir.join("nested").join("deeper").join("janus-ledger.sqlite");
        let path_s = path.to_string_lossy().into_owned();
        let l = Ledger::open(&path_s).await.unwrap();
        l.burn_nonce("n1".into(), 4_000_000_000, 1_000).await.unwrap();
        l.register_decree("d1".into(), vec![1, 2, 3]).await.unwrap();
        let mut seen = vec![];
        for s in ["", "-wal", "-shm", "-journal"] {
            if let Some(m) = file_mode(&format!("{path_s}{s}")) {
                seen.push(s.to_string());
                assert_eq!(m, 0o600, "{label}: file {s:?} mode {m:o}");
            }
        }
        assert!(seen.iter().any(|s| s.is_empty()), "db file exists");
        // every directory created by the ledger (all levels, not only the leaf) is 0700
        for d in [dir.clone(), dir.join("nested"), dir.join("nested").join("deeper")] {
            let dm = file_mode(&d.to_string_lossy()).unwrap();
            assert_eq!(dm, 0o700, "{label}: dir {} mode {dm:o}", d.display());
        }
        drop(l);
        for s in ["", "-wal", "-shm"] {
            let p = format!("{path_s}{s}");
            if file_mode(&p).is_some() {
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
        }
        let l2 = Ledger::open(&path_s).await.unwrap();
        assert!(l2.nonce_used("n1".into()).await.unwrap(), "{label}: data survived reopen");
        for s in ["", "-wal", "-shm"] {
            if let Some(m) = file_mode(&format!("{path_s}{s}")) {
                assert_eq!(m, 0o600, "{label}: reopen {s:?} {m:o}");
            }
        }
        drop(l2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// umask(2) is process-wide and cargo runs tests on parallel threads, so the umask variants run
    /// in a child process (this same test binary, one test, one thread). The parent's umask never
    /// changes and no other test can see a modified umask.
    #[cfg(unix)]
    #[tokio::test]
    async fn qa_new_ledger_db_wal_shm_are_0600_after_writes() {
        extern "C" {
            fn umask(mask: u32) -> u32;
        }
        if let Ok(mask) = std::env::var(UMASK_CHILD_ENV) {
            let m = u32::from_str_radix(&mask, 8).unwrap();
            unsafe { umask(m) };
            ledger_mode_behaviour(&format!("umask{mask}")).await;
            return;
        }
        let me = std::env::current_exe().unwrap();
        let name = format!("{}::qa_new_ledger_db_wal_shm_are_0600_after_writes", module_path!().split_once("::").unwrap().1);
        for mask in ["022", "000"] {
            let out = std::process::Command::new(&me)
                .args([name.as_str(), "--exact", "--test-threads=1"])
                .env(UMASK_CHILD_ENV, mask)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success(), "umask {mask} child failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
            assert!(stdout.contains("1 passed"), "umask {mask}: child did not run the test:\n{stdout}");
        }
    }

    #[test]
    fn memory_and_file_uri_paths() {
        assert!(is_memory_db(":memory:"));
        assert!(is_memory_db("file:x?mode=memory&cache=shared"));
        assert!(!is_memory_db("file:/tmp/x.sqlite"));
        assert!(!is_memory_db("/tmp/x.sqlite"));
        assert_eq!(ledger_fs_path(":memory:"), None);
        assert_eq!(ledger_fs_path("file:x?mode=memory"), None);
        assert_eq!(ledger_fs_path("/tmp/x.sqlite"), Some("/tmp/x.sqlite".into()));
        assert_eq!(ledger_fs_path("file:/tmp/x.sqlite?mode=rwc"), Some("/tmp/x.sqlite".into()));
        assert_eq!(ledger_fs_path("file:///tmp/x.sqlite"), Some("/tmp/x.sqlite".into()));
        assert_eq!(ledger_fs_path("file://localhost/tmp/x.sqlite"), Some("/tmp/x.sqlite".into()));
        assert_eq!(ledger_fs_path("file://otherhost/tmp/x.sqlite"), None);
        assert_eq!(ledger_fs_path("file:/tmp/a%20b.sqlite"), None);
    }

    /// A `file:` URI ledger must be secured at its real path and must not leave a literal
    /// `file:...` file in the working directory.
    #[cfg(unix)]
    #[tokio::test]
    async fn file_uri_ledger_is_secured_without_a_stray_file() {
        let real = tmp_path("uri");
        let uri = format!("file:{real}?mode=rwc");
        let l = Ledger::open(&uri).await.unwrap();
        l.burn_nonce("u1".into(), 4_000_000_000, 1_000).await.unwrap();
        assert_eq!(file_mode(&real), Some(0o600));
        drop(l);
        let stray: Vec<_> = std::fs::read_dir(".")
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("file:"))
            .collect();
        assert!(stray.is_empty(), "stray file: file created: {stray:?}");
        cleanup(&real);
    }

    #[tokio::test]
    async fn day_rolls_over() {
        let l = open_mem().await;
        l.reserve("a".into(), 1, 1, 10, 10, 100_000, 86_400 * 5 + 10, P.into(), 0, T.into()).await.unwrap();
        assert_eq!(l.spent_today(86_400 * 5 + 20, T.into()).await.unwrap(), 10);
        assert_eq!(l.spent_today(86_400 * 6 + 1, T.into()).await.unwrap(), 0);
        assert_eq!(l.spent_on_intent("a".into()).await.unwrap(), 10);
        assert_eq!(l.spent_today(86_400 * 5 + 30, T.into()).await.unwrap(), 10);
    }

    #[tokio::test]
    async fn release_undoes_reserve() {
        let l = open_mem().await;
        l.reserve("a".into(), 1, 1, 10, 10, 100, 100, P.into(), 0, T.into()).await.unwrap();
        l.release("a".into(), 1, 10, 100).await.unwrap();
        assert_eq!(l.spent_today(100, T.into()).await.unwrap(), 0);
        assert_eq!(l.spent_on_intent("a".into()).await.unwrap(), 0);
        assert!(l.parts("a".into()).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_part_can_only_be_reserved_once() {
        let l = open_mem().await;
        l.reserve("a".into(), 1, 2, 10, 100, 100, 100, P.into(), 0, T.into()).await.unwrap();
        assert!(l.reserve("a".into(), 1, 2, 10, 100, 100, 100, P.into(), 0, T.into()).await.is_err());
        assert_eq!(l.spent_on_intent("a".into()).await.unwrap(), 10);
        assert_eq!(l.spent_today(100, T.into()).await.unwrap(), 10);
    }

    #[tokio::test]
    async fn mark_part_requires_a_reservation() {
        let l = open_mem().await;
        assert!(l.mark_part("a".into(), 1, PartStatus::Confirmed, "0x1".into()).await.is_err());
        l.reserve("a".into(), 1, 2, 10, 100, 100, 100, P.into(), 0, T.into()).await.unwrap();
        l.mark_part("a".into(), 1, PartStatus::Confirmed, "0x1".into()).await.unwrap();
        assert_eq!(l.parts("a".into()).await.unwrap()[0].status, PartStatus::Confirmed);
    }

    #[tokio::test]
    async fn survives_reopen() {
        let path = tmp_path("reopen");
        {
            let l = Ledger::open(&path).await.unwrap();
            l.burn_nonce("deadbeef".into(), 5_000, 1000).await.unwrap();
            l.reserve("intent-x".into(), 1, 2, 42, 420, 5_000, 1000, P.into(), 0, T.into()).await.unwrap();
            l.mark_part("intent-x".into(), 1, PartStatus::Confirmed, "0xabc".into()).await.unwrap();
        }
        let l2 = Ledger::open(&path).await.unwrap();
        assert!(l2.nonce_used("deadbeef".into()).await.unwrap());
        assert!(!l2.nonce_used("cafebabe".into()).await.unwrap());
        assert_eq!(l2.spent_on_intent("intent-x".into()).await.unwrap(), 42);
        let parts = l2.parts("intent-x".into()).await.unwrap();
        assert_eq!((parts[0].amount_units, parts[0].status), (42, PartStatus::Confirmed));
        cleanup(&path);
    }

    #[tokio::test]
    async fn burn_is_idempotent() {
        let l = open_mem().await;
        l.burn_nonce("n1".into(), 1, 1).await.unwrap();
        l.burn_nonce("n1".into(), 2, 2).await.unwrap();
        assert!(l.nonce_used("n1".into()).await.unwrap());
    }

    #[tokio::test]
    async fn prune_only_drops_past_deadline() {
        let l = open_mem().await;
        l.burn_nonce("old".into(), 500, 100).await.unwrap();
        l.burn_nonce("new".into(), 5_000, 100).await.unwrap();
        // Within the clock-step margin nothing is pruned, even though "old" is past its deadline.
        assert_eq!(l.prune_expired_nonces(1_000).await.unwrap(), 0);
        assert!(l.nonce_used("old".into()).await.unwrap());
        assert_eq!(l.prune_expired_nonces(500 + NONCE_PRUNE_MARGIN_SECS + 1).await.unwrap(), 1);
        assert!(!l.nonce_used("old".into()).await.unwrap());
        assert!(l.nonce_used("new".into()).await.unwrap());
    }

    #[tokio::test]
    async fn reverted_keeps_row_and_releases_spend() {
        let l = open_mem().await;
        l.reserve("a".into(), 1, 2, 10, 100, 100, 100, P.into(), 0, T.into()).await.unwrap();
        l.mark_reverted("a".into(), 1, "0xrev".into(), 10, 100).await.unwrap();
        assert_eq!(l.spent_on_intent("a".into()).await.unwrap(), 0);
        let p = l.parts("a".into()).await.unwrap();
        assert_eq!((p[0].status, p[0].tx_hash.as_str()), (PartStatus::Reverted, "0xrev"));
        assert!(!p[0].is_live());
    }

    #[tokio::test]
    async fn reverted_part_can_be_re_reserved_and_history_is_kept() {
        let l = open_mem().await;
        l.reserve("a".into(), 1, 2, 10, 100, 100, 100, P.into(), 0, T.into()).await.unwrap();
        l.mark_reverted("a".into(), 1, "0xrev".into(), 10, 100).await.unwrap();
        l.reserve("a".into(), 1, 2, 10, 100, 100, 200, P.into(), 1, T.into()).await.unwrap();
        let p = l.parts("a".into()).await.unwrap();
        assert_eq!((p.len(), p[0].status), (1, PartStatus::Reserved));
        assert_eq!(l.spent_on_intent("a".into()).await.unwrap(), 10);
        let hist: i64 = l.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM reverted_part WHERE tx_hash = '0xrev'", [], |r| r.get(0))?)).await.unwrap();
        assert_eq!(hist, 1);
    }

    #[tokio::test]
    async fn a_confirmed_part_cannot_be_marked_reverted_or_replaced() {
        let l = open_mem().await;
        l.reserve("a".into(), 1, 2, 10, 100, 100, 100, P.into(), 0, T.into()).await.unwrap();
        l.mark_part("a".into(), 1, PartStatus::Confirmed, "0x1".into()).await.unwrap();
        assert!(l.mark_reverted("a".into(), 1, "0xrev".into(), 10, 100).await.is_err());
        assert!(l.reserve("a".into(), 1, 2, 10, 100, 100, 100, P.into(), 1, T.into()).await.is_err());
        assert_eq!(l.spent_on_intent("a".into()).await.unwrap(), 10);
    }

    #[tokio::test]
    async fn due_submitted_carries_payer_and_pinned_nonce() {
        let l = open_mem().await;
        l.reserve("a".into(), 1, 2, 10, 100, 777, 100, P.into(), 42, T.into()).await.unwrap();
        l.mark_part("a".into(), 1, PartStatus::Submitted, "0xs".into()).await.unwrap();
        let d = l.due_submitted().await.unwrap();
        assert_eq!((d[0].payer.as_str(), d[0].tx_nonce, d[0].deadline_unix), (P, 42, 777));
    }

    #[tokio::test]
    async fn decree_registration_is_idempotent_and_content_checked() {
        let l = open_mem().await;
        assert_eq!(l.register_decree("id".into(), vec![1, 2, 3]).await.unwrap(), DecreeRegistration::New);
        assert_eq!(l.register_decree("id".into(), vec![1, 2, 3]).await.unwrap(), DecreeRegistration::Same);
        assert_eq!(l.register_decree("id".into(), vec![9]).await.unwrap(), DecreeRegistration::Conflict);
        assert_eq!(l.decree_bytes("id".into()).await.unwrap().unwrap(), vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn broken_ledger_errors_instead_of_reading_zero() {
        let l = open_mem().await;
        l.apply(|c| c.execute_batch("DROP TABLE intent_spend; DROP TABLE used_nonce; DROP TABLE decree;").map_err(Into::into)).await.unwrap();
        assert!(l.spent_on_intent("a".into()).await.is_err());
        assert!(l.nonce_used("n".into()).await.is_err());
        assert!(l.burn_nonce("n".into(), 1, 1).await.is_err());
        assert!(l.reserve("a".into(), 1, 1, 10, 10, 100, 100, P.into(), 0, T.into()).await.is_err());
        // an I/O error on registration is an Err, never mistaken for a content Conflict
        assert!(l.register_decree("id".into(), vec![1]).await.is_err());
    }

    #[tokio::test]
    async fn round1_database_is_upgraded_in_place() {
        let path = tmp_path("upgrade");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE used_nonce (nonce TEXT PRIMARY KEY, seen_unix INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE intent_spend (intent TEXT PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
                 CREATE TABLE daily_spend (day INTEGER PRIMARY KEY, units INTEGER NOT NULL CHECK (units >= 0));
                 CREATE TABLE decree_part (intent TEXT NOT NULL, part INTEGER NOT NULL, total_parts INTEGER NOT NULL,
                     amount INTEGER NOT NULL, total INTEGER NOT NULL, status TEXT NOT NULL,
                     tx_hash TEXT NOT NULL DEFAULT '', PRIMARY KEY (intent, part));
                 INSERT INTO used_nonce (nonce, seen_unix) VALUES ('old', 1);",
            )
            .unwrap();
        }
        let l = Ledger::open(&path).await.unwrap();
        assert!(l.nonce_used("old".into()).await.unwrap());
        // deadline_unix = 0 (unknown) rows are never pruned
        assert_eq!(l.prune_expired_nonces(i64::MAX / 2).await.unwrap(), 0);
        l.reserve("a".into(), 1, 2, 10, 100, 500, 100, P.into(), 3, T.into()).await.unwrap();
        l.mark_part("a".into(), 1, PartStatus::Submitted, "0xs".into()).await.unwrap();
        assert_eq!(l.due_submitted().await.unwrap()[0].tx_nonce, 3);
        drop(l);
        // Re-open: the ALTERs now hit "duplicate column" and are ignored.
        assert!(Ledger::open(&path).await.is_ok());
        cleanup(&path);
    }

    #[tokio::test]
    async fn daily_spend_is_isolated_per_token_and_18_dec_wei_is_exact() {
        let path = tmp_path("daily-token");
        let l = Ledger::open(&path).await.unwrap();
        // 1 wei WETH vs 10 USDC-units on the same day must not share a counter.
        l.reserve("w".into(), 1, 1, 1, 1, 100, 100, P.into(), 0, T_WETH.into()).await.unwrap();
        l.reserve("u".into(), 1, 1, 10, 10, 100, 100, P.into(), 1, T.into()).await.unwrap();
        assert_eq!(l.spent_today(100, T_WETH.into()).await.unwrap(), 1);
        assert_eq!(l.spent_today(100, T.into()).await.unwrap(), 10);
        // exact 1 ETH in wei (1e18) and the default 5 ETH cap both fit i64
        let one_eth: u64 = 1_000_000_000_000_000_000;
        l.reserve("w2".into(), 1, 1, one_eth, one_eth, 100, 100, P.into(), 2, T_WETH.into()).await.unwrap();
        assert_eq!(l.spent_today(100, T_WETH.into()).await.unwrap(), 1 + one_eth);
        l.release("w2".into(), 1, one_eth, 100).await.unwrap();
        assert_eq!(l.spent_today(100, T_WETH.into()).await.unwrap(), 1);
        assert_eq!(l.spent_today(100, T.into()).await.unwrap(), 10);
        // mixed-case token key is the same address
        assert_eq!(l.spent_today(100, T_WETH.to_ascii_uppercase()).await.unwrap(), 1);
        cleanup(&path);
    }
}
