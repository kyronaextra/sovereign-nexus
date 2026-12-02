//! Symmetry Verification + the mandatory independent on-chain check (mocked RPC).
mod common;
use alloy::primitives::{address, Address, U256};
use common::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use janus_vault::chain::{ChainError, ChainReader, MockChain, TxReceipt};
use janus_vault::ledger::{Ledger, PartStatus};
use janus_vault::pb::{Receipt, RejectionReason as R, SettlementProposal, SettlementStatus as S};
use janus_vault::settlement::{DisabledSettler, SettleOutcome};

async fn run_with(chain: MockChain, p: SettlementProposal, c: janus_vault::config::JanusConfig) -> (Receipt, Arc<MockSettler>, Arc<MockChain>) {
    let chain = Arc::new(chain);
    let s = settler(confirmed());
    let v = vault_with(chain.clone(), s.clone(), c);
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&p)).await;
    (r, s, chain)
}

async fn run(chain: MockChain, p: SettlementProposal) -> (Receipt, Arc<MockSettler>, Arc<MockChain>) {
    run_with(chain, p, cfg()).await
}

fn reason(r: &Receipt) -> R {
    R::try_from(r.reason).unwrap()
}

fn assert_rejected(r: &Receipt, s: &MockSettler, want: R) {
    assert_eq!(reason(r), want, "message: {}", r.message);
    assert_eq!(r.status, S::Rejected as i32);
    assert_eq!(s.calls.load(Ordering::SeqCst), 0, "settler must not be reached");
    assert!(r.tx_hash.is_empty());
    assert_eq!(r.amount_units, 0);
}

fn assert_failed_check(r: &Receipt, name: &str) {
    assert_eq!(r.status, S::Rejected as i32, "{}", r.message);
    let sym = r.symmetry.clone().unwrap();
    assert!(sym.checks.iter().any(|c| c.name == name && !c.passed), "{name} should fail: {}", r.message);
}

#[tokio::test]
async fn honest_proposal_passes_offline_and_onchain_then_reaches_settler_once() {
    let mut p = proposal(80_000, 1);
    p.reported = honest_report();
    let (r, s, chain) = run(honest_chain(), p).await;
    assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);
    let sym = r.symmetry.unwrap();
    assert!(sym.ok && sym.onchain_checked);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
    assert!(chain.calls.load(Ordering::SeqCst) >= 7);
}

#[tokio::test]
async fn disabled_settler_means_not_sent_with_no_hash() {
    let chain: Arc<dyn ChainReader> = Arc::new(honest_chain());
    let v = janus_vault::vault::Vault::new(
        cfg(), chain, Arc::new(DisabledSettler { reason: "off".into() }), Arc::new(|| NOW),
        Ledger::open_memory().await.unwrap(),
    );
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r.status, S::NotSent as i32);
    assert!(r.symmetry.unwrap().onchain_checked);
    assert!(r.tx_hash.is_empty());
    assert_eq!(r.amount_units, 0);
}

#[tokio::test]
async fn reverted_tx_is_not_sent_and_releases_spend() {
    let chain = Arc::new(honest_chain());
    let s = settler(SettleOutcome::Reverted { tx_hash: "0xrev".into() });
    let v = vault_with(chain, s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(100_000, 1))).await;
    assert_eq!(r.status, S::Reverted as i32);
    assert_eq!(r.tx_hash, "0xrev");
    assert_eq!(r.amount_units, 0, "a revert moves nothing");
    let r2 = v.verify_and_settle_bytes(&enc(&proposal(100_000, 2))).await;
    assert!(r2.symmetry.unwrap().ok);
}

// fix 4: different payers' on-chain checks overlap (slow chain), same payer serializes.
struct SlowChain(MockChain, Duration);
#[tonic::async_trait]
impl ChainReader for SlowChain {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        tokio::time::sleep(self.1).await;
        self.0.chain_id().await
    }
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> { self.0.code_len(a).await }
    async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> { self.0.erc20_decimals(t).await }
    async fn erc20_balance(&self, t: Address, o: Address) -> Result<U256, ChainError> { self.0.erc20_balance(t, o).await }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> { self.0.eth_balance(a).await }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> { self.0.nonce(a).await }
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> { self.0.mined_nonce(a).await }
    async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> { self.0.receipt(h).await }
    async fn latest_block(&self) -> Result<u64, ChainError> { self.0.latest_block().await }
    fn describe(&self) -> String { "slow-chain".into() }
}

#[tokio::test]
async fn different_payers_onchain_overlaps() {
    let chain = Arc::new(SlowChain(honest_chain(), Duration::from_millis(150)));
    let v = janus_vault::vault::Vault::new(cfg(), chain, Arc::new(DisabledSettler { reason: "off".into() }), Arc::new(|| NOW), Ledger::open_memory().await.unwrap());
    let mut d1 = decree();
    d1.payer_address = PAYER.to_vec();
    let mut d2 = decree();
    d2.decree_id = vec![8u8; 16];
    d2.payer_address = PAYER2.to_vec();
    assert!(v.register_decree_bytes(&enc(&d1)).await.accepted);
    assert!(v.register_decree_bytes(&enc(&d2)).await.accepted);
    let mut p2 = proposal(80_000, 2);
    p2.decree_id = vec![8u8; 16];
    let start = Instant::now();
    let (r1, r2) = tokio::join!(v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))), v.verify_and_settle_bytes(&enc(&p2)));
    assert_eq!(r1.status, S::NotSent as i32);
    assert_eq!(r2.status, S::NotSent as i32);
    // Two 150ms chain_id calls in parallel: total well under 300ms if the global lock is not held.
    assert!(start.elapsed() < Duration::from_millis(280), "on-chain reads serialized: {:?}", start.elapsed());
}

// fix 1: a receipt below confirmation depth stays SUBMITTED.
#[tokio::test]
async fn shallow_receipt_stays_submitted() {
    let mut chain = honest_chain();
    chain.latest_block = 100; // receipt at 100 -> depth 1
    chain.receipts.insert("0x1".into(), TxReceipt::Success { block: 100 });
    let mut c = cfg();
    c.confirmations = 3;
    let s = settler(submitted("0x1"));
    let v = vault_with(Arc::new(chain), s.clone(), c);
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r.status, S::Submitted as i32, "{}", r.message);
}

// fix 1: the reconciler confirms once depth is reached.
#[tokio::test]
async fn reconciler_confirms_at_depth() {
    let mut chain = honest_chain();
    chain.latest_block = 100;
    chain.receipts.insert("0xpend".into(), TxReceipt::Success { block: 100 });
    let s = settler(submitted("0xpend"));
    let v = vault_with(Arc::new(chain), s.clone(), cfg()); // cfg() has confirmations = 1
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Submitted as i32);
    assert_eq!(v.reconcile_once().await, 1);
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(r2.status, S::Submitted as i32, "part 2 proceeds now that part 1 is confirmed: {}", r2.message);
}

// fix 1: a confirmed part whose receipt vanished inside the window goes back to SUBMITTED.
#[tokio::test]
async fn reorg_moves_confirmed_back_to_submitted() {
    let mut chain = honest_chain();
    chain.latest_block = 100;
    let s = settler(confirmed());
    let v = vault_with(Arc::new(chain), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Confirmed as i32);
    // Receipt for the confirmed hash was never inserted -> the reconciler sees NotFound and resets.
    assert_eq!(v.reconcile_once().await, 1);
    let parts = v.open_parts_for_test().await;
    assert_eq!(parts[0].status, PartStatus::Submitted);
}

// fix 2: the reconciler rebroadcasts a stuck submitted tx.
#[tokio::test]
async fn reconciler_rebroadcasts_stuck_tx() {
    let chain = honest_chain();
    let s = settler(submitted("0xstuck"));
    let v = vault_with(Arc::new(chain), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r.status, S::Submitted as i32);
    // No send providers on a MockChain, so rebroadcast is a no-op but must not panic and the sweep runs.
    let _ = v.reconcile_once().await;
}

// fix 2: a NotFound part is released only after the deadline + grace AND the mined nonce passed.
#[tokio::test]
async fn notfound_released_only_past_window_and_nonce_consumed() {
    let mut chain = honest_chain();
    chain.nonces.insert(PAYER, 7);
    chain.mined_nonces.insert(PAYER, 8); // mined nonce > pinned 7 -> proof it cannot land
    let s = settler(submitted("0xghost"));
    let mut c = cfg();
    c.reconcile_grace_secs = 0;
    let v = vault_with(Arc::new(chain), s.clone(), c);
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r.status, S::Submitted as i32);
    // Deadline is NOW+60; NOW is the clock, so not past the window yet.
    assert_eq!(v.reconcile_once().await, 0);
    // Advance the clock past the deadline by using a vault with a later clock: rebuild.
    let mut chain = honest_chain();
    chain.mined_nonces.insert(PAYER, 8);
    let later = Arc::new(|| NOW + 120);
    let s2 = settler(submitted("0xghost"));
    let v2 = janus_vault::vault::Vault::new(c, Arc::new(chain), s2, later, Ledger::open_memory().await.unwrap());
    assert!(v2.register_decree_bytes(&enc(&decree())).await.accepted);
    let r2 = v2.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r2.status, S::Submitted as i32);
    assert_eq!(v2.reconcile_once().await, 1);
}

// fix 6: decrees survive a restart (file ledger, two vaults).
#[tokio::test]
async fn decrees_reload_after_restart() {
    let path = temp_db("reload");
    let c = cfg();
    {
        let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), c.clone(), Ledger::open(&path).await.unwrap());
        assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    }
    let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), c, Ledger::open(&path).await.unwrap());
    assert_eq!(v.load_decrees().await, 1);
    // A proposal against the reloaded decree verifies (not DECREE_NOT_REGISTERED).
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_ne!(reason(&r), R::DecreeNotRegistered, "{}", r.message);
    drop(v);
    remove_db(&path);
}

#[tokio::test]
async fn lie_amount_over_max_price() {
    let (r, s, chain) = run(honest_chain(), proposal(100_001, 1)).await;
    assert_rejected(&r, &s, R::AmountOverMaxPrice);
    assert_eq!(chain.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn lie_recipient_vs_pinned_merchant() {
    let chain = Arc::new(honest_chain());
    let s = settler(confirmed());
    let v = vault_with(chain, s.clone(), cfg());
    let mut d = decree();
    d.merchant_address = address!("3333333333333333333333333333333333333333").to_vec();
    assert!(v.register_decree_bytes(&enc(&d)).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(50_000, 1))).await;
    assert_rejected(&r, &s, R::MerchantMismatch);
}

#[tokio::test]
async fn lie_chain_id() {
    let mut p = proposal(50_000, 1);
    p.chain_id = 42_161;
    let (r, s, _) = run(honest_chain(), p).await;
    assert_rejected(&r, &s, R::ChainMismatch);
}

#[tokio::test]
async fn lie_token_lookalike() {
    let mut p = proposal(50_000, 1);
    p.token_address = address!("75faf114eafb1BDbe2F0316DF893fd58CE46AA4e").to_vec();
    let (r, s, _) = run(honest_chain(), p).await;
    assert_rejected(&r, &s, R::TokenMismatch);
}

#[tokio::test]
async fn decree_with_non_circle_token_is_refused_at_registration() {
    let v = vault_with(Arc::new(honest_chain()), settler(confirmed()), cfg());
    let mut d = decree();
    d.token_address = vec![0x99; 20];
    let resp = v.register_decree_bytes(&enc(&d)).await;
    assert!(!resp.accepted);
    assert_eq!(resp.reason, R::TokenNotCanonicalUsdc as i32);
}

#[tokio::test]
async fn unregistered_decree_rejected() {
    let s = settler(confirmed());
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    let r = v.verify_and_settle_bytes(&enc(&proposal(50_000, 1))).await;
    assert_rejected(&r, &s, R::DecreeNotRegistered);
}

#[tokio::test]
async fn replayed_nonce_rejected() {
    let chain = Arc::new(honest_chain());
    let s = settler(SettleOutcome::not_sent("x"));
    let v = vault_with(chain, s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let _ = v.verify_and_settle_bytes(&enc(&proposal(10_000, 9))).await;
    let r = v.verify_and_settle_bytes(&enc(&proposal(10_000, 9))).await;
    assert_eq!(reason(&r), R::NonceReplay);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn deny_list_deadline_parts_commitment_limits() {
    let cases: Vec<(Box<dyn Fn(&mut SettlementProposal)>, R)> = vec![
        (Box::new(|p| p.merchant_address = DENIED.to_vec()), R::MerchantDenylisted),
        (Box::new(|p| p.merchant_address = PAYER.to_vec()), R::MerchantInvalid),
        (Box::new(|p| p.deadline_unix = NOW - 1), R::DeadlineInvalid),
        (Box::new(|p| p.deadline_unix = NOW + 601), R::DeadlineInvalid),
        (Box::new(|p| { p.part = 3; p.total_parts = 2 }), R::PartInvalid),
        (Box::new(|p| p.proof.as_mut().unwrap().sha256_commitment = vec![0; 32]), R::ProofInvalid),
        (Box::new(|p| p.amount_units = 0), R::AmountZero),
    ];
    for (mutate, want) in cases {
        let mut p = proposal(50_000, 1);
        mutate(&mut p);
        let (r, s, _) = run(honest_chain(), p).await;
        assert_rejected(&r, &s, want);
    }
    let c = janus_vault::config::JanusConfig::from_toml_str("max_per_tx_units = 40000\nmax_daily_units = 300000").unwrap();
    let (r, s, _) = run_with(honest_chain(), proposal(50_000, 1), c).await;
    assert_rejected(&r, &s, R::PerTxLimit);
}

#[tokio::test]
async fn part_one_must_be_the_configured_bps() {
    let chain = Arc::new(honest_chain());
    let s = settler(confirmed());
    let v = vault_with(chain, s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&two_part(4_000, 1, 80_000, 1))).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
    let r = v.verify_and_settle_bytes(&enc(&two_part(80_000, 1, 80_000, 2))).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
}

#[tokio::test]
async fn part_two_requires_a_recorded_part_one() {
    let chain = Arc::new(honest_chain());
    let s = settler(confirmed());
    let v = vault_with(chain, s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 1))).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
    let r = v.verify_and_settle_bytes(&enc(&two_part(80_000, 2, 80_000, 2))).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
}

#[tokio::test]
async fn two_part_happy_path_then_no_third_payment() {
    let s = settler(confirmed());
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Confirmed as i32, "{}", r1.message);
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(r2.status, S::Confirmed as i32, "{}", r2.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 2);
    let r3 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 3))).await;
    assert_failed_check(&r3, "part_split_valid");
    let r4 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 4))).await;
    assert_failed_check(&r4, "part_split_valid");
    assert_eq!(s.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn part_two_refused_while_part_one_only_submitted() {
    let s = settler(submitted("0xpending"));
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Submitted as i32);
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(reason(&r2), R::PartSplitInvalid);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn part_one_not_sent_is_released_and_can_be_retried() {
    let s = settler(SettleOutcome::not_sent("off"));
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::NotSent as i32);
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(reason(&r2), R::PartSplitInvalid);
    let r3 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 3))).await;
    assert_eq!(r3.status, S::NotSent as i32, "{}", r3.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn require_two_part_refuses_single_part_bypass() {
    let mut c = cfg();
    c.require_two_part = true;
    let (r, s, _) = run_with(honest_chain(), proposal(80_000, 1), c).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
}

#[tokio::test]
async fn single_part_total_must_equal_amount() {
    let mut p = proposal(80_000, 1);
    p.total_amount_units = 0;
    let (r, s, _) = run(honest_chain(), p).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
    let mut p = proposal(80_000, 1);
    p.total_amount_units = 100_001;
    let (r, s, _) = run(honest_chain(), p).await;
    assert_rejected(&r, &s, R::AmountOverMaxPrice);
}

#[tokio::test]
async fn ledger_survives_restart_no_nonce_replay_and_limits_persist() {
    let path = temp_db("restart");
    let mut c = cfg();
    c.db_path = path.clone();
    let mut big = decree();
    big.max_price_units = 1_000_000;
    {
        let s = settler(confirmed());
        let v = vault_with_ledger(Arc::new(honest_chain()), s.clone(), c.clone(), Ledger::open(&path).await.unwrap());
        assert!(v.register_decree_bytes(&enc(&big)).await.accepted);
        let r = v.verify_and_settle_bytes(&enc(&two_part(10_000, 1, 100_000, 1))).await;
        assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);
        let mut d2 = big.clone();
        d2.decree_id = vec![8u8; 16];
        assert!(v.register_decree_bytes(&enc(&d2)).await.accepted);
        let mut p = proposal(190_000, 2);
        p.decree_id = vec![8u8; 16];
        let r = v.verify_and_settle_bytes(&enc(&p)).await;
        assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);
    }

    let s = settler(confirmed());
    let v = vault_with_ledger(Arc::new(honest_chain()), s.clone(), c.clone(), Ledger::open(&path).await.unwrap());
    assert!(v.register_decree_bytes(&enc(&big)).await.accepted);

    let r = v.verify_and_settle_bytes(&enc(&two_part(90_000, 2, 100_000, 1))).await;
    assert_rejected(&r, &s, R::NonceReplay);

    let r = v.verify_and_settle_bytes(&enc(&two_part(90_000, 2, 100_000, 3))).await;
    assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);

    let mut d3 = big.clone();
    d3.decree_id = vec![9u8; 16];
    assert!(v.register_decree_bytes(&enc(&d3)).await.accepted);
    let mut p = proposal(20_000, 4);
    p.decree_id = vec![9u8; 16];
    let r = v.verify_and_settle_bytes(&enc(&p)).await;
    assert_eq!(r.status, S::Rejected as i32);
    assert_eq!(reason(&r), R::DailyLimit, "{}", r.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
    drop(v);
    remove_db(&path);
}

#[tokio::test]
async fn running_cap_per_decree_survives_restart() {
    let path = temp_db("cap");
    let c = cfg();
    {
        let s = settler(confirmed());
        let v = vault_with_ledger(Arc::new(honest_chain()), s, c.clone(), Ledger::open(&path).await.unwrap());
        assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
        let r = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
        assert_eq!(r.status, S::Confirmed as i32);
    }
    let s = settler(confirmed());
    let v = vault_with_ledger(Arc::new(honest_chain()), s.clone(), c, Ledger::open(&path).await.unwrap());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&two_part(9_500, 1, 95_000, 2))).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
    drop(v);
    remove_db(&path);
}

#[tokio::test]
async fn same_decree_id_different_body_after_restart_is_already_registered() {
    let path = temp_db("decree");
    let c = cfg();
    {
        let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), c.clone(), Ledger::open(&path).await.unwrap());
        assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
        assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    }
    let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), c, Ledger::open(&path).await.unwrap());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let mut d = decree();
    d.max_price_units = 200_000;
    let resp = v.register_decree_bytes(&enc(&d)).await;
    assert!(!resp.accepted);
    assert_eq!(resp.reason, R::DecreeAlreadyRegistered as i32);
    drop(v);
    remove_db(&path);
}

#[tokio::test]
async fn alloy_settler_refuses_mock_attestation_end_to_end() {
    use janus_vault::settlement::AlloySettler;
    let k = format!("0x{}", alloy::hex::encode(alloy::primitives::keccak256(format!("{:?}{}b", std::time::SystemTime::now(), std::process::id()))));
    unsafe { std::env::set_var("TEST_SIGNER_KEY_B", &k); }
    let chain: Arc<dyn ChainReader> = Arc::new(honest_chain());
    let settler = AlloySettler::from_env("TEST_SIGNER_KEY_B", Duration::from_secs(1), Duration::from_secs(1), 10_000_000_000_000, chain.clone()).unwrap();
    let payer = settler.from_address();
    let mut ch = honest_chain();
    ch.token_balances.insert((USDC, payer), U256::from(5_000_000u64));
    ch.eth.insert(payer, U256::from(10u64.pow(15)));
    ch.nonces.insert(payer, 7);
    let chain: Arc<dyn ChainReader> = Arc::new(ch);
    let v = janus_vault::vault::Vault::new(cfg(), chain, Arc::new(settler), Arc::new(|| NOW), Ledger::open_memory().await.unwrap());
    let mut d = decree();
    d.payer_address = payer.to_vec();
    assert!(v.register_decree_bytes(&enc(&d)).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r.status, S::NotSent as i32);
    assert!(r.message.contains("not real"), "{}", r.message);
    assert!(r.tx_hash.is_empty() && r.amount_units == 0);
}

#[tokio::test]
async fn rpc_down_fails_closed() {
    let mut c = honest_chain();
    c.fail_all = Some(ChainError::Unavailable("connection refused".into()));
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainRpcUnavailable);
    assert!(!r.symmetry.unwrap().onchain_checked);
}

#[tokio::test]
async fn rpc_timeout_fails_closed() {
    let c = janus_vault::config::JanusConfig::from_toml_str("rpc_timeout_ms = 50").unwrap();
    let s = settler(confirmed());
    let v = vault_with(Arc::new(SlowChain(honest_chain(), Duration::from_secs(5))), s.clone(), c);
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(50_000, 1))).await;
    assert_rejected(&r, &s, R::OnchainRpcUnavailable);
}

#[tokio::test]
async fn rpc_on_wrong_chain_rejected() {
    let mut c = honest_chain();
    c.chain_id = 42_161;
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainChainIdMismatch);
}

#[tokio::test]
async fn token_without_code_rejected() {
    let mut c = honest_chain();
    c.code_len.remove(&USDC);
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainTokenNoCode);
}

#[tokio::test]
async fn wrong_decimals_rejected() {
    let mut c = honest_chain();
    c.decimals.insert(USDC, 18);
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainDecimalsMismatch);
}

#[tokio::test]
async fn merchant_contract_rejected_unless_allowlisted() {
    let mut c = honest_chain();
    c.code_len.insert(MERCHANT, 500);
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainMerchantIsContract);

    let mut c = honest_chain();
    c.code_len.insert(MERCHANT, 500);
    let cfg2 = janus_vault::config::JanusConfig::from_toml_str(&format!("merchant_contract_allowlist = [\"{MERCHANT}\"]")).unwrap();
    let (r, s, _) = run_with(c, proposal(50_000, 1), cfg2).await;
    assert!(r.symmetry.unwrap().ok);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn insufficient_usdc_rejected() {
    let mut c = honest_chain();
    c.token_balances.insert((USDC, PAYER), U256::from(49_999u64));
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainInsufficientUsdc);
}

#[tokio::test]
async fn balance_read_failure_has_its_own_code() {
    struct BalanceReverts(MockChain);
    #[tonic::async_trait]
    impl ChainReader for BalanceReverts {
        async fn chain_id(&self) -> Result<u64, ChainError> { self.0.chain_id().await }
        async fn code_len(&self, a: Address) -> Result<usize, ChainError> { self.0.code_len(a).await }
        async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> { self.0.erc20_decimals(t).await }
        async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
            Err(ChainError::CallFailed("execution reverted".into()))
        }
        async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> { self.0.eth_balance(a).await }
        async fn nonce(&self, a: Address) -> Result<u64, ChainError> { self.0.nonce(a).await }
        async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> { self.0.mined_nonce(a).await }
        async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> { self.0.receipt(h).await }
        async fn latest_block(&self) -> Result<u64, ChainError> { self.0.latest_block().await }
        fn describe(&self) -> String { "balance reverts".into() }
    }
    let s = settler(confirmed());
    let v = vault_with(Arc::new(BalanceReverts(honest_chain())), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(50_000, 1))).await;
    assert_rejected(&r, &s, R::OnchainBalanceReadFailed);
}

#[tokio::test]
async fn ghost_balance_rejected() {
    let mut c = honest_chain();
    c.token_balances.insert((USDC, PAYER), U256::from(10_000u64));
    let mut p = proposal(50_000, 1);
    p.reported = honest_report();
    let (r, s, _) = run(c, p).await;
    assert_rejected(&r, &s, R::GhostBalance);
}

#[tokio::test]
async fn ghost_balance_rejected_even_when_chain_has_enough() {
    let mut p = proposal(50_000, 1);
    p.reported = honest_report();
    p.reported.as_mut().unwrap().payer_usdc_units = 9_000_000;
    let (r, s, _) = run(honest_chain(), p).await;
    assert_rejected(&r, &s, R::GhostBalance);
}

#[tokio::test]
async fn insufficient_gas_rejected() {
    let mut c = honest_chain();
    c.eth.insert(PAYER, U256::from(1u64));
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainInsufficientGas);
}

#[tokio::test]
async fn reported_nonce_and_chain_lies_rejected() {
    let mut p = proposal(50_000, 1);
    p.reported = honest_report();
    p.reported.as_mut().unwrap().payer_nonce = 6;
    let (r, s, _) = run(honest_chain(), p).await;
    assert_rejected(&r, &s, R::ReportedNonceMismatch);

    let mut p = proposal(50_000, 1);
    p.reported = honest_report();
    p.reported.as_mut().unwrap().chain_id = 1;
    let (r, s, _) = run(honest_chain(), p).await;
    assert_rejected(&r, &s, R::ReportedChainMismatch);
}

#[test]
fn safe_defaults() {
    let d = janus_vault::config::JanusConfig::default();
    assert!(!d.settlement_enabled);
    assert!(!d.allow_mainnet);
    assert_eq!(d.allowed_chain_ids, vec![421_614]);
    assert_eq!(d.first_part_bps, 1000);
    assert!(d.require_two_part);
    assert_eq!(d.confirmations, 3);
    use janus_vault::config::JanusConfig as C;
    assert!(C::from_toml_str("allowed_chain_ids = [42161]").is_err());
    assert!(C::from_toml_str("allowed_chain_ids = [1]").is_err());
    assert!(C::from_toml_str("usdc_allowlist = [\"0x00\"]").is_err());
    assert!(C::from_toml_str("first_part_bps = 10000").is_err());
    assert!(C::from_toml_str("confirmations = 0").is_err());
    let b = C::from_toml_str(include_str!("../config/janus.toml")).unwrap();
    assert!(!b.settlement_enabled && !b.allow_mainnet);
    assert!(b.require_two_part && b.first_part_bps == 1000 && b.db_path.ends_with(".sqlite"));
    assert!(b.confirmations >= 1);
}

#[test]
fn plaintext_needs_opt_in_off_loopback() {
    use janus_vault::config::JanusConfig as C;
    // loopback + plaintext: ok
    assert!(C::from_toml_str("listen_addr = \"127.0.0.1:50052\"").is_ok());
    // non-loopback + plaintext: needs allow_insecure_listen
    assert!(C::from_toml_str("listen_addr = \"0.0.0.0:50052\"").is_err());
    assert!(C::from_toml_str("listen_addr = \"0.0.0.0:50052\"\nallow_insecure_listen = true").is_ok());
    // cert without key is refused
    assert!(C::from_toml_str("tls_cert_path = \"c.pem\"").is_err());
}

#[test]
fn signer_errors_and_debug_never_contain_key() {
    use janus_vault::settlement::AlloySettler;
    let chain: Arc<dyn ChainReader> = Arc::new(honest_chain());
    let secret = "not-a-key-SECRET-VALUE-123";
    unsafe { std::env::set_var("TEST_SIGNER_KEY_X", secret); }
    let e = AlloySettler::from_env("TEST_SIGNER_KEY_X", Duration::from_secs(1), Duration::from_secs(1), 10_000_000_000_000, chain.clone()).unwrap_err();
    assert!(!e.contains(secret));
    let k = format!("0x{}", alloy::hex::encode(alloy::primitives::keccak256(format!("{:?}{}", std::time::SystemTime::now(), std::process::id()))));
    unsafe { std::env::set_var("TEST_SIGNER_KEY_Y", &k) };
    let s = AlloySettler::from_env("TEST_SIGNER_KEY_Y", Duration::from_secs(1), Duration::from_secs(1), 10_000_000_000_000, chain).unwrap();
    let dbg = format!("{s:?}");
    assert!(!dbg.contains(&k[2..]) && dbg.contains("redacted"));
}

#[test]
fn lumina_placeholder_state_machine() {
    use janus_vault::lumina::{is_terminal, transition_allowed};
    use janus_vault::lumina_pb::GlyphState as G;
    assert!(transition_allowed(G::Proposed, G::Verified));
    assert!(!transition_allowed(G::Proposed, G::Settled), "cannot settle without VERIFIED");
    assert!(is_terminal(G::Rejected) && !is_terminal(G::Verified));
}
