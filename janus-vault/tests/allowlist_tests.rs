//! Token allowlist: Circle USDC, x402JANA, and official WETH are accepted by default on Arbitrum Sepolia; unknown
//! tokens are rejected with the typed `TOKEN_NOT_ALLOWLISTED`; every other check still applies to an
//! allowlisted token (on-chain code, decimals, balance). Mocked RPC; settlement is a mock.
mod common;
use alloy::primitives::{address, Address, U256};
use common::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use janus_vault::chain::MockChain;
use janus_vault::config::JanusConfig;
use janus_vault::pb::{Receipt, RejectionReason as R, SettlementProposal, SettlementStatus as S, W4RomanDecree};

/// The x402JANA test token deployed on Arbitrum Sepolia (testnet only).
const X402: Address = address!("4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc");
const WETH: Address = address!("980B62Da83eFf3D4576C647993b0c1D7faf17c73");
/// Unofficial Sepolia "WETH" look-alike (not the official Arbitrum/Uniswap contract).
const WETH_LOOKALIKE: Address = address!("1bdc540dEB9Ed1fA29964DeEcCc524A8f5e2198e");
const UNKNOWN: Address = address!("9999999999999999999999999999999999999999");

const BASE: &str = "max_per_tx_units = 200000\nmax_daily_units = 300000\nrequire_two_part = false\n";
const USDC_ENTRY: &str = "[[allowed_tokens]]\nchain_id = 421614\naddress = \"0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d\"\nsymbol = \"USDC\"\ndecimals = 6\n";
const X402_ENTRY: &str =
    "[[allowed_tokens]]\nchain_id = 421614\naddress = \"0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc\"\nsymbol = \"x402JANA\"\ndecimals = 6\n";

fn cfg_with(entries: &[&str]) -> JanusConfig {
    JanusConfig::from_toml_str(&format!("{BASE}{}", entries.join("\n"))).unwrap()
}

fn decree_for(token: Address) -> W4RomanDecree {
    W4RomanDecree { token_address: token.to_vec(), ..decree() }
}

fn proposal_for(token: Address, amount: u64, nonce: u8) -> SettlementProposal {
    SettlementProposal { token_address: token.to_vec(), ..proposal(amount, nonce) }
}

fn chain_with_x402() -> MockChain {
    let mut m = honest_chain();
    m.code_len.insert(X402, 7088);
    m.decimals.insert(X402, 6);
    m.token_balances.insert((X402, PAYER), U256::from(5_000_000u64));
    m
}

fn chain_with_weth() -> MockChain {
    let mut m = honest_chain();
    m.code_len.insert(WETH, 2147);
    m.decimals.insert(WETH, 18);
    // 2 ETH in wei — enough for the 1 ETH default per-tx cap, exact and untrimmed.
    m.token_balances.insert((WETH, PAYER), U256::from(2_000_000_000_000_000_000u64));
    m
}

struct Out {
    registered: janus_vault::pb::RegisterDecreeResponse,
    receipt: Option<Receipt>,
    settler: Arc<MockSettler>,
}

/// Register a decree for `decree_token`, then (if accepted) verify a proposal for `proposal_token`.
async fn run_amount(chain: MockChain, c: JanusConfig, decree_token: Address, proposal_token: Address, amount: u64, max_price: u64) -> Out {
    let s = settler(confirmed());
    let v = vault_with(Arc::new(chain), s.clone(), c);
    let mut d = decree_for(decree_token);
    d.max_price_units = max_price;
    let registered = v.register_decree_bytes(&enc(&d)).await;
    let receipt = if registered.accepted { Some(v.verify_and_settle_bytes(&enc(&proposal_for(proposal_token, amount, 1))).await) } else { None };
    Out { registered, receipt, settler: s }
}

async fn run(chain: MockChain, c: JanusConfig, decree_token: Address, proposal_token: Address) -> Out {
    run_amount(chain, c, decree_token, proposal_token, 50_000, 100_000).await
}

fn assert_rejected(o: &Out, want: R) {
    let r = o.receipt.as_ref().expect("decree must have registered");
    assert_eq!(R::try_from(r.reason).unwrap(), want, "message: {}", r.message);
    assert_eq!(r.status, S::Rejected as i32);
    assert_eq!(o.settler.calls.load(Ordering::SeqCst), 0, "settler must not be reached");
    assert!(r.tx_hash.is_empty());
}

fn assert_confirmed(o: &Out) {
    let r = o.receipt.as_ref().expect("decree must have registered");
    assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);
    assert!(r.symmetry.clone().unwrap().onchain_checked);
    assert_eq!(o.settler.calls.load(Ordering::SeqCst), 1);
}

// ---------------- default: USDC + x402JANA (testnet) ----------------

#[tokio::test]
async fn default_allowlist_is_circle_usdc_x402jana_and_weth_on_sepolia() {
    let c = JanusConfig::default();
    assert!(c.allowed_token(421_614, USDC).is_some());
    assert!(c.allowed_token(421_614, X402).is_some());
    let w = c.allowed_token(421_614, WETH).expect("official Sepolia WETH is default");
    assert_eq!((w.decimals, w.eip3009), (18, false));
    assert!(c.allowed_token(42_161, janus_vault::symmetry::USDC_ARBITRUM_ONE).is_some(), "inert while allow_mainnet is off");
    assert!(c.allowed_token(42_161, janus_vault::symmetry::WETH_ARBITRUM_ONE).is_some(), "inert mainnet WETH stays");
    assert!(c.allowed_token(42_161, USDC).is_none(), "Sepolia USDC is not a mainnet token");
    assert!(c.allowed_token(42_161, X402).is_none(), "no mainnet x402JANA entry");
    assert!(c.allowed_token(421_614, WETH_LOOKALIKE).is_none(), "unofficial WETH is not allowlisted");
}

#[tokio::test]
async fn default_config_still_pays_usdc() {
    assert_confirmed(&run(honest_chain(), cfg(), USDC, USDC).await);
}

#[tokio::test]
async fn default_config_accepts_x402jana_and_the_token_star_is_filled() {
    let o = run(chain_with_x402(), cfg(), X402, X402).await;
    assert!(o.registered.accepted, "{}", o.registered.message);
    assert_confirmed(&o);
    let r = o.receipt.as_ref().unwrap();
    let stars = janus_vault::lumina::Trace::from_receipt(r).stars_line();
    assert!(stars.contains("₿★"), "token allowlist check must pass: {stars}");
    assert!(!stars.contains("₿☆"), "no failed token check: {stars}");
}

#[tokio::test]
async fn unlisted_lookalike_is_still_rejected() {
    // An address that is not on the allowlist is refused at registration, even on the default list.
    let o = run(chain_with_x402(), cfg(), UNKNOWN, UNKNOWN).await;
    assert!(!o.registered.accepted);
    assert_eq!(o.registered.reason, R::TokenNotAllowlisted as i32);
    assert!(o.receipt.is_none());
    assert_eq!(o.settler.calls.load(Ordering::SeqCst), 0);
}

// ---------------- x402JANA is also accepted when listed explicitly ----------------

#[tokio::test]
async fn x402jana_pays_when_added_by_config() {
    let o = run(chain_with_x402(), cfg_with(&[USDC_ENTRY, X402_ENTRY]), X402, X402).await;
    assert!(o.registered.accepted, "{}", o.registered.message);
    assert_confirmed(&o);
}

#[tokio::test]
async fn adding_x402jana_does_not_loosen_anything_else() {
    let c = cfg_with(&[USDC_ENTRY, X402_ENTRY]);
    // an unknown token is still rejected with the typed error
    let o = run(chain_with_x402(), c.clone(), UNKNOWN, UNKNOWN).await;
    assert!(!o.registered.accepted);
    assert_eq!(o.registered.reason, R::TokenNotAllowlisted as i32);
    // and USDC keeps working next to it
    assert_confirmed(&run(chain_with_x402(), c, USDC, USDC).await);
}

#[tokio::test]
async fn setting_allowed_tokens_replaces_the_default_so_usdc_must_be_listed_again() {
    let only_x402 = cfg_with(&[X402_ENTRY]);
    let o = run(chain_with_x402(), only_x402, USDC, USDC).await;
    assert!(!o.registered.accepted);
    assert_eq!(o.registered.reason, R::TokenNotAllowlisted as i32);
}

#[tokio::test]
async fn token_is_bound_to_its_chain_id() {
    // x402JANA is listed for 421614 only. The same address on another chain id is not on the list.
    let c = cfg_with(&[USDC_ENTRY, X402_ENTRY]);
    assert!(c.allowed_token(421_614, X402).is_some());
    assert!(c.allowed_token(42_161, X402).is_none());
    assert!(c.allowed_token(1, X402).is_none());
}

#[tokio::test]
async fn decree_and_proposal_must_name_the_same_token() {
    // Decree approved for USDC; proposal tries to spend x402JANA instead.
    let o = run(chain_with_x402(), cfg_with(&[USDC_ENTRY, X402_ENTRY]), USDC, X402).await;
    assert_rejected(&o, R::TokenMismatch);
}

// ---------------- the on-chain checks still apply to an allowlisted token ----------------

#[tokio::test]
async fn allowlisted_token_without_code_is_rejected() {
    let mut m = chain_with_x402();
    m.code_len.remove(&X402);
    assert_rejected(&run(m, cfg_with(&[USDC_ENTRY, X402_ENTRY]), X402, X402).await, R::OnchainTokenNoCode);
}

#[tokio::test]
async fn allowlisted_token_with_wrong_decimals_is_rejected() {
    let mut m = chain_with_x402();
    m.decimals.insert(X402, 18);
    assert_rejected(&run(m, cfg_with(&[USDC_ENTRY, X402_ENTRY]), X402, X402).await, R::OnchainDecimalsMismatch);
}

#[tokio::test]
async fn balance_is_the_balance_of_the_proposals_token_not_usdc() {
    // The payer holds plenty of USDC but only 49,999 x402JANA units: 50,000 must be refused.
    let mut m = chain_with_x402();
    m.token_balances.insert((X402, PAYER), U256::from(49_999u64));
    assert_rejected(&run(m, cfg_with(&[USDC_ENTRY, X402_ENTRY]), X402, X402).await, R::OnchainInsufficientToken);
}

#[tokio::test]
async fn imper_report_is_checked_against_the_proposals_token_balance() {
    let c = cfg_with(&[USDC_ENTRY, X402_ENTRY]);
    let s = settler(confirmed());
    let v = vault_with(Arc::new(chain_with_x402()), s.clone(), c);
    assert!(v.register_decree_bytes(&enc(&decree_for(X402))).await.accepted);
    let mut p = proposal_for(X402, 50_000, 1);
    // honest chain says 5_000_000; IMPER claims something else
    p.reported = Some(janus_vault::pb::ReportedChainState { chain_id: 421_614, payer_token_units: 9_000_000, payer_nonce: 7 });
    let r = v.verify_and_settle_bytes(&enc(&p)).await;
    assert_eq!(R::try_from(r.reason).unwrap(), R::GhostBalance, "{}", r.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 0);
}

// ---------------- official 18-dec WETH (exact wei, no trim to 6) ----------------

#[tokio::test]
async fn default_config_accepts_weth_exact_wei_and_one_eth_and_the_token_star_is_filled() {
    let c = cfg();
    // 1 wei: must not be trimmed to zero.
    let o = run_amount(chain_with_weth(), c.clone(), WETH, WETH, 1, 1_000_000_000_000_000_000).await;
    assert!(o.registered.accepted, "{}", o.registered.message);
    assert_confirmed(&o);
    let stars = janus_vault::lumina::Trace::from_receipt(o.receipt.as_ref().unwrap()).stars_line();
    assert!(stars.contains("₿★"), "token allowlist check must pass: {stars}");
    assert!(!stars.contains("₿☆"), "no failed token check: {stars}");

    // 1 ETH in wei (1e18) — exact, untrimmed; sits on the default per-tx cap.
    let one = 1_000_000_000_000_000_000u64;
    let o = run_amount(chain_with_weth(), c.clone(), WETH, WETH, one, one).await;
    assert!(o.registered.accepted, "{}", o.registered.message);
    assert_confirmed(&o);

    // 1 wei over the 1 ETH per-tx cap is refused.
    let o = run_amount(chain_with_weth(), c, WETH, WETH, one + 1, one + 1).await;
    assert_rejected(&o, R::PerTxLimit);
}

#[tokio::test]
async fn unofficial_weth_lookalike_is_rejected() {
    let mut m = chain_with_weth();
    m.code_len.insert(WETH_LOOKALIKE, 1000);
    m.decimals.insert(WETH_LOOKALIKE, 18);
    m.token_balances.insert((WETH_LOOKALIKE, PAYER), U256::from(1_000_000_000_000_000_000u64));
    let o = run_amount(m, cfg(), WETH_LOOKALIKE, WETH_LOOKALIKE, 1, 1).await;
    assert!(!o.registered.accepted);
    assert_eq!(o.registered.reason, R::TokenNotAllowlisted as i32);
    assert!(o.receipt.is_none());
}

#[tokio::test]
async fn six_decimal_tokens_are_unchanged_next_to_weth() {
    assert_confirmed(&run(chain_with_weth(), cfg(), USDC, USDC).await);
    assert_confirmed(&run(chain_with_x402(), cfg(), X402, X402).await);
}

#[tokio::test]
async fn weth_wrong_on_chain_decimals_is_rejected() {
    let mut m = chain_with_weth();
    m.decimals.insert(WETH, 6);
    let o = run_amount(m, cfg(), WETH, WETH, 1, 1).await;
    assert_rejected(&o, R::OnchainDecimalsMismatch);
}
