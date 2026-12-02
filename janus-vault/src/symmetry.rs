//! Symmetry Verification (Zero-Trust). The critical path of the Sovereign Nexus.
//!
//! [`verify`] is the ONLY way to obtain a [`VerifiedDecree`], and settlement only accepts a
//! `VerifiedDecree`. `verify` always runs, in order:
//!
//! 1. **Offline symmetry**: IMPER's `ParsedProposal` vs the `ParsedDecree` JANA registered
//!    directly with JANUS, plus JANUS's own config (limits, deny list, nonce replay, deadline,
//!    two-part split...).
//! 2. **Mandatory independent on-chain check** over JANUS's OWN RPC(s) ([`ChainReader`]; possibly a
//!    [`crate::chain::QuorumChainReader`]). It does not trust anything IMPER/HERMES reports. It
//!    confirms: chain id (421614 unless mainnet is explicitly allowed), the token is on JANUS's
//!    own token allowlist (Circle USDC, x402JANA, and official WETH on Arbitrum Sepolia by default) and has code, `decimals()` equals the
//!    allowlist entry (6 or 18; exact integer base units, never trimmed), the merchant is not a contract (unless allowlisted), the payer's live
//!    balance of that token, the payer's ETH for gas, and the payer's nonce.
//!    Any IMPER-reported value (`ReportedChainState`) that disagrees with the chain is itself a
//!    rejection (Ghost Balance / Lying Gateway).
//!
//! Any mismatch, RPC error or RPC timeout fails CLOSED with a typed [`RejectionReason`].

use alloy::primitives::{address, Address, U256};
use std::future::Future;
use std::time::Duration;

use crate::chain::{ChainError, ChainKind, ChainReader};
use crate::config::JanusConfig;
use crate::ledger::{LedgerView, PartStatus};
use crate::parser::{ParsedDecree, ParsedProposal, Rejection};
use crate::pb::{RejectionReason as R, SymmetryCheck, SymmetryResult};
use crate::{ARBITRUM_ONE_CHAIN_ID, ARBITRUM_SEPOLIA_CHAIN_ID};

/// Circle's official USDC on Arbitrum Sepolia (developers.circle.com/stablecoins/usdc-contract-addresses).
/// Part of the DEFAULT token allowlist (`config::default_allowed_tokens`); not special-cased anywhere else.
pub const USDC_ARBITRUM_SEPOLIA: Address = address!("75faf114eafb1BDbe2F0316DF893fd58CE46AA4d");
/// Circle's native USDC on Arbitrum One. Only reachable if `allow_mainnet = true`.
pub const USDC_ARBITRUM_ONE: Address = address!("af88d065e77c8cC2239327C5EDb3A432268e5831");
/// x402JANA test token on Arbitrum Sepolia (testnet only). Part of the default allowlist. No mainnet entry.
pub const X402JANA_ARBITRUM_SEPOLIA: Address = address!("4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc");
/// Official Arbitrum Sepolia WETH (Arbitrum docs / Uniswap). 18 decimals, no EIP-3009.
/// On-chain verified 2026-12-02 (America/Los_Angeles): name/symbol "WETH", decimals 18, code 2147 bytes.
pub const WETH_ARBITRUM_SEPOLIA: Address = address!("980B62Da83eFf3D4576C647993b0c1D7faf17c73");
/// Canonical Arbitrum One WETH. Inert unless `allow_mainnet` is on (same pattern as USDC One).
pub const WETH_ARBITRUM_ONE: Address = address!("82aF49447D8a07e3bd95BD0d56f35241523fBab1");
pub const USDC_DECIMALS: u8 = 6;
/// WETH / native wrapped ETH decimals (wei). The real path keeps this exact; it never trims to 6.
pub const WETH_DECIMALS: u8 = 18;
/// Default WETH per-tx cap: 1 ETH in wei. Fits `i64` (ledger) and `u64` (wire).
pub const WETH_MAX_PER_TX_UNITS: u64 = 1_000_000_000_000_000_000;
/// Default WETH daily cap: 5 ETH in wei. Fits `i64` (~9.22 ETH max).
pub const WETH_MAX_DAILY_UNITS: u64 = 5_000_000_000_000_000_000;
/// Circle USDC's EIP-712 domain (on-chain `name()` / `version()`): name "USD Coin", version "2".
pub const USDC_EIP712_NAME: &str = "USD Coin";
pub const USDC_EIP712_VERSION: &str = "2";
/// x402JANA's EIP-712 domain (on-chain `eip712Domain()`): name "x402JANA", version "1".
pub const X402JANA_EIP712_NAME: &str = "x402JANA";
pub const X402JANA_EIP712_VERSION: &str = "1";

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
    token_symbol: String,
    payer_token_balance: U256,
    payer_eth_wei: U256,
    payer_nonce: u64,
    merchant_is_contract: bool,
}

impl OnChainAttestation {
    pub fn source(&self) -> ChainKind {
        self.source
    }
    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }
    pub fn token_code_len(&self) -> usize {
        self.token_code_len
    }
    pub fn decimals(&self) -> u8 {
        self.decimals
    }
    /// Symbol of the allowlisted token JANUS matched (from its own config, never from the wire).
    pub fn token_symbol(&self) -> &str {
        &self.token_symbol
    }
    /// The payer's live balance of the token, read by JANUS's own RPC.
    pub fn payer_token_balance(&self) -> U256 {
        self.payer_token_balance
    }
    pub fn payer_eth_wei(&self) -> U256 {
        self.payer_eth_wei
    }
    pub fn payer_nonce(&self) -> u64 {
        self.payer_nonce
    }
    pub fn merchant_is_contract(&self) -> bool {
        self.merchant_is_contract
    }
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
    deadline_unix: i64,
    attestation: OnChainAttestation,
}

impl VerifiedDecree {
    pub fn decree_id(&self) -> [u8; 16] {
        self.decree_id
    }
    pub fn proposal_nonce(&self) -> [u8; 16] {
        self.proposal_nonce
    }
    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }
    pub fn token(&self) -> Address {
        self.token
    }
    pub fn token_symbol(&self) -> &str {
        self.attestation.token_symbol()
    }
    pub fn payer(&self) -> Address {
        self.payer
    }
    pub fn merchant(&self) -> Address {
        self.merchant
    }
    pub fn amount_units(&self) -> u64 {
        self.amount_units
    }
    pub fn part(&self) -> u32 {
        self.part
    }
    pub fn total_parts(&self) -> u32 {
        self.total_parts
    }
    pub fn deadline_unix(&self) -> i64 {
        self.deadline_unix
    }
    pub fn attestation(&self) -> &OnChainAttestation {
        &self.attestation
    }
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
    Verdict { result: SymmetryResult { ok: false, onchain_checked: onchain, checks: checks.0 }, outcome: Err(Rejection::new(reason, detail)) }
}

/// Offline symmetry: every check runs (no short-circuit) so the receipt lists all failures.
/// `view` is one consistent read of the durable ledger for this decree and nonce.
fn offline(decree: &ParsedDecree, p: &ParsedProposal, cfg: &JanusConfig, view: &LedgerView, now: i64, c: &mut Checks) {
    let spent = view.spent_on_decree;
    c.push("decree_id_match", p.decree_id == decree.decree_id, R::DecreeNotRegistered);
    c.push("decree_not_expired", decree.expires_at_unix > now, R::DecreeExpired);
    c.push("amount_positive", p.amount_units > 0, R::AmountZero);
    c.push(
        "amount_within_max_price",
        p.amount_units <= decree.max_price_units
            && p.total_amount_units <= decree.max_price_units
            && spent.checked_add(p.amount_units).is_some_and(|s| s <= decree.max_price_units),
        R::AmountOverMaxPrice,
    );
    c.push("payer_valid", decree.payer != Address::ZERO, R::PayerInvalid);
    c.push("merchant_valid", p.merchant != Address::ZERO && p.merchant != decree.payer, R::MerchantInvalid);
    c.push("merchant_not_denylisted", !cfg.deny_list().contains(&p.merchant), R::MerchantDenylisted);
    c.push("merchant_matches_decree", decree.merchant.is_none_or(|m| m == p.merchant), R::MerchantMismatch);
    c.push("chain_allowed", cfg.allowed_chain_ids.contains(&decree.chain_id), R::ChainNotAllowed);
    c.push("chain_matches_decree", p.chain_id == decree.chain_id, R::ChainMismatch);
    c.push("token_allowlisted", cfg.allowed_token(decree.chain_id, decree.token).is_some(), R::TokenNotAllowlisted);
    c.push("token_matches_decree", p.token == decree.token, R::TokenMismatch);
    c.push("deadline_valid", p.deadline_unix > now && p.deadline_unix <= decree.expires_at_unix, R::DeadlineInvalid);
    c.push("nonce_unused", !view.nonce_used, R::NonceReplay);
    // Per-token caps in that token's base units (WETH wei vs USDC 10⁻⁶). Mixing them in one
    // counter would be meaningless; `spent_today` is also per-token (see ledger).
    let caps = cfg.allowed_token(decree.chain_id, decree.token);
    let max_tx = caps.as_ref().map(|s| s.max_per_tx_units).unwrap_or(cfg.max_per_tx_units);
    let max_day = caps.as_ref().map(|s| s.max_daily_units).unwrap_or(cfg.max_daily_units);
    c.push("per_tx_limit", p.amount_units <= max_tx, R::PerTxLimit);
    c.push("daily_limit", view.spent_today.checked_add(p.amount_units).is_some_and(|s| s <= max_day), R::DailyLimit);
    c.push("part_valid", (1..=2).contains(&p.total_parts) && p.part >= 1 && p.part <= p.total_parts, R::PartInvalid);
    c.push("part_split_valid", part_split_valid(p, cfg, view), R::PartSplitInvalid);
    c.push("proof_commitment_nonzero", p.sha256_commitment != [0u8; 32], R::ProofInvalid);
}

/// IMPER's split, re-derived by JANUS: `first = max(1, total * bps / 10000)`, `second = total - first`.
/// Mirrors `directives.PlanParts` in imper-command. `None` when `total` is too small to split.
pub fn plan_two_parts(total: u64, bps: u64) -> Option<(u64, u64)> {
    if total < 2 || bps == 0 || bps >= 10_000 {
        return None;
    }
    let first = ((u128::from(total) * u128::from(bps)) / 10_000).max(1) as u64;
    Some((first, total - first))
}

/// FIX (C): enforce the two-part split exactly, against JANUS's own `first_part_bps` and the
/// durable ledger. No rounding slack.
///
/// * single part: `total_amount_units == amount_units`, the decree has no earlier part on record,
///   and (when `require_two_part`) only an amount too small to split (< 2 units) may go in one part.
/// * part 1 of 2: `amount == first(total)`, and no LIVE part of this decree is on record yet
///   (a REVERTED attempt moved nothing, so it does not block a retry with a fresh proposal).
/// * part 2 of 2: `amount == second(total)`, part 1 is on record as CONFIRMED (not just reserved or
///   submitted) with the same total and `amount == first(total)`, and part 2 is not on record yet.
fn part_split_valid(p: &ParsedProposal, cfg: &JanusConfig, view: &LedgerView) -> bool {
    match (p.total_parts, p.part) {
        (1, 1) => p.total_amount_units == p.amount_units && !view.has_live_parts() && (!cfg.require_two_part || p.amount_units < 2),
        (2, part) => {
            let Some((first, second)) = plan_two_parts(p.total_amount_units, cfg.first_part_bps) else {
                return false;
            };
            match part {
                1 => p.amount_units == first && !view.has_live_parts(),
                2 => {
                    let part1_confirmed = view.part(1).is_some_and(|r| {
                        r.status == PartStatus::Confirmed && r.total_parts == 2 && r.total_amount_units == p.total_amount_units && r.amount_units == first
                    });
                    p.amount_units == second && part1_confirmed && view.part(2).is_none()
                }
                _ => false,
            }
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
        ChainError::Unavailable(_) | ChainError::NotFound(_) => R::OnchainRpcUnavailable,
        ChainError::CallFailed(_) => on_call_failed,
    }
}

/// Re-run the ledger-dependent (offline) checks against a FRESH ledger view, taken under the
/// vault lock right before burn + reserve. The on-chain check runs without the global lock, so
/// another payer (daily cap) or a concurrent proposal (nonce, parts) may have moved the ledger in
/// the meantime; anything that no longer holds is refused here, before anything is reserved or
/// signed. Returns the failed check names and the first failure's reason.
pub fn recheck_ledger(
    decree: &ParsedDecree,
    p: &ParsedProposal,
    cfg: &JanusConfig,
    view: &LedgerView,
    now: i64,
) -> Result<(), (Vec<SymmetryCheck>, Rejection)> {
    let mut c = Checks(Vec::new());
    offline(decree, p, cfg, view, now, &mut c);
    match c.first_failure() {
        None => Ok(()),
        Some(r) => {
            let failed: Vec<SymmetryCheck> = c.0.into_iter().filter(|x| !x.passed).collect();
            let names: Vec<_> = failed.iter().map(|x| x.name.clone()).collect();
            Err((failed, Rejection::new(r, format!("ledger changed during the on-chain check: {}", names.join(", ")))))
        }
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
        require!(
            "reported_chain_matches",
            rep.chain_id == rpc_chain,
            R::ReportedChainMismatch,
            format!("IMPER reported chain {}, rpc says {rpc_chain}", rep.chain_id)
        );
    }

    // 2. Token: on JANUS's allowlist for the chain JANUS actually sees (and the token the decree named),
    //    with code deployed. The allowlist comes from JANUS's own config, never from the wire.
    let spec = cfg.allowed_token(rpc_chain, p.token).filter(|_| p.token == decree.token);
    require!("onchain_token_allowlisted", spec.is_some(), R::TokenNotAllowlisted, format!("token {} is not on the allowlist for chain {rpc_chain}", p.token));
    let Some(spec) = spec else {
        return Err(Rejection::new(R::TokenNotAllowlisted, "token is not allowlisted"));
    };
    let code = read!("onchain_token_code", chain.code_len(p.token), R::OnchainTokenNoCode);
    require!("onchain_token_code", code > 0, R::OnchainTokenNoCode, format!("no contract code at {} ({})", p.token, spec.symbol));

    // 3. decimals() must equal the allowlist entry's decimals (6 for every supported token).
    let decimals = read!("onchain_decimals", chain.erc20_decimals(p.token), R::OnchainDecimalsMismatch);
    require!(
        "onchain_decimals",
        decimals == spec.decimals,
        R::OnchainDecimalsMismatch,
        format!("{} decimals() = {decimals}, allowlist says {}", spec.symbol, spec.decimals)
    );

    // 4. Merchant must not be a contract unless allowlisted.
    let mcode = read!("onchain_merchant_not_contract", chain.code_len(p.merchant), R::OnchainRpcUnavailable);
    let merchant_is_contract = mcode > 0;
    require!(
        "onchain_merchant_not_contract",
        !merchant_is_contract || cfg.contract_allowlist().contains(&p.merchant),
        R::OnchainMerchantIsContract,
        format!("merchant {} has contract code", p.merchant)
    );

    // 5. Payer's live token balance (and IMPER's claim about it). Fix 9: an answered-but-failed
    //    balanceOf is its own code, not INSUFFICIENT_TOKEN.
    let bal = read!("onchain_payer_token_balance", chain.erc20_balance(p.token, decree.payer), R::OnchainBalanceReadFailed);
    if let Some(rep) = p.reported {
        require!(
            "reported_balance_matches",
            U256::from(rep.payer_token_units) == bal,
            R::GhostBalance,
            format!("IMPER reported {} {} units, chain says {bal}", rep.payer_token_units, spec.symbol)
        );
    }
    require!(
        "onchain_payer_token_balance",
        bal >= U256::from(p.amount_units),
        R::OnchainInsufficientToken,
        format!("{} balance {bal} < amount {}", spec.symbol, p.amount_units)
    );

    // 6. Payer's ETH for gas.
    let eth = read!("onchain_payer_gas", chain.eth_balance(decree.payer), R::OnchainRpcUnavailable);
    require!(
        "onchain_payer_gas",
        eth >= U256::from(cfg.min_gas_wei),
        R::OnchainInsufficientGas,
        format!("payer ETH {eth} wei < min_gas_wei {}", cfg.min_gas_wei)
    );

    // 7. Payer's nonce (and IMPER's claim about it). Settlement pins this nonce.
    let nonce = read!("onchain_payer_nonce", chain.nonce(decree.payer), R::OnchainRpcUnavailable);
    if let Some(rep) = p.reported {
        require!(
            "reported_nonce_matches",
            rep.payer_nonce == nonce,
            R::ReportedNonceMismatch,
            format!("IMPER reported nonce {}, chain says {nonce}", rep.payer_nonce)
        );
    }
    c.push("onchain_payer_nonce", true, R::Unspecified);

    Ok(OnChainAttestation {
        source: chain.kind(),
        chain_id: rpc_chain,
        token_code_len: code,
        decimals,
        token_symbol: spec.symbol.clone(),
        payer_token_balance: bal,
        payer_eth_wei: eth,
        payer_nonce: nonce,
        merchant_is_contract,
    })
}

/// The only constructor of [`VerifiedDecree`]. Offline symmetry, then the mandatory on-chain check.
///
/// `view` is the durable ledger state for this decree/nonce (running cap, daily cap, nonce replay,
/// two-part records). The caller reads it under the vault lock; a ledger read error must be turned
/// into a rejection by the caller, never into an empty view.
pub async fn verify(decree: Option<&ParsedDecree>, p: &ParsedProposal, cfg: &JanusConfig, view: &LedgerView, chain: &dyn ChainReader, now: i64) -> Verdict {
    let mut c = Checks(Vec::new());
    let Some(decree) = decree else {
        c.push("decree_registered", false, R::DecreeNotRegistered);
        return reject(c, false, R::DecreeNotRegistered, "JANUS has no decree with this id (JANA must register it directly)");
    };
    c.push("decree_registered", true, R::Unspecified);

    offline(decree, p, cfg, view, now, &mut c);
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
            deadline_unix: p.deadline_unix,
            attestation: att,
        }),
    }
}

impl VerifiedDecree {
    /// Test-only constructor (crate-internal unit tests of the settler). Not compiled into the
    /// library proper, so outside code still has no way to build a `VerifiedDecree`.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn for_test(source: ChainKind, payer: Address, merchant: Address, amount_units: u64, payer_token_balance: U256, payer_nonce: u64) -> Self {
        VerifiedDecree {
            decree_id: [1u8; 16],
            proposal_nonce: [2u8; 16],
            chain_id: ARBITRUM_SEPOLIA_CHAIN_ID,
            token: USDC_ARBITRUM_SEPOLIA,
            payer,
            merchant,
            amount_units,
            part: 1,
            total_parts: 1,
            deadline_unix: 1_800_000_060,
            attestation: OnChainAttestation {
                source,
                chain_id: ARBITRUM_SEPOLIA_CHAIN_ID,
                token_code_len: 1,
                decimals: USDC_DECIMALS,
                token_symbol: "USDC".into(),
                payer_token_balance,
                payer_eth_wei: U256::from(10u64.pow(15)),
                payer_nonce,
                merchant_is_contract: false,
            },
        }
    }
}

#[cfg(test)]
mod split_tests {
    use super::{part_split_valid, plan_two_parts};
    use crate::config::JanusConfig;
    use crate::ledger::{LedgerView, PartRecord, PartStatus};
    use crate::parser::ParsedProposal;
    use crate::pb::ProofType;

    fn prop(amount: u64, part: u32, total_parts: u32, total: u64) -> ParsedProposal {
        ParsedProposal {
            decree_id: [0u8; 16],
            merchant: alloy::primitives::Address::ZERO,
            amount_units: amount,
            chain_id: 421_614,
            token: alloy::primitives::Address::ZERO,
            proof_type: ProofType::TwoPart,
            sha256_commitment: [1u8; 32],
            proposal_nonce: [0u8; 16],
            deadline_unix: 0,
            part,
            total_parts,
            total_amount_units: total,
            reported: None,
            _sealed: (),
        }
    }

    fn cfg(require_two_part: bool) -> JanusConfig {
        JanusConfig { first_part_bps: 1000, require_two_part, ..JanusConfig::default() }
    }

    fn with_part1(total: u64, amount: u64, status: PartStatus) -> LedgerView {
        LedgerView {
            parts: vec![PartRecord {
                part: 1,
                total_parts: 2,
                amount_units: amount,
                total_amount_units: total,
                status,
                tx_hash: String::new(),
                reserved_unix: 0,
            }],
            ..LedgerView::default()
        }
    }

    #[test]
    fn plan_matches_imper_plan_parts() {
        assert_eq!(plan_two_parts(80_000, 1000), Some((8_000, 72_000)));
        assert_eq!(plan_two_parts(5, 1000), Some((1, 4))); // floor(0.5) = 0 -> clamped to 1, like IMPER
        assert_eq!(plan_two_parts(1, 1000), None);
        assert_eq!(plan_two_parts(100, 0), None);
    }

    #[test]
    fn single_part_must_declare_its_own_total() {
        let v = LedgerView::default();
        assert!(part_split_valid(&prop(80_000, 1, 1, 80_000), &cfg(false), &v));
        assert!(!part_split_valid(&prop(80_000, 1, 1, 0), &cfg(false), &v));
        assert!(!part_split_valid(&prop(8_000, 1, 1, 80_000), &cfg(false), &v));
    }

    #[test]
    fn require_two_part_blocks_single_part_bypass() {
        let v = LedgerView::default();
        assert!(!part_split_valid(&prop(80_000, 1, 1, 80_000), &cfg(true), &v), "full amount in one part");
        assert!(part_split_valid(&prop(1, 1, 1, 1), &cfg(true), &v), "1 unit cannot be split");
    }

    #[test]
    fn part_one_must_match_bps_of_declared_total() {
        let v = LedgerView::default();
        assert!(part_split_valid(&prop(8_000, 1, 2, 80_000), &cfg(true), &v));
        assert!(!part_split_valid(&prop(8_001, 1, 2, 80_000), &cfg(true), &v));
        assert!(!part_split_valid(&prop(4_000, 1, 2, 80_000), &cfg(true), &v));
        // skipping the 10% part: full amount sent as "part 1 of 2"
        assert!(!part_split_valid(&prop(80_000, 1, 2, 80_000), &cfg(true), &v));
        // a second part 1 for the same decree is refused
        assert!(!part_split_valid(&prop(8_000, 1, 2, 80_000), &cfg(true), &with_part1(80_000, 8_000, PartStatus::Confirmed)));
    }

    #[test]
    fn part_two_needs_confirmed_part_one_and_exact_remainder() {
        let ok = with_part1(80_000, 8_000, PartStatus::Confirmed);
        assert!(part_split_valid(&prop(72_000, 2, 2, 80_000), &cfg(true), &ok));
        // no part 1 on record: the "full amount as part 2" attack
        assert!(!part_split_valid(&prop(72_000, 2, 2, 80_000), &cfg(true), &LedgerView::default()));
        assert!(!part_split_valid(&prop(80_000, 2, 2, 80_000), &cfg(true), &LedgerView::default()));
        // part 1 only reserved or submitted, not confirmed
        assert!(!part_split_valid(&prop(72_000, 2, 2, 80_000), &cfg(true), &with_part1(80_000, 8_000, PartStatus::Reserved)));
        assert!(!part_split_valid(&prop(72_000, 2, 2, 80_000), &cfg(true), &with_part1(80_000, 8_000, PartStatus::Submitted)));
        // part 1 reverted: nothing moved, part 2 must not unlock
        assert!(!part_split_valid(&prop(72_000, 2, 2, 80_000), &cfg(true), &with_part1(80_000, 8_000, PartStatus::Reverted)));
        // off-by-one remainder
        assert!(!part_split_valid(&prop(71_999, 2, 2, 80_000), &cfg(true), &ok));
        // total changed between parts (inflating part 2)
        assert!(!part_split_valid(&prop(90_000, 2, 2, 100_000), &cfg(true), &ok));
        // part 2 already on record
        let mut twice = ok.clone();
        twice.parts.push(PartRecord {
            part: 2,
            total_parts: 2,
            amount_units: 72_000,
            total_amount_units: 80_000,
            status: PartStatus::Reserved,
            tx_hash: String::new(),
            reserved_unix: 0,
        });
        assert!(!part_split_valid(&prop(72_000, 2, 2, 80_000), &cfg(true), &twice));
        // ...but a REVERTED part 2 may be retried (same exact amount)
        let mut reverted2 = ok.clone();
        reverted2.parts.push(PartRecord {
            part: 2,
            total_parts: 2,
            amount_units: 72_000,
            total_amount_units: 80_000,
            status: PartStatus::Reverted,
            tx_hash: "0xrev".into(),
            reserved_unix: 0,
        });
        assert!(part_split_valid(&prop(72_000, 2, 2, 80_000), &cfg(true), &reverted2));
        assert!(!part_split_valid(&prop(72_001, 2, 2, 80_000), &cfg(true), &reverted2));
    }

    #[test]
    fn reverted_part_one_does_not_block_a_retry() {
        let rev = with_part1(80_000, 8_000, PartStatus::Reverted);
        assert!(part_split_valid(&prop(8_000, 1, 2, 80_000), &cfg(true), &rev));
        assert!(!part_split_valid(&prop(80_000, 1, 2, 80_000), &cfg(true), &rev), "retry must still be the exact first part");
    }

    #[test]
    fn plan_two_parts_one_eth_is_exact_in_wei() {
        let one_eth = 1_000_000_000_000_000_000u64;
        let (first, second) = plan_two_parts(one_eth, 1000).expect("1 ETH must split");
        assert_eq!(first, 100_000_000_000_000_000, "1000 bps of 1e18 is 1e17, exact, no overflow");
        assert_eq!(second, 900_000_000_000_000_000);
        assert_eq!(first + second, one_eth);
        // 1 wei cannot split; 2 wei can.
        assert_eq!(plan_two_parts(1, 1000), None);
        let (f, s) = plan_two_parts(2, 1000).unwrap();
        assert_eq!((f, s), (1, 1));
    }
}
