//! The vault: decree store + ledger + strict parser + Symmetry Verification + settlement.
//!
//! Concurrency:
//! * One `state` mutex serializes decree writes.
//! * One `Mutex<()>` per payer address serializes the whole verify -> settle -> ledger-write span for
//!   that payer, so two decrees cannot both verify against the same on-chain nonce and then race
//!   each other's pinned nonce at broadcast (fix 1). Idle entries are swept whenever a lock is
//!   fetched, so the map stays bounded by the number of payers with a request in flight.
//! * The ledger lives on its own thread; nothing here blocks a tokio worker (fix 8). The
//!   "snapshot + verify + burn + reserve" span is one `ledger.apply` closure so it stays atomic.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::chain::{is_deep, ChainError, ChainReader, TxReceipt};
use crate::config::JanusConfig;
use crate::ledger::{DecreeRegistration, Ledger};
use crate::parser::{self, ParsedDecree, Rejection};
use crate::pb::{Payment, Receipt, RegisterDecreeResponse, RejectionReason as R, SettlementStatus};
use crate::settlement::{SettleOutcome, Settler};
use crate::symmetry::{self, hex16};

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| chrono::Utc::now().timestamp())
}

struct State {
    decrees: HashMap<[u8; 16], ParsedDecree>,
    ledger: Ledger,
}

pub struct Vault {
    cfg: JanusConfig,
    state: Mutex<State>,
    /// One lock per payer; the map itself is behind a Mutex that is only held long enough to fetch.
    payer_locks: Mutex<HashMap<alloy::primitives::Address, Arc<Mutex<()>>>>,
    chain: Arc<dyn ChainReader>,
    settler: Arc<dyn Settler>,
    clock: Clock,
}

impl Vault {
    pub fn new(cfg: JanusConfig, chain: Arc<dyn ChainReader>, settler: Arc<dyn Settler>, clock: Clock, ledger: Ledger) -> Self {
        Self { cfg, state: Mutex::new(State { decrees: HashMap::new(), ledger }), payer_locks: Mutex::new(HashMap::new()), chain, settler, clock }
    }

    pub fn config(&self) -> &JanusConfig {
        &self.cfg
    }

    async fn payer_lock(&self, payer: alloy::primitives::Address) -> Arc<Mutex<()>> {
        let mut map = self.payer_locks.lock().await;
        // Sweep: an entry only the map holds (strong_count == 1) has no holder and no waiter. A
        // waiter always holds a clone, so it can never be swept out from under a queued request.
        map.retain(|_, l| Arc::strong_count(l) > 1);
        map.entry(payer).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
    }

    /// Number of payer lock entries currently held in the map (tests / metrics).
    pub async fn payer_lock_entries(&self) -> usize {
        self.payer_locks.lock().await.len()
    }

    /// JANA registers the decree DIRECTLY (JANUS never trusts IMPER alone). Order (round 2):
    /// strict parse -> policy validation -> persist -> in-memory insert, all under the state lock,
    /// so an invalid decree is never persisted. Same id + identical bytes is idempotent (also
    /// across restarts); different bytes for the same id is DECREE_ALREADY_REGISTERED; a ledger
    /// I/O error is LEDGER_UNAVAILABLE (fail closed, never confused with a conflict).
    pub async fn register_decree_bytes(&self, raw: &[u8]) -> RegisterDecreeResponse {
        let res = match parser::parse_decree(raw) {
            Ok(d) => match self.validate_decree(&d) {
                Ok(()) => {
                    let mut st = self.state.lock().await;
                    match st.ledger.register_decree(hex16(&d.decree_id), raw.to_vec()).await {
                        Ok(DecreeRegistration::New | DecreeRegistration::Same) => {
                            st.decrees.entry(d.decree_id).or_insert(d);
                            Ok(())
                        }
                        Ok(DecreeRegistration::Conflict) => {
                            Err(Rejection::new(R::DecreeAlreadyRegistered, "decree_id already registered with different content"))
                        }
                        Err(e) => Err(Rejection::new(R::LedgerUnavailable, e.to_string())),
                    }
                }
                Err(r) => Err(r),
            },
            Err(r) => Err(r),
        };
        match res {
            Ok(()) => RegisterDecreeResponse { accepted: true, reason: R::Unspecified as i32, message: "registered".into() },
            Err(r) => RegisterDecreeResponse { accepted: false, reason: r.reason as i32, message: r.to_string() },
        }
    }

    /// Policy checks on a parsed decree (no state change).
    fn validate_decree(&self, d: &ParsedDecree) -> Result<(), Rejection> {
        let now = (self.clock)();
        if d.max_price_units == 0 {
            return Err(Rejection::new(R::AmountZero, "max_price_units must be > 0"));
        }
        if d.expires_at_unix <= now {
            return Err(Rejection::new(R::DecreeExpired, "decree already expired"));
        }
        if !self.cfg.allowed_chain_ids.contains(&d.chain_id) {
            return Err(Rejection::new(R::ChainNotAllowed, format!("chain {} not allowed", d.chain_id)));
        }
        if self.cfg.allowed_token(d.chain_id, d.token).is_none() {
            return Err(Rejection::new(R::TokenNotAllowlisted, "token is not on JANUS's allowlist for this chain"));
        }
        if d.payer == alloy::primitives::Address::ZERO {
            return Err(Rejection::new(R::PayerInvalid, "payer_address is zero"));
        }
        Ok(())
    }

    /// In-memory registration of an already-parsed decree (not persisted). Kept for embedders;
    /// the gRPC path uses [`Vault::register_decree_bytes`].
    pub async fn register_decree(&self, d: ParsedDecree) -> Result<(), Rejection> {
        self.validate_decree(&d)?;
        let mut st = self.state.lock().await;
        if st.decrees.contains_key(&d.decree_id) {
            return Err(Rejection::new(R::DecreeAlreadyRegistered, "decree_id already registered"));
        }
        st.decrees.insert(d.decree_id, d);
        Ok(())
    }

    fn rejected(mut base: Receipt, r: &Rejection) -> Receipt {
        base.status = SettlementStatus::Rejected as i32;
        base.reason = r.reason as i32;
        base.message = r.to_string();
        base
    }

    /// Strict parse -> Symmetry Verification (incl. mandatory on-chain check) -> settlement.
    pub async fn verify_and_settle_bytes(&self, raw: &[u8]) -> Receipt {
        let mut r = self.verify_and_settle_inner(raw).await;
        // Display only (Lumina): derived from the finished receipt, never read back by any check.
        r.glyph_trace = crate::lumina::Trace::from_receipt(&r).render();
        r
    }

    async fn verify_and_settle_inner(&self, raw: &[u8]) -> Receipt {
        let now = (self.clock)();
        let base = Receipt { status: SettlementStatus::NotSent as i32, ..Default::default() };
        let p = match parser::parse_proposal(raw) {
            Ok(p) => p,
            Err(r) => return Self::rejected(base, &r),
        };
        let mut base = Receipt { decree_id: p.decree_id.to_vec(), chain_id: p.chain_id, ..base };

        // Decrees are immutable once registered, so one clone serves the whole span, and the payer
        // lock is guaranteed to be the lock of the decree that is verified.
        let decree = self.state.lock().await.decrees.get(&p.decree_id).cloned();
        let payer = decree.as_ref().map(|d| d.payer).unwrap_or(alloy::primitives::Address::ZERO);
        let lock = self.payer_lock(payer).await;
        let _guard = lock.lock().await;

        let (id, nonce) = (hex16(&p.decree_id), hex16(&p.proposal_nonce));
        let deadline = p.deadline_unix;
        let part = p.part;
        let total_parts = p.total_parts;
        let amount = p.amount_units;
        let total = p.total_amount_units;
        let token = format!("{:#x}", p.token);

        // Round 3 (concurrency): the per-payer lock is held for the whole verify -> settle ->
        // ledger span (fix 1), but the GLOBAL state lock is only held for (a) the ledger snapshot
        // and (b) the final re-snapshot + re-check + burn + reserve. The on-chain reads run without
        // it, so one slow RPC no longer stalls every other payer. Anything ledger-dependent that
        // moved meanwhile (another payer's daily spend, a concurrent nonce, a part) is re-checked
        // on the fresh view in (b) before anything is reserved or signed. Any ledger error fails
        // CLOSED with LEDGER_UNAVAILABLE (fix 8).
        let view = {
            let st = self.state.lock().await;
            match st.ledger.snapshot(id.clone(), nonce.clone(), now, token.clone()).await {
                Ok(v) => v,
                Err(e) => {
                    let _ = st.ledger.burn_nonce(nonce, deadline, now).await;
                    return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
                }
            }
        };
        let mut verdict = symmetry::verify(decree.as_ref(), &p, &self.cfg, &view, self.chain.as_ref(), now).await;
        let reserve_err = {
            let st = self.state.lock().await;
            let fresh = match st.ledger.snapshot(id.clone(), nonce.clone(), now, token.clone()).await {
                Ok(v) => v,
                Err(e) => {
                    let _ = st.ledger.burn_nonce(nonce, deadline, now).await;
                    base.symmetry = Some(verdict.result);
                    return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
                }
            };
            if let Err(e) = st.ledger.burn_nonce(nonce.clone(), deadline, now).await {
                base.symmetry = Some(verdict.result);
                return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
            }
            if let (Ok(_), Some(d)) = (&verdict.outcome, decree.as_ref()) {
                if let Err((failed, rej)) = symmetry::recheck_ledger(d, &p, &self.cfg, &fresh, now) {
                    verdict.result.ok = false;
                    verdict.result.checks.extend(failed);
                    base.symmetry = Some(verdict.result);
                    return Self::rejected(base, &rej);
                }
            }
            let mut reserve_err = None;
            if let Ok(vd) = &verdict.outcome {
                // Record payer + pinned nonce so the reconciler can later prove a lost tx dead.
                let (payer_hex, tx_nonce) = (format!("{:#x}", vd.payer()), vd.attestation().payer_nonce());
                if let Err(e) = st.ledger.reserve(id.clone(), part, total_parts, amount, total, deadline, now, payer_hex, tx_nonce, token.clone()).await {
                    reserve_err = Some(e);
                }
            }
            reserve_err
        };
        base.symmetry = Some(verdict.result);
        if let Some(e) = reserve_err {
            return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
        }
        let verified = match verdict.outcome {
            Ok(v) => v,
            Err(r) => return Self::rejected(base, &r),
        };

        let reserved_unix = now;
        let outcome = self.settler.settle(verified).await;
        let (status, hash, msg) = match outcome {
            SettleOutcome::NotSent { reason, code } => {
                let st = self.state.lock().await;
                if let Err(e) = st.ledger.release(id.clone(), part, amount, reserved_unix).await {
                    tracing::error!(decree = %id, part, "ledger release failed: {e}");
                }
                drop(st);
                if let Some(c) = code {
                    base.reason = c as i32;
                }
                (SettlementStatus::NotSent, String::new(), format!("verified; not_sent: {reason}"))
            }
            SettleOutcome::Reverted { tx_hash } => {
                let st = self.state.lock().await;
                if let Err(e) = st.ledger.mark_reverted(id.clone(), part, tx_hash.clone(), amount, reserved_unix).await {
                    tracing::error!(decree = %id, part, "ledger mark_reverted failed: {e}");
                }
                drop(st);
                (SettlementStatus::Reverted, tx_hash, "reverted on chain: nothing moved".into())
            }
            SettleOutcome::Submitted { tx_hash, raw_tx } => {
                let st = self.state.lock().await;
                // The signed bytes are kept so the reconciler can re-broadcast them (never re-sign).
                if let Err(e) = st.ledger.mark_submitted(id.clone(), part, tx_hash.clone(), raw_tx, (self.clock)()).await {
                    tracing::error!(decree = %id, part, "ledger mark_part failed: {e}");
                }
                drop(st);
                (SettlementStatus::Submitted, tx_hash, "submitted; awaiting confirmation".into())
            }
            SettleOutcome::Confirmed { tx_hash, block } => {
                let st = self.state.lock().await;
                if let Err(e) = st.ledger.mark_confirmed(id.clone(), part, tx_hash.clone(), block).await {
                    tracing::error!(decree = %id, part, "ledger mark_part failed: {e}");
                }
                drop(st);
                (SettlementStatus::Confirmed, tx_hash, "confirmed on chain at confirmation depth".into())
            }
        };
        let hash_kept = matches!(status, SettlementStatus::Submitted | SettlementStatus::Confirmed | SettlementStatus::Reverted) && !hash.is_empty();
        base.status = if hash_kept { status as i32 } else { SettlementStatus::NotSent as i32 };
        base.tx_hash = if hash_kept { hash } else { String::new() };
        base.amount_units = if matches!(status, SettlementStatus::Submitted | SettlementStatus::Confirmed) { amount } else { 0 };
        base.message = msg;
        base.payments.push(Payment { part, amount_units: base.amount_units, tx_hash: base.tx_hash.clone(), status: base.status });
        base
    }

    /// One reconciler sweep (fix 2). Called on startup and every `reconcile_interval_secs` by `main`.
    ///
    /// Per `submitted` part:
    /// * receipt at confirmation depth (round 3): Success -> CONFIRMED (block kept);
    ///   Reverted -> REVERTED (spend released, hash kept). A shallow receipt changes nothing yet.
    /// * no receipt: released only when provably dead (round 2): past deadline + grace AND the
    ///   payer's MINED nonce (read BEFORE the receipt) is already past the nonce the tx was pinned
    ///   to, i.e. another tx consumed that nonce and ours can never be mined. Otherwise the stored
    ///   signed bytes are RE-BROADCAST (round 3; same bytes, never re-signed) at most once per
    ///   `rebroadcast_interval_secs`.
    /// * anything else (RPC error, unknown payer/nonce, no raw tx): left submitted; the reserved
    ///   spend stays counted (fail closed).
    ///
    /// Per CONFIRMED part still inside `reorg_window_blocks` of the tip (round 3): if the receipt
    /// quorum no longer shows the same success in the same block, the part goes back to SUBMITTED
    /// (spend kept, part 2 blocked again) and is resolved by the path above.
    pub async fn reconcile_once(&self) -> usize {
        let now = (self.clock)();
        let grace = self.cfg.reconcile_grace_secs;
        let due = match self.state.lock().await.ledger.due_submitted().await {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("reconciler: ledger read failed: {e}");
                return 0;
            }
        };
        // One tip read per sweep. Unavailable = nothing is confirmed, reverted or reorg-checked.
        let latest = self.chain.latest_block().await.ok();
        let mut touched = 0;
        for part in due {
            let hash = part.tx_hash.clone();
            // Mined nonce FIRST: if the receipt were read first, our tx could be mined in between
            // and look "missing with the nonce consumed".
            let mined = match part.payer.parse::<alloy::primitives::Address>() {
                Ok(a) if part.tx_nonce >= 0 => self.chain.mined_nonce(a).await.ok(),
                _ => None,
            };
            match self.chain.receipt(&hash).await {
                Ok(r) if latest.is_some_and(|l| is_deep(r.block(), l, self.cfg.confirmations)) => {
                    let st = self.state.lock().await;
                    let res = match r {
                        TxReceipt::Success { block } => st.ledger.mark_confirmed(part.intent.clone(), part.part, hash.clone(), block).await,
                        TxReceipt::Reverted { .. } => {
                            st.ledger.mark_reverted(part.intent.clone(), part.part, hash.clone(), part.amount_units, part.reserved_unix).await
                        }
                    };
                    match res {
                        Ok(()) => touched += 1,
                        Err(e) => tracing::warn!("reconciler: mark at depth: {e}"),
                    }
                }
                Ok(_) => {} // mined but not deep enough yet
                Err(ChainError::NotFound(_))
                    if now > part.deadline_unix.saturating_add(grace) && mined.is_some_and(|n| part.tx_nonce >= 0 && n > part.tx_nonce as u64) =>
                {
                    let glyph = crate::lumina::Trace::from_event(crate::lumina::Event::Released).render();
                    tracing::warn!(decree = %part.intent, part = part.part, %hash, %glyph, "reconciler: tx provably dropped (nonce consumed elsewhere); releasing");
                    let st = self.state.lock().await;
                    if let Err(e) = st.ledger.release(part.intent.clone(), part.part, part.amount_units, part.reserved_unix).await {
                        tracing::warn!("reconciler: release: {e}");
                    } else {
                        touched += 1;
                    }
                }
                Err(ChainError::NotFound(_))
                    if !part.raw_tx.is_empty() && now.saturating_sub(part.last_broadcast_unix) >= self.cfg.rebroadcast_interval_secs as i64 =>
                {
                    let providers = self.chain.send_providers();
                    let t = std::time::Duration::from_millis(self.cfg.rpc_timeout_ms);
                    let accepted = crate::settlement::rebroadcast(&providers, &part.raw_tx, t).await;
                    let glyph = crate::lumina::Trace::from_event(crate::lumina::Event::Rebroadcast).render();
                    tracing::info!(decree = %part.intent, part = part.part, %hash, accepted, endpoints = providers.len(), %glyph, "reconciler: re-broadcast stored tx");
                    if let Err(e) = self.state.lock().await.ledger.mark_rebroadcast(part.intent.clone(), part.part, now).await {
                        tracing::warn!("reconciler: mark_rebroadcast: {e}");
                    }
                }
                Err(_) => {}
            }
        }
        if let Some(l) = latest {
            touched += self.recheck_confirmed(l).await;
        }
        touched
    }

    /// Reorg pass: CONFIRMED parts mined within `reorg_window_blocks` of `latest`.
    async fn recheck_confirmed(&self, latest: u64) -> usize {
        let min_block = latest.saturating_sub(self.cfg.reorg_window_blocks).max(1);
        let rows = match self.state.lock().await.ledger.confirmed_since(min_block).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("reconciler: reorg read failed: {e}");
                return 0;
            }
        };
        let mut touched = 0;
        for part in rows {
            let still = match self.chain.receipt(&part.tx_hash).await {
                Ok(TxReceipt::Success { block }) => block == part.mined_block,
                // A definite different answer (not found by a quorum, reverted, or another block).
                Ok(TxReceipt::Reverted { .. }) | Err(ChainError::NotFound(_)) => false,
                // Unreadable / no quorum: no change (an outage is not evidence of a reorg).
                Err(_) => true,
            };
            if !still {
                let glyph = crate::lumina::Trace::from_event(crate::lumina::Event::ReorgReset).render();
                tracing::warn!(decree = %part.intent, part = part.part, hash = %part.tx_hash, %glyph, "reconciler: reorg; confirmed part back to submitted");
                if self.state.lock().await.ledger.reset_to_submitted(part.intent.clone(), part.part).await.is_ok() {
                    touched += 1;
                }
            }
        }
        touched
    }

    /// Reload every persisted, still-valid decree into memory (startup), so a JANUS restart does
    /// not depend on JANA re-registering. Each one is re-parsed and re-validated exactly like a
    /// fresh registration; expired or invalid ones are skipped (they stay in the ledger, so their
    /// id can still never be re-used with different content). Returns (loaded, skipped).
    pub async fn reload_decrees(&self) -> Result<(usize, usize), crate::ledger::LedgerError> {
        let raws = self.state.lock().await.ledger.all_decrees().await?;
        let (mut loaded, mut skipped) = (0, 0);
        for raw in raws {
            match parser::parse_decree(&raw).map_err(|r| r.to_string()).and_then(|d| self.validate_decree(&d).map(|_| d).map_err(|r| r.to_string())) {
                Ok(d) => {
                    self.state.lock().await.decrees.entry(d.decree_id).or_insert(d);
                    loaded += 1;
                }
                Err(e) => {
                    tracing::info!("decree reload: skipped ({e})");
                    skipped += 1;
                }
            }
        }
        Ok((loaded, skipped))
    }

    /// Read-only view of the in-flight and confirmed part rows, for tests. Compiled only into
    /// debug/test builds (absent from release binaries) and it can only READ: there is no way to
    /// change a part's state through it.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub async fn open_parts_for_test(&self) -> Vec<crate::ledger::DuePart> {
        let st = self.state.lock().await;
        let mut v = st.ledger.due_submitted().await.unwrap_or_default();
        v.extend(st.ledger.confirmed_since(0).await.unwrap_or_default());
        v
    }

    /// Prune burned nonces more than `NONCE_PRUNE_MARGIN_SECS` past their proposal deadline.
    /// Called by the periodic pruner in `main`.
    pub async fn prune_nonces(&self, now_unix: i64) -> Result<usize, crate::ledger::LedgerError> {
        self.state.lock().await.ledger.prune_expired_nonces(now_unix).await
    }
}

/// A startup hook that seeds the ledger with the current time (used by `main` before serving).
pub async fn reconcile_startup(v: &Vault) {
    let n = v.reconcile_once().await;
    if n > 0 {
        tracing::info!(count = n, "reconciler: startup sweep resolved parts");
    }
}
