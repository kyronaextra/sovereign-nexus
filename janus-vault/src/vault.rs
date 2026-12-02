//! The vault: decree store + ledger + strict parser + Symmetry Verification + settlement.
//!
//! Concurrency (fix 4): the global `state` mutex is held only for the ledger snapshot and the
//! final "re-snapshot + re-validate + burn + reserve" step. The on-chain reads happen OUTSIDE it,
//! so a slow RPC for one payer does not stall the others. The per-payer lock is held for the whole
//! verify&#8594;settle span, so two decrees for the same payer cannot both verify against the same
//! on-chain nonce and then race each other's pinned nonce at broadcast.
//!
//! Confirmation depth (fix 1): the settler returns `Submitted` (with the raw tx) until a receipt is
//! `confirmations` deep. `Confirmed` is only written by the reconciler once depth is reached; a
//! `Confirmed` part still inside the reorg window is re-checked and moved back to `Submitted` if
//! its receipt disappears or changes block.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::chain::{send_targets, ChainError, ChainReader, TxReceipt};
use crate::config::JanusConfig;
use crate::ledger::{DecreeRegistration, Ledger, LedgerView, PartStatus};
use crate::parser::{self, ParsedDecree, Rejection};
use crate::pb::{Payment, Receipt, RegisterDecreeResponse, RejectionReason as R, SettlementStatus};
use crate::settlement::{rebroadcast, SettleOutcome, Settler};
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

    /// Fetch (or create) a payer lock and sweep entries no longer held elsewhere.
    async fn payer_lock(&self, payer: alloy::primitives::Address) -> Arc<Mutex<()>> {
        let mut map = self.payer_locks.lock().await;
        map.retain(|_, v| Arc::strong_count(v) > 1);
        map.entry(payer).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
    }

    /// JANA registers the decree DIRECTLY (JANUS never trusts IMPER alone). Raw bytes are persisted
    /// first: same id + identical bytes is idempotent across restarts, different bytes is refused.
    pub async fn register_decree_bytes(&self, raw: &[u8]) -> RegisterDecreeResponse {
        let parsed = match parser::parse_decree(raw) {
            Ok(d) => d,
            Err(r) => return RegisterDecreeResponse { accepted: false, reason: r.reason as i32, message: r.to_string() },
        };
        if let Err(r) = self.validate_decree(&parsed) {
            return RegisterDecreeResponse { accepted: false, reason: r.reason as i32, message: r.to_string() };
        }
        let id = hex16(&parsed.decree_id);
        let now = (self.clock)();
        let reg = match self.state.lock().await.ledger.register_decree(id, raw.to_vec(), now).await {
            Ok(r) => r,
            Err(e) => return RegisterDecreeResponse { accepted: false, reason: R::LedgerUnavailable as i32, message: e.to_string() },
        };
        match reg {
            DecreeRegistration::Conflict => {
                return RegisterDecreeResponse {
                    accepted: false,
                    reason: R::DecreeAlreadyRegistered as i32,
                    message: "decree_id already registered with different content".into(),
                }
            }
            DecreeRegistration::New | DecreeRegistration::Same => {}
        }
        match self.insert_decree(parsed).await {
            Ok(()) => RegisterDecreeResponse { accepted: true, reason: R::Unspecified as i32, message: "registered".into() },
            Err(r) => RegisterDecreeResponse { accepted: false, reason: r.reason as i32, message: r.to_string() },
        }
    }

    async fn insert_decree(&self, d: ParsedDecree) -> Result<(), Rejection> {
        let mut st = self.state.lock().await;
        if st.decrees.contains_key(&d.decree_id) {
            return Ok(()); // idempotent re-register of identical content
        }
        st.decrees.insert(d.decree_id, d);
        Ok(())
    }

    /// Structural + static checks that do not need the chain (also run on the startup reload).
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
        if canonical_usdc(d.chain_id) != Some(d.token) {
            return Err(Rejection::new(R::TokenNotCanonicalUsdc, "token is not Circle USDC for this chain"));
        }
        if d.payer == alloy::primitives::Address::ZERO {
            return Err(Rejection::new(R::PayerInvalid, "payer_address is zero"));
        }
        Ok(())
    }

    /// Reload every non-expired decree from the ledger into memory (fix 6). Invalid ones are logged
    /// and skipped. Does not touch the registry rows.
    pub async fn load_decrees(&self) -> usize {
        let bodies = match self.state.lock().await.ledger.all_decrees().await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("load_decrees: {e}");
                return 0;
            }
        };
        let mut loaded = 0;
        for body in bodies {
            match parser::parse_decree(&body) {
                Ok(d) if self.validate_decree(&d).is_ok() => {
                    if self.insert_decree(d).await.is_ok() {
                        loaded += 1;
                    }
                }
                Ok(d) => {
                    let id = hex16(&d.decree_id);
                    tracing::warn!(decree = %id, "load_decrees: skipping invalid/expired decree");
                }
                Err(r) => tracing::warn!("load_decrees: skipping undecodable decree: {r}"),
            }
        }
        loaded
    }

    fn rejected(mut base: Receipt, r: &Rejection) -> Receipt {
        base.status = SettlementStatus::Rejected as i32;
        base.reason = r.reason as i32;
        base.message = r.to_string();
        base
    }

    /// Re-validate the ledger-dependent checks against a fresh snapshot (fix 4's second lock pass).
    fn recheck(&self, view: &LedgerView, p: &parser::ParsedProposal, decree: &ParsedDecree) -> Option<R> {
        if view.nonce_used {
            return Some(R::NonceReplay);
        }
        if view.spent_on_decree.saturating_add(p.amount_units) > decree.max_price_units {
            return Some(R::AmountOverMaxPrice);
        }
        if !crate::symmetry::part_split_valid(p, &self.cfg, view) {
            return Some(R::PartSplitInvalid);
        }
        None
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

        // Payer lock for the whole span.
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

        // (1) snapshot under the lock, then release it.
        let (decree, view) = {
            let st = self.state.lock().await;
            let decree = st.decrees.get(&p.decree_id).cloned();
            match st.ledger.snapshot(&id, &nonce, now).await {
                Ok(v) => (decree, v),
                Err(e) => {
                    let _ = st.ledger.burn_nonce(nonce, deadline, now).await;
                    return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
                }
            }
        };

        // (2) on-chain verify WITHOUT the global lock (per-payer lock still held).
        let verdict = symmetry::verify(decree.as_ref(), &p, &self.cfg, &view, self.chain.as_ref(), now).await;
        base.symmetry = Some(verdict.result.clone());
        let verified = match verdict.outcome {
            Ok(v) => v,
            Err(r) => {
                let _ = self.state.lock().await.ledger.burn_nonce(nonce, deadline, now).await;
                return Self::rejected(base, &r);
            }
        };

        // (3) re-snapshot + re-validate ledger checks + burn + reserve under the lock.
        let tx_nonce = verified.attestation().payer_nonce();
        let reserve_err = {
            let mut st = self.state.lock().await;
            let fresh = match st.ledger.snapshot(&id, &nonce, now).await {
                Ok(v) => v,
                Err(e) => {
                    let _ = st.ledger.burn_nonce(nonce, deadline, now).await;
                    return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
                }
            };
            if let Some(r) = self.recheck(&fresh, &p, decree.as_ref().unwrap()) {
                let _ = st.ledger.burn_nonce(nonce, deadline, now).await;
                return Self::rejected(base, &Rejection::new(r, "ledger changed during verification"));
            }
            if let Err(e) = st.ledger.burn_nonce(nonce, deadline, now).await {
                return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
            }
            if let Err(e) = st
                .ledger
                .reserve(id.clone(), part, total_parts, amount, total, deadline, now, payer.to_string(), tx_nonce as i64)
                .await
            {
                Some(e)
            } else {
                None
            }
        };
        if let Some(e) = reserve_err {
            return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
        }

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
            SettleOutcome::Submitted { tx_hash, raw_tx } => {
                let mut st = self.state.lock().await;
                if let Err(e) = st.ledger.mark_submitted(id.clone(), part, tx_hash.clone(), raw_tx, now).await {
                    tracing::error!(decree = %id, part, "ledger mark_submitted failed: {e}");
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
        let hash_kept = matches!(
            status,
            SettlementStatus::Submitted | SettlementStatus::Confirmed | SettlementStatus::Reverted
        ) && !hash.is_empty();
        base.status = if hash_kept { status as i32 } else { SettlementStatus::NotSent as i32 };
        base.tx_hash = if hash_kept { hash } else { String::new() };
        base.amount_units = if matches!(status, SettlementStatus::Submitted | SettlementStatus::Confirmed) { amount } else { 0 };
        base.message = msg;
        base.payments.push(Payment { part, amount_units: base.amount_units, tx_hash: base.tx_hash.clone(), status: base.status });
        base
    }

    /// One reconciler sweep (fix 1 + 2). Confirms at depth, reverts, rebroadcasts stuck txs, and
    /// re-checks confirmed parts inside the reorg window.
    pub async fn reconcile_once(&self) -> usize {
        let now = (self.clock)();
        let grace = self.cfg.reconcile_grace_secs;
        let interval = self.cfg.reconcile_interval_secs as i64;
        let conf = self.cfg.confirmations;
        let mut touched = 0;

        // Confirmed parts: re-check depth / reorg while inside the window.
        if let Ok(open) = self.state.lock().await.ledger.open_parts().await {
            for part in open.iter().filter(|p| p.status == PartStatus::Confirmed) {
                let mut still_deep = false;
                if let Ok(TxReceipt::Success { block }) = self.chain.receipt(&part.tx_hash).await {
                    if let Ok(latest) = self.chain.latest_block().await {
                        if latest.saturating_sub(block).saturating_add(1) >= conf {
                            still_deep = true;
                        }
                    }
                }
                if still_deep {
                    continue;
                }
                let mut st = self.state.lock().await;
                if st.ledger.reset_to_submitted(part.intent.clone(), part.part, now).await.is_ok() {
                    touched += 1;
                }
            }
        }

        // Submitted parts: rebroadcast if stale.
        if let Ok(due) = self.state.lock().await.ledger.due_for_rebroadcast(now, interval).await {
            let targets = send_targets(self.chain.as_ref());
            for part in due {
                if let Some(providers) = &targets {
                    if rebroadcast(providers, &part.raw_tx).await {
                        let _ = self.state.lock().await.ledger.mark_rebroadcast(part.intent.clone(), part.part, now).await;
                    }
                }
            }
        }
        // Submitted parts: act on receipts (confirm at depth / revert / release past window).
        if let Ok(stuck) = self.state.lock().await.ledger.stuck_parts().await {
            for part in stuck {
                // Read the mined nonce BEFORE the receipt so a tx that lands in between is not lost.
                let mined = self.chain.mined_nonce(parse_addr(&part.payer)).await.ok();
                match self.chain.receipt(&part.tx_hash).await {
                    Ok(TxReceipt::Success { block }) => {
                        if let Ok(latest) = self.chain.latest_block().await {
                            if latest.saturating_sub(block).saturating_add(1) >= conf {
                                let mut st = self.state.lock().await;
                                if st.ledger.mark_part(part.intent.clone(), part.part, PartStatus::Confirmed, part.tx_hash.clone()).await.is_ok() {
                                    touched += 1;
                                }
                            }
                        }
                    }
                    Ok(TxReceipt::Reverted { .. }) => {
                        let mut st = self.state.lock().await;
                        if st.ledger.mark_reverted(part.intent.clone(), part.part, part.tx_hash.clone(), part.amount_units, part.reserved_unix).await.is_ok() {
                            touched += 1;
                        }
                    }
                    Err(ChainError::NotFound(_)) if now > part.deadline_unix + grace => {
                        if let Some(m) = mined {
                            if part.tx_nonce >= 0 && m as i64 > part.tx_nonce {
                                let mut st = self.state.lock().await;
                                if st.ledger.release(part.intent.clone(), part.part, part.amount_units, part.reserved_unix).await.is_ok() {
                                    touched += 1;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        touched
    }

    pub async fn prune_nonces(&self, now_unix: i64) -> Result<usize, crate::ledger::LedgerError> {
        self.state.lock().await.ledger.prune_expired_nonces(now_unix).await
    }
}

fn parse_addr(s: &str) -> alloy::primitives::Address {
    use std::str::FromStr;
    alloy::primitives::Address::from_str(s).unwrap_or(alloy::primitives::Address::ZERO)
}

/// A startup hook that seeds the ledger with the current time (used by `main` before serving).
pub async fn reconcile_startup(v: &Vault) {
    let n = v.reconcile_once().await;
    if n > 0 {
        tracing::info!(count = n, "reconciler: startup sweep resolved parts");
    }
}
