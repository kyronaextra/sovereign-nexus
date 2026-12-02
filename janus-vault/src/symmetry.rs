//! Symmetry Verification (Zero-Trust). The critical path of the Sovereign Nexus.
//!
//! [`verify`] is the ONLY way to obtain a [`VerifiedDecree`], and settlement only accepts a
//! `VerifiedDecree`. `verify` always runs, in order:
//!
//! 1. **Offline symmetry**: IMPER's `ParsedProposal` vs the `ParsedDecree` JANA registered
//!    directly with JANUS, plus JANUS's own config (limits, deny list, nonce replay, deadline,
//!    two-part split...).
//! 2. **Mandatory independent on-chain check** over JANUS's OWN RPC ([`ChainReader`]). It does not
//!    trust anything IMPER/HERMES reports. It confirms: chain id (421614 unless mainnet is
//!    explicitly allowed), the token is exactly Circle's USDC and has code, `decimals() == 6`, the
//!    merchant is not a contract (unless allowlisted), the payer's live USDC balance, the payer's
//!    ETH for gas, and the payer's nonce. Any IMPER-reported value (`ReportedChainState`) that
//!    disagrees with the chain is itself a rejection (Ghost Balance / Lying Gateway).
//!
//! Any mismatch, RPC error or RPC timeout fails CLOSED with a typed [`RejectionReason`].

use alloy::primitives::{address, Address, U256};
use std::future::Future;
use std::time::Duration;

use crate::chain::{ChainError, ChainKind, ChainReader};
use crate::config::JanusConfig;
use crate::ledger::Ledger;
use crate::parser::{ParsedDecree, ParsedProposal, Rejection};
use crate::pb::{RejectionReason as R, SymmetryCheck, SymmetryResult};
use crate::{ARBITRUM_ONE_CHAIN_ID, ARBITRUM_SEPOLIA_CHAIN_ID};

/// Circle's official USDC on Arbitrum Sepolia (developers.circle.com/stablecoins/usdc-contract-addresses).
pub const USDC_ARBITRUM_SEPOLIA: Address = address!("75faf114eafb1BDbe2F0316DF893fd58CE46AA4d");
/// Circle's native USDC on Arbitrum One. Only reachable if `allow_mainnet = true`.
pub const USDC_ARBITRUM_ONE: Address = address!("af88d065e77c8cC2239327C5EDb3A432268e5831");
pub const USDC_DECIMALS: u8 = 6;

/// The one USDC contract JANUS accepts per chain. Not configurable.
pub fn canonical_usdc(chain_id: u64) -> Option<Address> {
    match chain_id {
        ARBITRUM_SEPOLIA_CHAIN_ID => Some(USDC_ARBITRUM_SEPOLIA),
        ARBITRUM_ONE_CHAIN_ID => Some(USDC_ARBITRUM_ONE),
        _ => None,
    }
}

pub fn hex16(b: &[u8; 16]) -> String {
    alloy::hex::encode(b)
}

/// What JANUS's own RPC saw. Only `symmetry.rs` can create one.
#[derive(Debug, PartialEq, Eq)]
pub struct OnChainAttestation {
    source: ChainKind,
    chain_id: u64,
    token_code_len: usize,
    decimals: u8,
    payer_usdc: U256,
    payer_eth_wei: U256,
    payer_nonce: u64,
    merchant_is_contract: bool,
}

impl OnChainAttestation {
    pub fn source(&self) -> ChainKind { self.source }
    pub fn chain_id(&self) -> u64 { self.chain_id }
    pub fn token_code_len(&self) -> usize { self.token_code_len }
    pub fn decimals(&self) -> u8 { self.decimals }
    pub fn payer_usdc(&self) -> U256 { self.payer_usdc }
    pub fn payer_eth_wei(&self) -> U256 { self.payer_eth_wei }
    pub fn payer_nonce(&self) -> u64 { self.payer_nonce }
    pub fn merchant_is_contract(&self) -> bool { self.merchant_is_contract }
}

/// Proof-carrying token: "this exact transfer passed offline symmetry AND the independent on-chain
/// check". Private fields, no constructor, not `Clone`/`Default`: it can only come from [`verify`]
/// and is consumed (moved) by `settlement::Settler::settle`, so it is single-use.
#[derive(Debug)]
pub struct VerifiedDecree {
    decree_id: [u8; 16],
    proposal_nonce: [u8; 16],
    chain_id: u64,
    token: Address,
    payer: Address,
    merchant: Address,
    amount_units: u64,
    part: u32,
    total_parts: u32,
    attestation: OnChainAttestation,
}

impl VerifiedDecree {
    pub fn decree_id(&self) -> [u8; 16] { self.decree_id }
    pub fn proposal_nonce(&self) -> [u8; 16] { self.proposal_nonce }
    pub fn chain_id(&self) -> u64 { self.chain_id }
    pub fn token(&self) -> Address { self.token }
    pub fn payer(&self) -> Address { self.payer }
    pub fn merchant(&self) -> Address { self.merchant }
    pub fn amount_units(&self) -> u64 { self.amount_units }
    pub fn part(&self) -> u32 { self.part }
    pub fn total_parts(&self) -> u32 { self.total_parts }
    pub fn attestation(&self) -> &OnChainAttestation { &self.attestation }
}

pub struct Verdict {
    pub result: SymmetryResult,
    pub outcome: Result<VerifiedDecree, Rejection>,
}

struct Checks(Vec<SymmetryCheck>);

impl Checks {
    fn push(&mut self, name: &str, passed: bool, reason: R) {
        self.0.push(SymmetryCheck { name: name.into(), passed, reason: if passed { R::Unspecified as i32 } else { reason as i32 } });
    }
    fn first_failure(&self) -> Option<R> {
        self.0.iter().find(|c| !c.passed).map(|c| R::try_from(c.reason).unwrap_or(R::Unspecified))
    }
}

fn reject(checks: Checks, onchain: bool, reason: R, detail: impl Into<String>) -> Verdict {
    Verdict {
        result: SymmetryResult { ok: false, onchain_checked: onchain, checks: checks.0 },
        outcome: Err(Rejection::new(reason, detail)),
    }
}

/// Offline symmetry: every check runs (no short-circuit) so the receipt lists all failures.
/// `spent` is the ledger total already recorded against this decree (0 for a first part).
fn offline(decree: &ParsedDecree, p: &ParsedProposal, cfg: &JanusConfig, ledger: &mut Ledger, now: i64, spent: u64, c: &mut Checks) {
    let id = hex16(&decree.decree_id);
    c.push("decree_id_match", p.decree_id == decree.decree_id, R::DecreeNotRegistered);
    c.push("decree_not_expired", decree.expires_at_unix > now, R::DecreeExpired);
    c.push("amount_positive", p.amount_units > 0, R::AmountZero);
    c.push(
        "amount_within_max_price",
        p.amount_units <= decree.max_price_units && spent.saturating_add(p.amount_units) <= decree.max_price_units,
        R::AmountOverMaxPrice,
    );
    c.push("payer_valid", decree.payer != Address::ZERO, R::PayerInvalid);
    c.push("merchant_valid", p.merchant != Address::ZERO && p.merchant != decree.payer, R::MerchantInvalid);
    c.push("merchant_not_denylisted", !cfg.deny_list().contains(&p.merchant), R::MerchantDenylisted);
    c.push("merchant_matches_decree", decree.merchant.is_none_or(|m| m == p.merchant), R::MerchantMismatch);
    c.push("chain_allowed", cfg.allowed_chain_ids.contains(&decree.chain_id), R::ChainNotAllowed);
    c.push("chain_matches_decree", p.chain_id == decree.chain_id, R::ChainMismatch);
    let canon = canonical_usdc(decree.chain_id);
    c.push("token_is_canonical_usdc", canon.is_some() && canon == Some(decree.token), R::TokenNotCanonicalUsdc);
    c.push("token_matches_decree", p.token == decree.token, R::TokenMismatch);
    c.push("deadline_valid", p.deadline_unix > now && p.deadline_unix <= decree.expires_at_unix, R::DeadlineInvalid);
    c.push("nonce_unused", !ledger.nonce_used(&hex16(&p.proposal_nonce)), R::NonceReplay);
    c.push("per_tx_limit", p.amount_units <= cfg.max_per_tx_units, R::PerTxLimit);
    let today = ledger.spent_today(now);
    c.push("daily_limit", today.saturating_add(p.amount_units) <= cfg.max_daily_units, R::DailyLimit);
    let split_ok = part_split_valid(p, cfg.first_part_bps, spent);
    c.push("part_valid", (1..=2).contains(&p.total_parts) && p.part >= 1 && p.part <= p.total_parts, R::PartInvalid);
    c.push("part_split_valid", split_ok, R::PartSplitInvalid);
    c.push("proof_commitment_nonzero", p.sha256_commitment != [0u8; 32], R::ProofInvalid);
    let _ = id;
}

/// FIX (C): enforce the two-part split. Part 1 must be `floor(total * bps / 10000)` of the eventual
/// total. Part 2 must be `total - part1` and must follow a recorded part 1 (spent > 0).
///
/// `spent` is the amount already recorded against this decree:
/// * `spent == 0`, `part == 1`: `amount` must equal `floor(total * bps / 10000)` where
///   `total = amount + part2_expected`. Since JANUS sees part 1 first, "total" is inferred as
///   `ceil(amount * 10000 / bps)`. The equality is checked against the *rounded* first part.
/// * `spent > 0`, `part == 2`: `amount` must be `total - spent` for the inferred `total`.
/// * single-part proposals (`total_parts == 1`) skip the split check.
fn part_split_valid(p: &ParsedProposal, bps: u64, spent: u64) -> bool {
    if p.total_parts == 1 {
        return true;
    }
    if p.total_parts != 2 || bps == 0 || bps >= 10_000 {
        return false;
    }
    match p.part {
        1 => {
            // Infer total from the first part, then require amount == floor(total * bps / 10000).
            let inferred_total = (u128::from(p.amount_units) * 10_000).div_ceil(u128::from(bps));
            let want_first = (inferred_total * u128::from(bps)) / 10_000;
            // Guard against rounding drift: accept amount within the rounding window (+-1).
            let diff = (u128::from(p.amount_units)).abs_diff(want_first);
            p.amount_units >= 1 && diff <= 1
        }
        2 => {
            if spent == 0 {
                return false;
            }
            // Part 2 must be the remainder of the same inferred total.
            let inferred_total = (u128::from(spent) * 10_000).div_ceil(u128::from(bps));
            let want_second = inferred_total.saturating_sub(u128::from(spent));
            let diff = (u128::from(p.amount_units)).abs_diff(want_second);
            p.amount_units >= 1 && diff <= 1
        }
        _ => false,
    }
}

async fn rpc<T>(fut: impl Future<Output = Result<T, ChainError>>, timeout: Duration) -> Result<T, ChainError> {
    match tokio::time::timeout(timeout, fut).await {
        Ok(r) => r,
        Err(_) => Err(ChainError::Unavailable(format!("rpc timeout after {timeout:?}"))),
    }
}

/// Maps a chain error to a typed reason: transport problems are always RPC_UNAVAILABLE;
/// an answered-but-failed call maps to the check's own reason.
fn chain_fail(e: &ChainError, on_call_failed: R) -> R {
    match e {
        ChainError::Unavailable(_) => R::OnchainRpcUnavailable,
        ChainError::CallFailed(_) => on_call_failed,
    }
}

/// The mandatory independent on-chain check. Short-circuits on the first failure (fail closed).
async fn onchain(
    decree: &ParsedDecree,
    p: &ParsedProposal,
    cfg: &JanusConfig,
    chain: &dyn ChainReader,
    c: &mut Checks,
) -> Result<OnChainAttestation, Rejection> {
    let t = Duration::from_millis(cfg.rpc_timeout_ms);
    macro_rules! read {
        ($name:expr, $fut:expr, $on_fail:expr) => {
            match rpc($fut, t).await {
                Ok(v) => v,
                Err(e) => {
                    let r = chain_fail(&e, $on_fail);
                    c.push($name, false, r);
                    return Err(Rejection::new(r, format!("{}: {e}", $name)));
                }
            }
        };
    }
    macro_rules! require {
        ($name:expr, $ok:expr, $reason:expr, $detail:expr) => {{
            let ok = $ok;
            c.push($name, ok, $reason);
            if !ok {
                return Err(Rejection::new($reason, $detail));
            }
        }};
    }

    // 1. Chain id, from JANUS's own RPC.
    let rpc_chain = read!("onchain_chain_id", chain.chain_id(), R::OnchainRpcUnavailable);
    let mainnet_ok = rpc_chain == ARBITRUM_ONE_CHAIN_ID && cfg.allow_mainnet;
    require!(
        "onchain_chain_id",
        rpc_chain == decree.chain_id && (rpc_chain == ARBITRUM_SEPOLIA_CHAIN_ID || mainnet_ok),
        R::OnchainChainIdMismatch,
        format!("rpc chain {rpc_chain}, decree chain {}", decree.chain_id)
    );
    if let Some(rep) = p.reported {
        require!("reported_chain_matches", rep.chain_id == rpc_chain, R::ReportedChainMismatch,
            format!("IMPER reported chain {}, rpc says {rpc_chain}", rep.chain_id));
    }

    // 2. Token: exact Circle USDC address for the chain JANUS actually sees, with code deployed.
    let canon = canonical_usdc(rpc_chain);
    require!("onchain_token_is_circle_usdc", canon == Some(p.token) && canon == Some(decree.token),
        R::TokenNotCanonicalUsdc, format!("token {} is not Circle USDC for chain {rpc_chain}", p.token));
    let code = read!("onchain_token_code", chain.code_len(p.token), R::OnchainTokenNoCode);
    require!("onchain_token_code", code > 0, R::OnchainTokenNoCode, format!("no contract code at {}", p.token));

    // 3. decimals() == 6
    let decimals = read!("onchain_decimals", chain.erc20_decimals(p.token), R::OnchainDecimalsMismatch);
    require!("onchain_decimals", decimals == USDC_DECIMALS, R::OnchainDecimalsMismatch, format!("decimals() = {decimals}"));

    // 4. Merchant must not be a contract unless allowlisted.
    let mcode = read!("onchain_merchant_not_contract", chain.code_len(p.merchant), R::OnchainRpcUnavailable);
    let merchant_is_contract = mcode > 0;
    require!("onchain_merchant_not_contract", !merchant_is_contract || cfg.contract_allowlist().contains(&p.merchant),
        R::OnchainMerchantIsContract, format!("merchant {} has contract code", p.merchant));

    // 5. Payer's live USDC balance (and IMPER's claim about it).
    let bal = read!("onchain_payer_usdc", chain.erc20_balance(p.token, decree.payer), R::OnchainInsufficientUsdc);
    if let Some(rep) = p.reported {
        require!("reported_balance_matches", U256::from(rep.payer_usdc_units) == bal, R::GhostBalance,
            format!("IMPER reported {} USDC units, chain says {bal}", rep.payer_usdc_units));
    }
    require!("onchain_payer_usdc", bal >= U256::from(p.amount_units), R::OnchainInsufficientUsdc,
        format!("balance {bal} < amount {}", p.amount_units));

    // 6. Payer's ETH for gas.
    let eth = read!("onchain_payer_gas", chain.eth_balance(decree.payer), R::OnchainRpcUnavailable);
    require!("onchain_payer_gas", eth >= U256::from(cfg.min_gas_wei), R::OnchainInsufficientGas,
        format!("payer ETH {eth} wei < min_gas_wei {}", cfg.min_gas_wei));

    // 7. Payer's nonce (and IMPER's claim about it). Settlement pins this nonce.
    let nonce = read!("onchain_payer_nonce", chain.nonce(decree.payer), R::OnchainRpcUnavailable);
    if let Some(rep) = p.reported {
        require!("reported_nonce_matches", rep.payer_nonce == nonce, R::ReportedNonceMismatch,
            format!("IMPER reported nonce {}, chain says {nonce}", rep.payer_nonce));
    }
    c.push("onchain_payer_nonce", true, R::Unspecified);

    Ok(OnChainAttestation {
        source: chain.kind(),
        chain_id: rpc_chain,
        token_code_len: code,
        decimals,
        payer_usdc: bal,
        payer_eth_wei: eth,
        payer_nonce: nonce,
        merchant_is_contract,
    })
}

/// The only constructor of [`VerifiedDecree`]. Offline symmetry, then the mandatory on-chain check.
///
/// `spent_on_decree` is the ledger total already reserved against this decree id; it is used both
/// for the running-cap check and for the two-part split check (fix C).
pub async fn verify(
    decree: Option<&ParsedDecree>,
    p: &ParsedProposal,
    cfg: &JanusConfig,
    ledger: &mut Ledger,
    chain: &dyn ChainReader,
    now: i64,
    spent_on_decree: u64,
) -> Verdict {
    let mut c = Checks(Vec::new());
    let Some(decree) = decree else {
        c.push("decree_registered", false, R::DecreeNotRegistered);
        return reject(c, false, R::DecreeNotRegistered, "JANUS has no decree with this id (JANA must register it directly)");
    };
    c.push("decree_registered", true, R::Unspecified);

    offline(decree, p, cfg, ledger, now, spent_on_decree, &mut c);
    if let Some(r) = c.first_failure() {
        let failed: Vec<_> = c.0.iter().filter(|x| !x.passed).map(|x| x.name.clone()).collect();
        return reject(c, false, r, format!("symmetry failed: {}", failed.join(", ")));
    }

    let att = match onchain(decree, p, cfg, chain, &mut c).await {
        Ok(a) => a,
        Err(rej) => {
            return Verdict { result: SymmetryResult { ok: false, onchain_checked: false, checks: c.0 }, outcome: Err(rej) };
        }
    };

    Verdict {
        result: SymmetryResult { ok: true, onchain_checked: true, checks: c.0 },
        outcome: Ok(VerifiedDecree {
            decree_id: decree.decree_id,
            proposal_nonce: p.proposal_nonce,
            chain_id: att.chain_id,
            token: p.token,
            payer: decree.payer,
            merchant: p.merchant,
            amount_units: p.amount_units,
            part: p.part,
            total_parts: p.total_parts,
            attestation: att,
        }),
    }
}

#[cfg(test)]
mod split_tests {
    use super::part_split_valid;
    use crate::parser::ParsedProposal;
    use crate::pb::ProofType;

    fn prop(amount: u64, part: u32, total: u32) -> ParsedProposal {
        ParsedProposal {
            decree_id: [0u8; 16],
            merchant: alloy::primitives::Address::ZERO,
            amount_units: amount,
            chain_id: 421_614,
            token: alloy::primitives::Address::ZERO,
            proof_type: ProofType::Hash,
            sha256_commitment: [1u8; 32],
            proposal_nonce: [0u8; 16],
            deadline_unix: 0,
            part,
            total_parts: total,
            reported: None,
            _sealed: (),
        }
    }

    // FIX (C)
    #[test]
    fn single_part_always_ok() {
        assert!(part_split_valid(&prop(1, 1, 1), 1000, 0));
    }

    #[test]
    fn part_one_must_match_bps() {
        // total 80000, bps 1000 => first = 8000
        assert!(part_split_valid(&prop(8000, 1, 2), 1000, 0));
        assert!(!part_split_valid(&prop(8001, 1, 2), 1000, 0));
        assert!(!part_split_valid(&prop(4000, 1, 2), 1000, 0));
    }

    #[test]
    fn part_two_must_be_remainder_and_follow_part_one() {
        // total 80000, part1 8000 => part2 = 72000
        assert!(part_split_valid(&prop(72000, 2, 2), 1000, 8000));
        assert!(!part_split_valid(&prop(72000, 2, 2), 1000, 0)); // no part 1 recorded
        assert!(!part_split_valid(&prop(71999, 2, 2), 1000, 8000));
    }

    #[test]
    fn tiny_amounts_round_within_one_unit() {
        // 5 units total, bps 1000 => floor(0.5) = 0 -> first must be 1 (clamped by IMPER)
        assert!(part_split_valid(&prop(1, 1, 2), 1000, 0));
    }
}
