//! The vault: decree store + ledger + strict parser + Symmetry Verification + settlement.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::chain::ChainReader;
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
    chain: Arc<dyn ChainReader>,
    settler: Arc<dyn Settler>,
    clock: Clock,
}

impl Vault {
    pub fn new(cfg: JanusConfig, chain: Arc<dyn ChainReader>, settler: Arc<dyn Settler>, clock: Clock, ledger: Ledger) -> Self {
        Self { cfg, state: Mutex::new(State { decrees: HashMap::new(), ledger }), chain, settler, clock }
    }

    pub fn config(&self) -> &JanusConfig {
        &self.cfg
    }

    /// JANA registers the decree DIRECTLY (JANUS never trusts IMPER alone).
    pub async fn register_decree_bytes(&self, raw: &[u8]) -> RegisterDecreeResponse {
        let res = match parser::parse_decree(raw) {
            Ok(d) => self.register_decree(d).await,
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

        // Read ledger + verify + burn + reserve atomically under the lock (verification is serialized).
        // Any ledger error fails CLOSED with LEDGER_UNAVAILABLE before anything can be signed.
        let (id, nonce) = (hex16(&p.decree_id), hex16(&p.proposal_nonce));
        let verdict = {
            let mut guard = self.state.lock().await;
            let st = &mut *guard;
            let decree = st.decrees.get(&p.decree_id).cloned();
            let view = match st.ledger.snapshot(&id, &nonce, now) {
                Ok(v) => v,
                Err(e) => {
                    // Still try to burn the nonce so it can never be replayed later.
                    let _ = st.ledger.burn_nonce(&nonce, now);
                    return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
                }
            };
            let v = symmetry::verify(decree.as_ref(), &p, &self.cfg, &view, self.chain.as_ref(), now).await;
            // Always burn, even on rejection. If the burn cannot be made durable, nothing is sent.
            if let Err(e) = st.ledger.burn_nonce(&nonce, now) {
                base.symmetry = Some(v.result);
                return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
            }
            if v.outcome.is_ok() {
                if let Err(e) = st.ledger.reserve(&id, p.part, p.total_parts, p.amount_units, p.total_amount_units, now) {
                    base.symmetry = Some(v.result);
                    // Dropping the VerifiedDecree here means it can never reach settle().
                    return Self::rejected(base, &Rejection::new(R::LedgerUnavailable, e.to_string()));
                }
            }
            v
        };
        base.symmetry = Some(verdict.result);
        let verified = match verdict.outcome {
            Ok(v) => v,
            Err(r) => return Self::rejected(base, &r),
        };

        let (amount, part) = (verified.amount_units(), verified.part());
        let outcome = self.settler.settle(verified).await;
        let release = |ledger: &mut Ledger| {
            if let Err(e) = ledger.release(&id, part, amount, now) {
                // Fail closed: the reservation stays, so limits stay counted against it.
                tracing::error!(decree = %id, part, "ledger release failed: {e}");
            }
        };
        let mark = |ledger: &mut Ledger, s: PartStatus, h: &str| {
            if let Err(e) = ledger.mark_part(&id, part, s, h) {
                // Fail closed: part stays `reserved`, so a dependent part 2 is refused.
                tracing::error!(decree = %id, part, "ledger mark_part failed: {e}");
            }
        };
        let (status, hash, msg) = match outcome {
            SettleOutcome::NotSent { reason, code } => {
                release(&mut self.state.lock().await.ledger);
                if let Some(c) = code {
                    base.reason = c as i32;
                }
                (SettlementStatus::NotSent, String::new(), format!("verified; not_sent: {reason}"))
            }
            SettleOutcome::Reverted { tx_hash } => {
                release(&mut self.state.lock().await.ledger);
                (SettlementStatus::NotSent, tx_hash, "not_sent: transaction reverted".into())
            }
            SettleOutcome::Submitted { tx_hash } => {
                mark(&mut self.state.lock().await.ledger, PartStatus::Submitted, &tx_hash);
                (SettlementStatus::Submitted, tx_hash, "submitted; awaiting confirmation".into())
            }
            SettleOutcome::Confirmed { tx_hash } => {
                mark(&mut self.state.lock().await.ledger, PartStatus::Confirmed, &tx_hash);
                (SettlementStatus::Confirmed, tx_hash, "confirmed on chain".into())
            }
        };
        let sent = matches!(status, SettlementStatus::Submitted | SettlementStatus::Confirmed) && !hash.is_empty();
        base.status = if sent { status as i32 } else { SettlementStatus::NotSent as i32 };
        base.tx_hash = if sent { hash } else { String::new() };
        base.amount_units = if sent { amount } else { 0 };
        base.message = msg;
        base.payments.push(Payment { part, amount_units: base.amount_units, tx_hash: base.tx_hash.clone(), status: base.status });
        base
    }
}
