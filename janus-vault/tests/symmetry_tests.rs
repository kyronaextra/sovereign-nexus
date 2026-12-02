//! Symmetry Verification + the mandatory independent on-chain check (mocked RPC).
mod common;
use alloy::primitives::{address, Address, U256};
use common::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use janus_vault::chain::{ChainError, ChainReader, MockChain};
use janus_vault::ledger::Ledger;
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

// ---------------- happy path ----------------

#[tokio::test]
async fn honest_proposal_passes_offline_and_onchain_then_reaches_settler_once() {
    let mut p = proposal(80_000, 1);
    p.reported = honest_report();
    let (r, s, chain) = run(honest_chain(), p).await;
    assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);
    let sym = r.symmetry.unwrap();
    assert!(sym.ok && sym.onchain_checked);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
    assert!(chain.calls.load(Ordering::SeqCst) >= 7, "on-chain check must actually query the RPC");
}

#[tokio::test]
async fn disabled_settler_means_not_sent_with_no_hash() {
    let chain: Arc<dyn ChainReader> = Arc::new(honest_chain());
    let v = janus_vault::vault::Vault::new(
        cfg(),
        chain,
        Arc::new(DisabledSettler { reason: "off".into() }),
        Arc::new(|| NOW),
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
    // Fix 3: revert keeps the hash and the REVERTED status; spend is released.
    assert_eq!(r.status, S::Reverted as i32);
    assert_eq!(r.tx_hash, "0xrev");
    assert_eq!(r.amount_units, 0, "a revert moves nothing");
    let r2 = v.verify_and_settle_bytes(&enc(&proposal(100_000, 2))).await;
    assert!(r2.symmetry.unwrap().ok);
}

// ---------------- per-payer lock (fix 1) ----------------

/// Two decrees for the same payer, both verified against nonce 7, must not both reach the
/// settler with nonce 7 concurrently: the second verify waits for the first settle.
#[tokio::test]
async fn same_payer_serializes_settlement() {
    let s = Arc::new(SlowSettler { delay: Duration::from_millis(200), calls: std::sync::atomic::AtomicUsize::new(0) });
    let v = janus_vault::vault::Vault::new(cfg(), Arc::new(honest_chain()), s.clone(), Arc::new(|| NOW), Ledger::open_memory().await.unwrap());
    let mut d2 = decree();
    d2.decree_id = vec![8u8; 16];
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    assert!(v.register_decree_bytes(&enc(&d2)).await.accepted);

    let mut p2 = proposal(80_000, 2);
    p2.decree_id = vec![8u8; 16];
    let start = Instant::now();
    let (b1, b2) = (enc(&proposal(80_000, 1)), enc(&p2));
    let (r1, r2) = tokio::join!(v.verify_and_settle_bytes(&b1), v.verify_and_settle_bytes(&b2));
    // Both must succeed and the slow settler must have seen exactly two calls in 2*200ms.
    assert_eq!(r1.status, S::Confirmed as i32, "{}", r1.message);
    assert_eq!(r2.status, S::Confirmed as i32, "{}", r2.message);
    assert!(start.elapsed() >= Duration::from_millis(350), "settlement should serialize, took {:?}", start.elapsed());
    assert_eq!(s.calls.load(Ordering::SeqCst), 2);
}

/// Two different payers must run concurrently, proving the lock is per payer not global.
#[tokio::test]
async fn different_payers_run_concurrently() {
    let s = Arc::new(SlowSettler { delay: Duration::from_millis(200), calls: std::sync::atomic::AtomicUsize::new(0) });
    let v = janus_vault::vault::Vault::new(cfg(), Arc::new(honest_chain()), s.clone(), Arc::new(|| NOW), Ledger::open_memory().await.unwrap());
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
    let (b1, b2) = (enc(&proposal(80_000, 1)), enc(&p2));
    let (r1, r2) = tokio::join!(v.verify_and_settle_bytes(&b1), v.verify_and_settle_bytes(&b2));
    assert_eq!(r1.status, S::Confirmed as i32, "{}", r1.message);
    assert_eq!(r2.status, S::Confirmed as i32, "{}", r2.message);
    assert!(start.elapsed() < Duration::from_millis(380), "different payers should overlap, took {:?}", start.elapsed());
}

// ---------------- Lying Gateway ----------------

#[tokio::test]
async fn lie_amount_over_max_price() {
    let (r, s, chain) = run(honest_chain(), proposal(100_001, 1)).await;
    assert_rejected(&r, &s, R::AmountOverMaxPrice);
    assert_eq!(chain.calls.load(Ordering::SeqCst), 0, "offline failure: no RPC needed");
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

type Mutation = Box<dyn Fn(&mut SettlementProposal)>;

#[tokio::test]
async fn deny_list_deadline_parts_commitment_limits() {
    let cases: Vec<(Mutation, R)> = vec![
        (Box::new(|p| p.merchant_address = DENIED.to_vec()), R::MerchantDenylisted),
        (Box::new(|p| p.merchant_address = PAYER.to_vec()), R::MerchantInvalid),
        (Box::new(|p| p.deadline_unix = NOW - 1), R::DeadlineInvalid),
        (Box::new(|p| p.deadline_unix = NOW + 601), R::DeadlineInvalid),
        (
            Box::new(|p| {
                p.part = 3;
                p.total_parts = 2
            }),
            R::PartInvalid,
        ),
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

// ---------------- two-part split (fix C) ----------------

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
    let s = settler(SettleOutcome::Submitted { tx_hash: "0xpending".into(), raw_tx: String::new() });
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Submitted as i32);
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(reason(&r2), R::PartSplitInvalid, "part 1 is not CONFIRMED yet");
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

// ---------------- durable ledger across restarts (fix E) ----------------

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

// ---------------- durable decree registry (fix 7) ----------------

#[tokio::test]
async fn same_decree_id_different_body_after_restart_is_already_registered() {
    let path = temp_db("decree");
    let c = cfg();
    {
        let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), c.clone(), Ledger::open(&path).await.unwrap());
        assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
        // Idempotent within the same process too.
        assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    }
    let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), c, Ledger::open(&path).await.unwrap());
    // Same bytes, fresh process: still idempotent.
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    // Different content for the same id: refused.
    let mut d = decree();
    d.max_price_units = 200_000;
    let resp = v.register_decree_bytes(&enc(&d)).await;
    assert!(!resp.accepted);
    assert_eq!(resp.reason, R::DecreeAlreadyRegistered as i32);
    drop(v);
    remove_db(&path);
}

// ---------------- reconciler (fix 2) ----------------

#[tokio::test]
async fn reconciler_confirms_a_submitted_part() {
    let mut chain = honest_chain();
    chain.receipts.insert("0xpend".into(), janus_vault::chain::TxReceipt::Success { block: 5 });
    let s = settler(SettleOutcome::Submitted { tx_hash: "0xpend".into(), raw_tx: String::new() });
    let v = vault_with(Arc::new(chain), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Submitted as i32);
    // Before reconcile, part 2 is refused (part 1 not confirmed).
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(reason(&r2), R::PartSplitInvalid);
    assert_eq!(v.reconcile_once().await, 1);
    // Now part 2 verifies and reaches the settler (whose fixed outcome here is `submitted`).
    let r3 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 3))).await;
    assert!(r3.symmetry.as_ref().unwrap().ok, "{}", r3.message);
    assert_eq!(r3.status, S::Submitted as i32, "{}", r3.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn reconciler_releases_a_reverted_part() {
    let mut chain = honest_chain();
    chain.receipts.insert("0xpend".into(), janus_vault::chain::TxReceipt::Reverted { block: 5 });
    let s = settler(SettleOutcome::Submitted { tx_hash: "0xpend".into(), raw_tx: String::new() });
    let v = vault_with(Arc::new(chain), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Submitted as i32);
    assert_eq!(v.reconcile_once().await, 1);
    // After the reconciler sees the revert, part 1 is retryable.
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 2))).await;
    assert_eq!(r2.status, S::Submitted as i32, "{}", r2.message);
}

#[tokio::test]
async fn reconciler_reverted_receipt_on_single_part_releases_spend() {
    let mut chain = honest_chain();
    chain.receipts.insert("0xpend".into(), janus_vault::chain::TxReceipt::Reverted { block: 5 });
    let s = settler(SettleOutcome::Submitted { tx_hash: "0xpend".into(), raw_tx: String::new() });
    let v = vault_with(Arc::new(chain), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r.status, S::Submitted as i32);
    assert_eq!(v.reconcile_once().await, 1);
}

// Round 2: a submitted part with NO receipt is released only when provably dead: past
// deadline + grace AND the payer's mined nonce is already past the pinned tx nonce.
async fn not_found_case(mined_nonce: u64, at: i64) -> (usize, Receipt) {
    let mut chain = honest_chain(); // pending nonce 7 for PAYER; no receipts at all
    chain.mined_nonces.insert(PAYER, mined_nonce);
    let s = settler(SettleOutcome::Submitted { tx_hash: "0xlost".into(), raw_tx: String::new() });
    let now = Arc::new(std::sync::atomic::AtomicI64::new(NOW));
    let clock_now = now.clone();
    let clock: janus_vault::vault::Clock = Arc::new(move || clock_now.load(Ordering::SeqCst));
    // Daily cap 250_000: the 200_000 probe below fits only if the first 100_000 was released.
    let c = janus_vault::config::JanusConfig::from_toml_str("max_per_tx_units = 200000\nmax_daily_units = 250000\nrequire_two_part = false").unwrap();
    let v = janus_vault::vault::Vault::new(c, Arc::new(chain), s.clone(), clock, Ledger::open_memory().await.unwrap());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(100_000, 1))).await;
    assert_eq!(r.status, S::Submitted as i32, "{}", r.message);
    now.store(at, Ordering::SeqCst);
    let n = v.reconcile_once().await;
    let mut d2 = decree();
    d2.decree_id = vec![9u8; 16];
    d2.max_price_units = 200_000;
    d2.expires_at_unix = at + 600;
    assert!(v.register_decree_bytes(&enc(&d2)).await.accepted);
    let mut p = proposal(200_000, 2);
    p.decree_id = vec![9u8; 16];
    p.total_amount_units = 200_000;
    p.deadline_unix = at + 60;
    let probe = v.verify_and_settle_bytes(&enc(&p)).await;
    (n, probe)
}

#[tokio::test]
async fn reconciler_never_releases_a_missing_tx_whose_nonce_is_unconsumed() {
    // Past deadline + grace, but mined nonce 7 == pinned nonce 7: the signed tx can still land.
    let (n, probe) = not_found_case(7, NOW + 60 + 301).await;
    assert_eq!(n, 0, "must stay submitted");
    assert_eq!(reason(&probe), R::DailyLimit, "spend still counted: {}", probe.message);
}

#[tokio::test]
async fn reconciler_never_releases_within_grace() {
    let (n, _) = not_found_case(8, NOW + 60 + 10).await;
    assert_eq!(n, 0);
}

#[tokio::test]
async fn reconciler_releases_a_provably_dropped_tx() {
    // Mined nonce 8 > pinned 7 and no receipt for our hash: another tx consumed the nonce.
    let (n, probe) = not_found_case(8, NOW + 60 + 301).await;
    assert_eq!(n, 1);
    assert!(probe.symmetry.as_ref().unwrap().ok, "spend released: {}", probe.message);
}

// Round 2: revert-then-retry through the vault (not just the ledger).
#[tokio::test]
async fn reverted_part_one_can_be_retried_with_a_fresh_proposal() {
    let s = settler(SettleOutcome::Reverted { tx_hash: "0xrev1".into() });
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!((r1.status, r1.tx_hash.as_str(), r1.amount_units), (S::Reverted as i32, "0xrev1", 0));
    // Same nonce again: still a replay.
    let replay = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(reason(&replay), R::NonceReplay);
    // Fresh nonce: part 1 verifies again (the reverted row does not block it).
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 2))).await;
    assert!(r2.symmetry.as_ref().unwrap().ok, "{}", r2.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 2);
    // A reverted part 1 never unlocks part 2.
    let p2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 3))).await;
    assert_eq!(reason(&p2), R::PartSplitInvalid);
}

#[tokio::test]
async fn confirmed_part_one_cannot_be_retried() {
    let s = settler(confirmed());
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Confirmed as i32);
    let again = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 2))).await;
    assert_eq!(reason(&again), R::PartSplitInvalid);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
}

// Round 2: the per-payer lock map is swept, so it cannot grow without bound.
#[tokio::test]
async fn payer_lock_map_is_swept() {
    let s = settler(confirmed());
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    for i in 0..6u8 {
        // one decree per payment (a single-part decree pays once), alternating two payers
        let id = [20 + i; 16];
        let d = mk_decree(id, if i % 2 == 0 { PAYER } else { PAYER2 });
        assert!(v.register_decree_bytes(&enc(&d)).await.accepted);
        let mut p = proposal(1_000, 10 + i);
        p.decree_id = id.to_vec();
        let r = v.verify_and_settle_bytes(&enc(&p)).await;
        assert!(r.symmetry.as_ref().unwrap().ok, "{}", r.message);
    }
    // Only the most recent payer's (now idle) entry can remain until the next fetch sweeps it.
    assert!(v.payer_lock_entries().await <= 1, "{}", v.payer_lock_entries().await);
}

// Round 2: registration distinguishes a content conflict from a broken ledger.
#[tokio::test]
async fn register_ledger_failure_is_ledger_unavailable_not_already_registered() {
    let path = temp_db("regfail");
    let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), cfg(), Ledger::open(&path).await.unwrap());
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch("DROP TABLE decree;").unwrap();
    }
    let resp = v.register_decree_bytes(&enc(&decree())).await;
    assert!(!resp.accepted);
    assert_eq!(resp.reason, R::LedgerUnavailable as i32, "{}", resp.message);
    drop(v);
    remove_db(&path);
}

#[tokio::test]
async fn invalid_decree_is_never_persisted() {
    let path = temp_db("reginvalid");
    {
        let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), cfg(), Ledger::open(&path).await.unwrap());
        let mut bad = decree();
        bad.expires_at_unix = NOW - 1; // expired: fails policy validation
        assert!(!v.register_decree_bytes(&enc(&bad)).await.accepted);
    }
    // The same id with valid content is accepted: the invalid one never claimed the id.
    let v = vault_with_ledger(Arc::new(honest_chain()), settler(confirmed()), cfg(), Ledger::open(&path).await.unwrap());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    drop(v);
    remove_db(&path);
}

// ---------------- real-chain guard (fix B) through the vault ----------------

#[tokio::test]
async fn alloy_settler_refuses_mock_attestation_end_to_end() {
    use janus_vault::settlement::AlloySettler;
    let k = format!("0x{}", alloy::hex::encode(alloy::primitives::keccak256(format!("{:?}{}b", std::time::SystemTime::now(), std::process::id()))));
    unsafe {
        std::env::set_var("TEST_SIGNER_KEY_B", &k);
    }
    let chain: Arc<dyn ChainReader> = Arc::new(honest_chain()); // MockChain => attestation source Mock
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

// ---------------- Mandatory independent on-chain check ----------------

#[tokio::test]
async fn rpc_down_fails_closed() {
    let mut c = honest_chain();
    c.fail_all = Some(ChainError::Unavailable("connection refused".into()));
    let (r, s, _) = run(c, proposal(50_000, 1)).await;
    assert_rejected(&r, &s, R::OnchainRpcUnavailable);
    assert!(!r.symmetry.unwrap().onchain_checked);
}

struct SlowChain(MockChain);
#[tonic::async_trait]
impl ChainReader for SlowChain {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        tokio::time::sleep(Duration::from_secs(5)).await;
        self.0.chain_id().await
    }
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
        self.0.code_len(a).await
    }
    async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> {
        self.0.erc20_decimals(t).await
    }
    async fn erc20_balance(&self, t: Address, o: Address) -> Result<U256, ChainError> {
        self.0.erc20_balance(t, o).await
    }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
        self.0.eth_balance(a).await
    }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.0.nonce(a).await
    }
    async fn receipt(&self, h: &str) -> Result<janus_vault::chain::TxReceipt, ChainError> {
        self.0.receipt(h).await
    }
    fn describe(&self) -> String {
        "slow".into()
    }
}

#[tokio::test]
async fn rpc_timeout_fails_closed() {
    let c = janus_vault::config::JanusConfig::from_toml_str("rpc_timeout_ms = 50\nrequire_two_part = false").unwrap();
    let s = settler(confirmed());
    let v = vault_with(Arc::new(SlowChain(honest_chain())), s.clone(), c);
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
    let cfg2 = janus_vault::config::JanusConfig::from_toml_str(&format!("merchant_contract_allowlist = [\"{MERCHANT}\"]\nrequire_two_part = false")).unwrap();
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

// Fix 9: a balanceOf that reverts is a distinct code, not INSUFFICIENT_USDC.
#[tokio::test]
async fn balance_read_failure_has_its_own_code() {
    struct BalanceReverts(MockChain);
    #[tonic::async_trait]
    impl ChainReader for BalanceReverts {
        async fn chain_id(&self) -> Result<u64, ChainError> {
            self.0.chain_id().await
        }
        async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
            self.0.code_len(a).await
        }
        async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> {
            self.0.erc20_decimals(t).await
        }
        async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
            Err(ChainError::CallFailed("execution reverted".into()))
        }
        async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
            self.0.eth_balance(a).await
        }
        async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
            self.0.nonce(a).await
        }
        async fn receipt(&self, h: &str) -> Result<janus_vault::chain::TxReceipt, ChainError> {
            self.0.receipt(h).await
        }
        fn describe(&self) -> String {
            "balance reverts".into()
        }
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

// ---------------- config + key hygiene + lumina placeholder ----------------

#[test]
fn safe_defaults() {
    let d = janus_vault::config::JanusConfig::default();
    assert!(!d.settlement_enabled);
    assert!(!d.allow_mainnet);
    assert_eq!(d.allowed_chain_ids, vec![421_614]);
    assert_eq!(d.first_part_bps, 1000);
    assert!(d.require_two_part, "default is two_part");
    use janus_vault::config::JanusConfig as C;
    assert!(C::from_toml_str("allowed_chain_ids = [42161]").is_err());
    assert!(C::from_toml_str("allowed_chain_ids = [1]").is_err());
    assert!(C::from_toml_str("usdc_allowlist = [\"0x00\"]").is_err(), "USDC is not configurable");
    assert!(C::from_toml_str("first_part_bps = 10000").is_err());
    let b = C::from_toml_str(include_str!("../config/janus.toml")).unwrap();
    assert!(!b.settlement_enabled && !b.allow_mainnet);
    assert!(b.require_two_part && b.first_part_bps == 1000 && b.db_path.ends_with(".sqlite"));
    assert!(C::from_toml_str("first_part_bps = 0").is_err());
    assert!(C::from_toml_str("db_path = \"\"").is_err());
}

#[test]
fn signer_errors_and_debug_never_contain_key() {
    use janus_vault::settlement::AlloySettler;
    let chain: Arc<dyn ChainReader> = Arc::new(honest_chain());
    let secret = "not-a-key-SECRET-VALUE-123";
    unsafe {
        std::env::set_var("TEST_SIGNER_KEY_X", secret);
    }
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
