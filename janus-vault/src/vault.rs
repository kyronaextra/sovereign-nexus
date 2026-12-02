//! The vault: decree store + ledger + strict parser + Symmetry Verification + settlement.
//!
//! Concurrency:
//! * One `state` mutex serializes decree writes.
//! * One `Mutex<()>` per payer address serializes the whole verify&#8594;settle&#8594;ledger-write span for
//!   that payer, so two decrees cannot both verify against the same on-chain nonce and then race
//!   each other's pinned nonce at broadcast (fix 1).
//! * The ledger lives on its own thread; nothing here blocks a tokio worker (fix 8). The
//!   "snapshot + verify + burn + reserve" span is one `ledger.apply` closure so it stays atomic.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::chain::{ChainError, ChainReader, TxReceipt};
use crate::config::JanusConfig;
use crate::ledger::{Ledger, PartStatus};
use crate::parser::{self, ParsedDecree, Rejection};
use crate::pb::{Payment, Receipt, RegisterDecreeResponse, RejectionReason as R, SettlementStatus};
use crate::settlement::{SettleOutcome, Settler};
use crate::symmetry::{self, canonical_usdc, hex16};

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
        Self {
            cfg,
            state: Mutex::new(State { decrees: HashMap::new(), ledger }),
            payer_locks: Mutex::new(HashMap::new()),
            chain,
            settler,
            clock,
        }
    }

    pub fn config(&self) -> &JanusConfig {
        &self.cfg
    }

    async fn payer_lock(&self, payer: alloy::primitives::Address) -> Arc<Mutex<()>> {
        self.payer_locks.lock().await.entry(payer).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
    }

    /// JANA registers the decree DIRECTLY (JANUS never trusts IMPER alone). The raw bytes are
    /// persisted first: same id + identical bytes is idempotent across restarts, different bytes
    /// for the same id is refused (fix 7).
    pub async fn register_decree_bytes(&self, raw: &[u8]) -> RegisterDecreeResponse {
        let res = match parser::parse_decree(raw) {
            Ok(d) => {
                let id = hex16(&d.decree_id);
                match self.state.lock().await.ledger.register_decree(id, raw.to_vec()).await {
                    Ok(()) => self.register_decree(d).await,
                    Err(e) => Err(Rejection::new(R::DecreeAlreadyRegistered, e.to_string())),
                }
            }
            Err(r) => Err(r),
        };
        match res {
            Ok(()) => RegisterDecreeResponse { accepted: true, reason: R::Unspecified as i32, message: "registered".into() },
            Err(r) => RegisterDecreeResponse { accepted: false, reason: r.reason as i32, message: r.to_string() },
        }
    }

    pub async fn register_decree(&self, d: ParsedDecree) -> Result<(), Rejection> {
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
        if canonical_usdc(d.chain_id) != Some(d.token) {
            return Err(Rejection::new(R::TokenNotCanonicalUsdc, "token is not Circle USDC for this chain"));
        }
        if d.payer == alloy::primitives::Address::ZERO {
            return Err(Rejection::new(R::PayerInvalid, "payer_address is zero"));
        }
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
        let now = (self.clock)();
        let base = Receipt { status: SettlementStatus::NotSent as i32, ..Default::default() };
        let p = match parser::parse_proposal(raw) {
            Ok(p) => p,
            Err(r) => return Self::rejected(base, &r),
        };
        let mut base = Receipt { decree_id: p.decree_id.to_vec(), chain_id: p.chain_id, ..base };

        let payer = match self.state.lock().await.decrees.get(&p.decree_id).map(|d| d.payer) {
            Some(a) => a,
            None => alloy::primitives::Address::ZERO,
        };
        let lock = self.payer_lock(payer).await;
        let _guard = lock.lock().await;

        let (id, nonce) = (hex16(&p.decree_id), hex16(&p.proposal_nonce));
        let deadline = p.deadline_unix;
        let part = p.part;
        let total_parts = p.total_parts;
        let amount = p.amount_units;
        let total = p.total_amount_units;

        // Read ledger + verify + burn + reserve under one lock so no other proposal for this payer
        // can slip in between the snapshot and the reservation (fix 1). Any ledger error fails
        // CLOSED with LEDGER_UNAVAILABLE before anything can be signed (fix 8).
        let (verdict, reserve_err) = {
            let mut guard = self.state.lock().await;
            let st = &mut *guard;
            let decree = st.decrees.get(&p.decree_id).cloned();
            let view = match st.ledger.snapshot(id.clone(), nonce.clone(), now).await {
                Ok(v) => v,
                Err(e) => {
                    let _ = st.ledger.burn_nonce(nonce, deadline, now).await;
                    return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
                }
            };
            let v = symmetry::verify(decree.as_ref(), &p, &self.cfg, &view, self.chain.as_ref(), now).await;
            if let Err(e) = st.ledger.burn_nonce(nonce.clone(), deadline, now).await {
                base.symmetry = Some(v.result);
                return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
            }
            let mut reserve_err = None;
            if v.outcome.is_ok() {
                if let Err(e) = st.ledger.reserve(id.clone(), part, total_parts, amount, total, deadline, now).await {
                    reserve_err = Some(e);
                }
            }
            (v, reserve_err)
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
                let mut st = self.state.lock().await;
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
                let mut st = self.state.lock().await;
                if let Err(e) = st.ledger.mark_reverted(id.clone(), part, tx_hash.clone(), amount, reserved_unix).await {
                    tracing::error!(decree = %id, part, "ledger mark_reverted failed: {e}");
                }
                drop(st);
                (SettlementStatus::Reverted, tx_hash, "reverted on chain: nothing moved".into())
            }
            SettleOutcome::Submitted { tx_hash } => {
                let mut st = self.state.lock().await;
                if let Err(e) = st.ledger.mark_part(id.clone(), part, PartStatus::Submitted, tx_hash.clone()).await {
                    tracing::error!(decree = %id, part, "ledger mark_part failed: {e}");
                }
                drop(st);
                (SettlementStatus::Submitted, tx_hash, "submitted; awaiting confirmation".into())
            }
            SettleOutcome::Confirmed { tx_hash } => {
                let mut st = self.state.lock().await;
                if let Err(e) = st.ledger.mark_part(id.clone(), part, PartStatus::Confirmed, tx_hash.clone()).await {
                    tracing::error!(decree = %id, part, "ledger mark_part failed: {e}");
                }
                drop(st);
                (SettlementStatus::Confirmed, tx_hash, "confirmed on chain".into())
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
        let mut touched = 0;
        for part in due {
            let hash = part.tx_hash.clone();
            match self.chain.receipt(&hash).await {
                Ok(TxReceipt::Success) => {
                    let mut st = self.state.lock().await;
                    if let Err(e) = st.ledger.mark_part(part.intent.clone(), part.part, PartStatus::Confirmed, hash.clone()).await {
                        tracing::warn!("reconciler: mark_part confirmed: {e}");
                    } else {
                        touched += 1;
                    }
                }
                Ok(TxReceipt::Reverted) => {
                    let mut st = self.state.lock().await;
                    if let Err(e) = st.ledger.mark_reverted(part.intent.clone(), part.part, hash.clone(), part.amount_units, part.reserved_unix).await {
                        tracing::warn!("reconciler: mark_reverted: {e}");
                    } else {
                        touched += 1;
                    }
                }
                Err(ChainError::NotFound(_)) if now > part.deadline_unix + grace => {
                    let mut st = self.state.lock().await;
                    if let Err(e) = st.ledger.release(part.intent.clone(), part.part, part.amount_units, part.reserved_unix).await {
                        tracing::warn!("reconciler: release: {e}");
                    } else {
                        touched += 1;
                    }
                }
                Err(_) => {}
            }
        }
        touched
    }

    /// Prune burned nonces whose proposal deadline is past. Called by the periodic pruner in `main`.
    pub async fn prune_nonces(&self, now_unix: i64) -> Result<usize, crate::ledger::LedgerError> {
        self.state.lock().await.ledger.prune_expired_nonces(now_unix).await
    }

    /// Harness only (`janus-vault check --assume-part1-confirmed`): after a receipt, mark any
    /// `reserved` part 1 as CONFIRMED so the following part 2 can be exercised without a settler
    /// that actually sends. `serve` never calls this.
    pub async fn assume_part1_confirmed(&self) {
        let due = match self.state.lock().await.ledger.due_submitted().await {
            Ok(_) => {}
            Err(_) => {}
        };
        let _ = due;
        // Reserved part rows for any decree whose part 1 is still `reserved`.
        // `due_submitted` only returns `submitted`; walk `parts` for a fresh decree instead.
        let mut st = self.state.lock().await;
        let ids: Vec<String> = st.decrees.keys().map(hex16).collect();
        for id in ids {
            if let Ok(parts) = st.ledger.parts(id.clone()).await {
                if let Some(p1) = parts.iter().find(|p| p.part == 1 && p.status == PartStatus::Reserved).cloned() {
                    let _ = st.ledger.mark_part(id, 1, PartStatus::Confirmed, p1.tx_hash).await;
                }
            }
        }
    }
}

/// A startup hook that seeds the ledger with the current time (used by `main` before serving).
pub async fn reconcile_startup(v: &Vault) {
    let n = v.reconcile_once().await;
    if n > 0 {
        tracing::info!(count = n, "reconciler: startup sweep resolved parts");
    }
}
