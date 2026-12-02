//! Symmetry Verification + the mandatory independent on-chain check (mocked RPC).
mod common;
use alloy::primitives::{address, Address, U256};
use common::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use janus_vault::chain::{ChainError, ChainReader, MockChain};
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

/// Every rejection: REJECTED, typed reason, settler never called, nothing sent.
fn assert_rejected(r: &Receipt, s: &MockSettler, want: R) {
    assert_eq!(reason(r), want, "message: {}", r.message);
    assert_eq!(r.status, S::Rejected as i32);
    assert_eq!(s.calls.load(Ordering::SeqCst), 0, "settler must not be reached");
    assert!(r.tx_hash.is_empty());
    assert_eq!(r.amount_units, 0);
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
        cfg(), chain, Arc::new(DisabledSettler { reason: "off".into() }), Arc::new(|| NOW),
        janus_vault::ledger::Ledger::open_memory().unwrap(),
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
    assert_eq!(r.status, S::NotSent as i32);
    assert!(r.tx_hash.is_empty());
    // spend released: a second full-price proposal is still within max_price
    let r2 = v.verify_and_settle_bytes(&enc(&proposal(100_000, 2))).await;
    assert!(r2.symmetry.unwrap().ok);
}

// ---------------- Lying Gateway: offline symmetry ----------------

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
    // per-tx limit (decree allows more than config does)
    let c = janus_vault::config::JanusConfig::from_toml_str("max_per_tx_units = 40000\nmax_daily_units = 300000").unwrap();
    let (r, s, _) = run_with(honest_chain(), proposal(50_000, 1), c).await;
    assert_rejected(&r, &s, R::PerTxLimit);
}

// ---------------- two-part split (fix C) ----------------

#[tokio::test]
async fn part_one_must_be_the_configured_bps() {
    let chain = Arc::new(honest_chain());
    let s = settler(confirmed());
    let v = vault_with(chain, s.clone(), cfg()); // first_part_bps = 1000
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    // total 80000, first part must be 8000; 4000 is wrong.
    let mut p = proposal(4000, 1);
    p.part = 1;
    p.total_parts = 2;
    let r = v.verify_and_settle_bytes(&enc(&p)).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
}

#[tokio::test]
async fn part_two_requires_a_recorded_part_one() {
    let chain = Arc::new(honest_chain());
    let s = settler(confirmed());
    let v = vault_with(chain, s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    // part 2 with no prior part 1 in the ledger.
    let mut p = proposal(72000, 2);
    p.part = 2;
    p.total_parts = 2;
    let r = v.verify_and_settle_bytes(&enc(&p)).await;
    assert_rejected(&r, &s, R::PartSplitInvalid);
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
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> { self.0.code_len(a).await }
    async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> { self.0.erc20_decimals(t).await }
    async fn erc20_balance(&self, t: Address, o: Address) -> Result<U256, ChainError> { self.0.erc20_balance(t, o).await }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> { self.0.eth_balance(a).await }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> { self.0.nonce(a).await }
    fn describe(&self) -> String { "slow".into() }
}

#[tokio::test]
async fn rpc_timeout_fails_closed() {
    let c = janus_vault::config::JanusConfig::from_toml_str("rpc_timeout_ms = 50").unwrap();
    let s = settler(confirmed());
    let v = vault_with(Arc::new(SlowChain(honest_chain())), s.clone(), c);
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(50_000, 1))).await;
    assert_rejected(&r, &s, R::OnchainRpcUnavailable);
}

#[tokio::test]
async fn rpc_on_wrong_chain_rejected() {
    let mut c = honest_chain();
    c.chain_id = 42_161; // JANUS's own RPC is on mainnet, while IMPER/JANA claim Sepolia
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
async fn ghost_balance_rejected() {
    let mut c = honest_chain();
    c.token_balances.insert((USDC, PAYER), U256::from(10_000u64));
    let mut p = proposal(50_000, 1);
    p.reported = honest_report(); // IMPER claims 5 USDC; chain has 0.01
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
    use janus_vault::config::JanusConfig as C;
    assert!(C::from_toml_str("allowed_chain_ids = [42161]").is_err());
    assert!(C::from_toml_str("allowed_chain_ids = [1]").is_err());
    assert!(C::from_toml_str("usdc_allowlist = [\"0x00\"]").is_err(), "USDC is not configurable");
    assert!(C::from_toml_str("first_part_bps = 10000").is_err());
    let b = C::from_toml_str(include_str!("../config/janus.toml")).unwrap();
    assert!(!b.settlement_enabled && !b.allow_mainnet);
}

#[test]
fn signer_errors_and_debug_never_contain_key() {
    use janus_vault::settlement::AlloySettler;
    let chain: Arc<dyn ChainReader> = Arc::new(honest_chain());
    let secret = "not-a-key-SECRET-VALUE-123";
    unsafe {
        std::env::set_var("TEST_RPC_URL_X", "http://127.0.0.1:1");
        std::env::set_var("TEST_SIGNER_KEY_X", secret);
    }
    let e = AlloySettler::from_env("TEST_RPC_URL_X", "TEST_SIGNER_KEY_X", Duration::from_secs(1), Duration::from_secs(1), chain.clone()).unwrap_err();
    assert!(!e.contains(secret));
    // Ephemeral key generated at test time (no key literal anywhere in the repo); discarded after the test.
    let k = format!("0x{}", alloy::hex::encode(alloy::primitives::keccak256(format!("{:?}{}", std::time::SystemTime::now(), std::process::id()))));
    unsafe { std::env::set_var("TEST_SIGNER_KEY_Y", &k) };
    let s = AlloySettler::from_env("TEST_RPC_URL_X", "TEST_SIGNER_KEY_Y", Duration::from_secs(1), Duration::from_secs(1), chain).unwrap();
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
