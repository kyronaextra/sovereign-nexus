//! Settlement: sign and submit an ERC-20 USDC `transfer` on Arbitrum (alloy; the maintained
//! successor to the deprecated ethers-rs named in the brief).
//!
//! The ONLY entry point is [`Settler::settle`], and it takes a [`VerifiedDecree`] by value.
//! A `VerifiedDecree` can only be produced by `symmetry::verify`, which always runs the mandatory
//! independent on-chain check first. So no code path reaches signing without that check.
//!
//! Non-custodial: the key belongs to the user. JANUS reads it ONLY from the env var named in
//! config (default `JANUS_SIGNER_PRIVATE_KEY`) and refuses to sign unless the key's address IS the
//! decree's `payer_address`. The key is never logged, returned, or put in errors.
//!
//! Guards that live here, not in the caller:
//! * **Real-chain guard (fix B):** `settle` refuses whenever the attestation source is not `Real`.
//! * **State re-check (fix D + 6):** immediately before signing, chain id, payer balance, payer ETH
//!   (min_gas_wei) and payer nonce are re-read through the same reader used for verify; any drift,
//!   shortfall or RPC error aborts with a typed reason and nothing is signed.
//! * **Sign once, broadcast everywhere (round 2):** the transfer is signed LOCALLY exactly once
//!   (pinned nonce, chain id, capped gas and fee), and the same raw bytes are sent to EVERY
//!   endpoint the reader hands back (`send_providers`). One hash, many routes: a single dead or
//!   censoring RPC cannot stop the broadcast, and no endpoint can make JANUS sign a second tx.
//!   The receipt is then polled through the (quorum) reader, not through one endpoint.
//! * **Confirmation depth (round 3):** a receipt counts (CONFIRMED or REVERTED) only once it is
//!   `confirmations` blocks deep by the reader's quorum view of the tip; until then the outcome is
//!   SUBMITTED (with the raw tx) and the reconciler finishes the job.
//! * **Gas from every endpoint (round 3):** the gas estimate and gas price are asked of every send
//!   endpoint and the HIGHEST answer is used, still hard-capped. Under EIP-1559 with a zero
//!   priority fee the payer pays the block base fee and the gas actually used, not the limit or
//!   the max fee, so over-quoting costs nothing beyond the balance check, while UNDER-quoting
//!   (median/min picking a low or lying value) can leave a tx stuck below the base fee or out of
//!   gas. The caps bound the worst case either way.
//! * **Fee caps:** `max_fee_per_gas_wei` and `max_gas_limit` bound what a lying node can make the
//!   payer spend on gas; above either cap nothing is signed.

use alloy::{
    eips::eip2718::Encodable2718,
    network::{EthereumWallet, TransactionBuilder},
    primitives::{Bytes, U256},
    providers::Provider,
    rpc::types::TransactionRequest,
    signers::local::PrivateKeySigner,
    sol,
    sol_types::SolCall,
};
use std::time::Duration;

use crate::chain::{ChainKind, ChainReader, TxReceipt};
use crate::pb::RejectionReason;
use crate::symmetry::VerifiedDecree;

pub const DEFAULT_MAX_FEE_PER_GAS_WEI: u64 = 2_000_000_000;
pub const DEFAULT_MAX_GAS_LIMIT: u64 = 3_000_000;

sol! {
    #[sol(rpc)]
    interface IERC20Transfer {
        function transfer(address to, uint256 amount) external returns (bool);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettleOutcome {
    /// Nothing broadcast. No tx hash exists. `code` carries a typed reason when one applies.
    NotSent { reason: String, code: Option<RejectionReason> },
    /// Broadcast; hash exists but no receipt at confirmation depth yet. `raw_tx` (0x hex) is the
    /// signed bytes, persisted so the reconciler can re-broadcast them without re-signing.
    Submitted { tx_hash: String, raw_tx: String },
    /// Receipt status = success, at least `confirmations` deep, mined in `block`.
    Confirmed { tx_hash: String, block: u64 },
    /// Mined but reverted (at confirmation depth): nothing moved, but the hash is real and must be
    /// reported.
    Reverted { tx_hash: String },
}

impl SettleOutcome {
    /// Reasons are URL-redacted: provider errors can quote the RPC URL (which may hold a key).
    pub fn not_sent(reason: impl Into<String>) -> Self {
        SettleOutcome::NotSent { reason: crate::chain::redact_urls(&reason.into()), code: None }
    }
    pub fn not_sent_code(reason: impl Into<String>, code: RejectionReason) -> Self {
        SettleOutcome::NotSent { reason: crate::chain::redact_urls(&reason.into()), code: Some(code) }
    }
}

#[tonic::async_trait]
pub trait Settler: Send + Sync {
    /// Consumes the proof-carrying token: one verification = at most one transfer.
    async fn settle(&self, v: VerifiedDecree) -> SettleOutcome;
    fn describe(&self) -> String;
}

/// Default settler: verification only, never broadcasts.
pub struct DisabledSettler {
    pub reason: String,
}

#[tonic::async_trait]
impl Settler for DisabledSettler {
    async fn settle(&self, _v: VerifiedDecree) -> SettleOutcome {
        SettleOutcome::not_sent(self.reason.clone())
    }
    fn describe(&self) -> String {
        format!("disabled ({})", self.reason)
    }
}

/// Real on-chain settler. NEVER RUN in this repo's tests (no key, nothing sent).
pub struct AlloySettler {
    signer: PrivateKeySigner,
    receipt_timeout: Duration,
    check_timeout: Duration,
    /// Gas floor the pre-sign re-check enforces. Copied from `JanusConfig::min_gas_wei`.
    min_gas_wei: u64,
    max_fee_per_gas_wei: u64,
    max_gas_limit: u64,
    /// How often the receipt is polled while waiting (tests shorten it).
    poll_interval: Duration,
    /// Blocks on top of a receipt (counting its own) before it counts.
    confirmations: u64,
    /// Reader used for the pre-sign re-check *and* for the send providers. `serve` wires the same
    /// reader JANUS verifies with.
    chain: std::sync::Arc<dyn ChainReader>,
}

impl std::fmt::Debug for AlloySettler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlloySettler").field("from", &self.signer.address()).field("key", &"<redacted>").finish()
    }
}

impl AlloySettler {
    /// Reads the signer key from the named env var. Errors never include the key.
    /// `chain` is used for the pre-sign re-check and the send provider.
    pub fn from_env(
        signer_key_env: &str,
        receipt_timeout: Duration,
        check_timeout: Duration,
        min_gas_wei: u64,
        chain: std::sync::Arc<dyn ChainReader>,
    ) -> Result<Self, String> {
        let key = std::env::var(signer_key_env).ok().filter(|v| !v.trim().is_empty()).ok_or_else(|| format!("{signer_key_env} is not set"))?;
        let signer: PrivateKeySigner = key.trim().parse().map_err(|_| format!("{signer_key_env} is not a valid hex private key"))?;
        drop(key);
        Ok(Self {
            signer,
            receipt_timeout,
            check_timeout,
            min_gas_wei,
            max_fee_per_gas_wei: DEFAULT_MAX_FEE_PER_GAS_WEI,
            max_gas_limit: DEFAULT_MAX_GAS_LIMIT,
            poll_interval: Duration::from_secs(2),
            confirmations: 3,
            chain,
        })
    }

    /// Override the fee caps (from `JanusConfig`).
    pub fn with_fee_caps(mut self, max_fee_per_gas_wei: u64, max_gas_limit: u64) -> Self {
        self.max_fee_per_gas_wei = max_fee_per_gas_wei;
        self.max_gas_limit = max_gas_limit;
        self
    }

    pub fn with_poll_interval(mut self, d: Duration) -> Self {
        self.poll_interval = d;
        self
    }

    /// Confirmation depth (from `JanusConfig::confirmations`; 0 is treated as 1).
    pub fn with_confirmations(mut self, c: u64) -> Self {
        self.confirmations = c.max(1);
        self
    }

    pub fn from_address(&self) -> alloy::primitives::Address {
        self.signer.address()
    }

    /// Returns the payer's ETH balance (wei) observed by the re-check.
    async fn reread(&self, v: &VerifiedDecree) -> Result<U256, SettleOutcome> {
        let t = self.check_timeout;
        let chain = self.chain.clone();
        let chain_id = match tokio::time::timeout(t, chain.chain_id()).await {
            Ok(Ok(id)) => id,
            Ok(Err(e)) => return Err(SettleOutcome::not_sent_code(format!("recheck chain id: {e}"), RejectionReason::OnchainRpcUnavailable)),
            Err(_) => return Err(SettleOutcome::not_sent_code("recheck chain id: timeout", RejectionReason::OnchainRpcUnavailable)),
        };
        if chain_id != v.chain_id() {
            return Err(SettleOutcome::not_sent_code(format!("chain id changed {} -> {chain_id}", v.chain_id()), RejectionReason::SettlementStateChanged));
        }
        let bal = match tokio::time::timeout(t, chain.erc20_balance(v.token(), v.payer())).await {
            Ok(Ok(b)) => b,
            Ok(Err(e)) => return Err(SettleOutcome::not_sent_code(format!("recheck balance: {e}"), RejectionReason::OnchainRpcUnavailable)),
            Err(_) => return Err(SettleOutcome::not_sent_code("recheck balance: timeout", RejectionReason::OnchainRpcUnavailable)),
        };
        if bal < U256::from(v.amount_units()) {
            return Err(SettleOutcome::not_sent_code(
                format!("balance dropped to {bal} < amount {}", v.amount_units()),
                RejectionReason::SettlementStateChanged,
            ));
        }
        // Fix 6: re-check the payer's gas too. A drained payer would still broadcast and then fail.
        let eth = match tokio::time::timeout(t, chain.eth_balance(v.payer())).await {
            Ok(Ok(b)) => b,
            Ok(Err(e)) => return Err(SettleOutcome::not_sent_code(format!("recheck gas: {e}"), RejectionReason::OnchainRpcUnavailable)),
            Err(_) => return Err(SettleOutcome::not_sent_code("recheck gas: timeout", RejectionReason::OnchainRpcUnavailable)),
        };
        if eth < U256::from(self.min_gas_wei) {
            return Err(SettleOutcome::not_sent_code(
                format!("payer gas {eth} wei < min_gas_wei {}", self.min_gas_wei),
                RejectionReason::SettlementStateChanged,
            ));
        }
        let nonce = match tokio::time::timeout(t, chain.nonce(v.payer())).await {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => return Err(SettleOutcome::not_sent_code(format!("recheck nonce: {e}"), RejectionReason::OnchainRpcUnavailable)),
            Err(_) => return Err(SettleOutcome::not_sent_code("recheck nonce: timeout", RejectionReason::OnchainRpcUnavailable)),
        };
        if nonce != v.attestation().payer_nonce() {
            return Err(SettleOutcome::not_sent_code(
                format!("nonce moved {} -> {nonce}", v.attestation().payer_nonce()),
                RejectionReason::SettlementStateChanged,
            ));
        }
        Ok(eth)
    }

    /// Gas limit and max fee for the transfer: asked of EVERY endpoint, highest answers used,
    /// both hard-capped (see module docs for why max, not median).
    async fn gas_and_fee(&self, providers: &[alloy::providers::DynProvider], tx: &TransactionRequest) -> Result<(u64, u128), SettleOutcome> {
        let t = self.check_timeout;
        let quotes = futures::future::join_all(providers.iter().map(|p| {
            let tx = tx.clone();
            async move {
                let est = match tokio::time::timeout(t, p.estimate_gas(tx)).await {
                    Ok(Ok(g)) => g,
                    Ok(Err(e)) => return Err(format!("estimate gas: {e}")),
                    Err(_) => return Err("estimate gas: timeout".to_string()),
                };
                match tokio::time::timeout(t, p.get_gas_price()).await {
                    Ok(Ok(price)) => Ok((est, price)),
                    Ok(Err(e)) => Err(format!("gas price: {e}")),
                    Err(_) => Err("gas price: timeout".to_string()),
                }
            }
        }))
        .await;
        let mut best: Option<(u64, u128)> = None;
        let mut last = String::from("no endpoint");
        for q in quotes {
            match q {
                Ok((est, price)) => {
                    let (g, p) = best.unwrap_or((0, 0));
                    best = Some((g.max(est), p.max(price)));
                }
                Err(e) => last = e,
            }
        }
        let Some((est, price)) = best else {
            return Err(SettleOutcome::not_sent_code(last, RejectionReason::OnchainRpcUnavailable));
        };
        // 20% headroom on the estimate, never above the cap.
        let gas = est.saturating_mul(12) / 10;
        if gas > self.max_gas_limit {
            return Err(SettleOutcome::not_sent(format!("gas estimate {est} exceeds max_gas_limit {}", self.max_gas_limit)));
        }
        if price > self.max_fee_per_gas_wei as u128 {
            return Err(SettleOutcome::not_sent(format!("gas price {price} exceeds max_fee_per_gas_wei {}", self.max_fee_per_gas_wei)));
        }
        // Room for the base fee to double, never above the cap.
        let max_fee = price.saturating_mul(2).min(self.max_fee_per_gas_wei as u128);
        Ok((gas, max_fee))
    }

    /// Poll the receipt through the (quorum) reader until `receipt_timeout`. A receipt only counts
    /// once it is `confirmations` deep by the reader's tip; until then (or on any error) keep
    /// waiting, and on timeout report SUBMITTED with the raw tx.
    async fn await_receipt(&self, tx_hash: String, raw_tx: String) -> SettleOutcome {
        let deadline = tokio::time::Instant::now() + self.receipt_timeout;
        loop {
            if let Ok(r) = self.chain.receipt(&tx_hash).await {
                if let Ok(latest) = self.chain.latest_block().await {
                    if crate::chain::is_deep(r.block(), latest, self.confirmations) {
                        return match r {
                            TxReceipt::Success { block } => SettleOutcome::Confirmed { tx_hash, block },
                            TxReceipt::Reverted { .. } => SettleOutcome::Reverted { tx_hash },
                        };
                    }
                }
            }
            if tokio::time::Instant::now() + self.poll_interval > deadline {
                return SettleOutcome::Submitted { tx_hash, raw_tx };
            }
            tokio::time::sleep(self.poll_interval).await;
        }
    }
}

/// Re-broadcast an already-signed raw tx (0x hex) to every provider. Signs NOTHING: the bytes,
/// hash, nonce and fee are exactly what JANUS signed at settle time. Returns how many endpoints
/// accepted it ("already known" counts as an error here, which is fine: it only means the node
/// still has it).
pub async fn rebroadcast(providers: &[alloy::providers::DynProvider], raw_tx: &str, timeout: Duration) -> usize {
    let Ok(bytes) = alloy::hex::decode(raw_tx.trim().trim_start_matches("0x")) else {
        return 0;
    };
    if bytes.is_empty() {
        return 0;
    }
    let sends = providers.iter().map(|p| {
        let bytes = bytes.clone();
        async move { tokio::time::timeout(timeout, p.send_raw_transaction(&bytes)).await }
    });
    futures::future::join_all(sends).await.iter().filter(|r| matches!(r, Ok(Ok(_)))).count()
}

#[tonic::async_trait]
impl Settler for AlloySettler {
    async fn settle(&self, v: VerifiedDecree) -> SettleOutcome {
        // (B) Real-chain guard: never sign against a mock/unavailable attestation.
        if v.attestation().source() != ChainKind::Real {
            return SettleOutcome::not_sent(format!("attestation source is {:?}, not real: settlement refused", v.attestation().source()));
        }
        // Non-custodial guard: only ever sign from the user's own address named in the decree.
        if self.signer.address() != v.payer() {
            return SettleOutcome::not_sent("signer address is not the decree's payer address");
        }
        if chrono::Utc::now().timestamp() >= v.deadline_unix() {
            return SettleOutcome::not_sent_code("authorization deadline reached", RejectionReason::DeadlineInvalid);
        }
        // (D + 6) Re-read chain state immediately before signing; abort on any drift.
        let eth = match self.reread(&v).await {
            Ok(eth) => eth,
            Err(o) => return o,
        };
        let providers = self.chain.send_providers();
        if providers.is_empty() {
            return SettleOutcome::not_sent("reader has no send providers (not an all-real reader)");
        }

        // Build the transfer. Nonce pinned to what JANUS observed (and just re-checked): if the
        // payer's state moves, this tx cannot silently land on top of it.
        let input = IERC20Transfer::transferCall { to: v.merchant(), amount: U256::from(v.amount_units()) }.abi_encode();
        let base = TransactionRequest::default()
            .with_from(v.payer())
            .with_to(v.token())
            .with_input(Bytes::from(input))
            .with_nonce(v.attestation().payer_nonce())
            .with_chain_id(v.chain_id());
        let (gas, max_fee) = match self.gas_and_fee(&providers, &base).await {
            Ok(x) => x,
            Err(o) => return o,
        };
        if eth < U256::from(gas) * U256::from(max_fee) {
            return SettleOutcome::not_sent_code(format!("payer gas {eth} wei < gas {gas} x max fee {max_fee}"), RejectionReason::OnchainInsufficientGas);
        }
        let tx = base.with_gas_limit(gas).with_max_fee_per_gas(max_fee).with_max_priority_fee_per_gas(0);

        if chrono::Utc::now().timestamp() >= v.deadline_unix() {
            return SettleOutcome::not_sent_code("authorization deadline reached", RejectionReason::DeadlineInvalid);
        }
        // Sign exactly once, locally.
        let wallet = EthereumWallet::from(self.signer.clone());
        let envelope = match tx.build(&wallet).await {
            Ok(e) => e,
            Err(e) => return SettleOutcome::not_sent(format!("sign failed: {e}")),
        };
        let tx_hash = format!("{:#x}", envelope.tx_hash());
        let raw = envelope.encoded_2718();
        let raw_tx = format!("0x{}", alloy::hex::encode(&raw));

        if chrono::Utc::now().timestamp() >= v.deadline_unix() {
            return SettleOutcome::not_sent_code("authorization deadline reached", RejectionReason::DeadlineInvalid);
        }
        // Same bytes to every endpoint, concurrently.
        let t = self.check_timeout;
        let sends = providers.iter().map(|p| {
            let raw = raw.clone();
            async move { tokio::time::timeout(t, p.send_raw_transaction(&raw)).await }
        });
        let results = futures::future::join_all(sends).await;
        let accepted = results.iter().filter(|r| matches!(r, Ok(Ok(_)))).count();
        // Only when EVERY endpoint gave a definite JSON-RPC rejection is the tx known not to be
        // out there. Any timeout or transport error is ambiguous: the tx may have propagated, so
        // it is tracked as submitted and resolved by the receipt poll / reconciler, never released.
        let all_rejected = results.iter().all(|r| matches!(r, Ok(Err(e)) if e.is_error_resp()));
        if accepted == 0 && all_rejected {
            let first = results.into_iter().find_map(|r| r.ok().and_then(|x| x.err())).map(|e| e.to_string()).unwrap_or_default();
            return SettleOutcome::not_sent(format!("every endpoint rejected the signed tx: {first}"));
        }
        tracing::info!(%tx_hash, accepted, endpoints = providers.len(), "USDC transfer broadcast");
        self.await_receipt(tx_hash, raw_tx).await
    }
    fn describe(&self) -> String {
        format!("alloy (from {})", self.signer.address())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{ChainError, ChainKind, ChainReader};
    use crate::symmetry::VerifiedDecree;
    use alloy::primitives::{address, Address, U256};

    const PAYER: Address = address!("00000000000000000000000000000000000000aa");
    const MERCHANT: Address = address!("1111111111111111111111111111111111111111");

    // Minimal reader that returns fixed values and records its kind.
    struct Fixed {
        kind: ChainKind,
        chain_id: u64,
        bal: u128,
        gas: u128,
        nonce: u64,
        /// When true, every balance read fails as if the node went away.
        fail: bool,
    }
    impl Fixed {
        fn ok() -> Self {
            Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, gas: 10u128.pow(15), nonce: 4, fail: false }
        }
    }
    #[tonic::async_trait]
    impl ChainReader for Fixed {
        async fn chain_id(&self) -> Result<u64, ChainError> {
            Ok(self.chain_id)
        }
        async fn code_len(&self, _: Address) -> Result<usize, ChainError> {
            Ok(1)
        }
        async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> {
            Ok(6)
        }
        async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
            if self.fail {
                return Err(ChainError::Unavailable("node down".into()));
            }
            Ok(U256::from(self.bal))
        }
        async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> {
            Ok(U256::from(self.gas))
        }
        async fn nonce(&self, _: Address) -> Result<u64, ChainError> {
            Ok(self.nonce)
        }
        async fn receipt(&self, _: &str) -> Result<crate::chain::TxReceipt, ChainError> {
            Err(ChainError::NotFound("x".into()))
        }
        fn describe(&self) -> String {
            "fixed".into()
        }
        fn kind(&self) -> ChainKind {
            self.kind
        }
    }

    fn vd(source: ChainKind, amount: u64, nonce: u64, payer: Address) -> VerifiedDecree {
        VerifiedDecree::for_test(source, payer, MERCHANT, amount, U256::from(amount), nonce)
    }

    /// Key generated at test time (never a literal), under a per-call env var name so parallel
    /// tests never race on one variable.
    fn settler_for(reader: std::sync::Arc<dyn ChainReader>) -> AlloySettler {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let k = format!("0x{}", alloy::hex::encode(alloy::primitives::keccak256(format!("{:?}{}settle{n}", std::time::SystemTime::now(), std::process::id()))));
        let var = format!("TEST_KEY_SETTLE_{n}");
        unsafe {
            std::env::set_var(&var, &k);
        }
        let s = AlloySettler::from_env(&var, Duration::from_secs(1), Duration::from_secs(1), 10_000_000_000_000, reader).unwrap();
        unsafe {
            std::env::remove_var(&var);
        }
        s
    }

    // FIX (B): a mock (or unavailable) attestation is refused inside AlloySettler itself, even with
    // a valid signer whose address IS the payer, and even when the reader claims Real. No override.
    #[tokio::test]
    async fn mock_attestation_always_refused() {
        for kind in [ChainKind::Mock, ChainKind::Unavailable] {
            let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 1000, gas: 10u128.pow(15), nonce: 0, fail: false });
            let s = settler_for(reader);
            let v = vd(kind, 100, 0, s.from_address());
            match s.settle(v).await {
                SettleOutcome::NotSent { reason, code: None } => assert!(reason.contains("not real"), "{reason}"),
                other => panic!("want NotSent, got {other:?}"),
            }
        }
    }

    // Non-custodial guard: signer != payer is refused before any read.
    #[tokio::test]
    async fn signer_must_be_payer() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 1000, gas: 10u128.pow(15), nonce: 0, fail: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 0, PAYER)).await {
            SettleOutcome::NotSent { reason, .. } => assert!(reason.contains("payer"), "{reason}"),
            other => panic!("want NotSent, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn expired_verified_decree_is_refused_by_settler() {
        let reader = std::sync::Arc::new(Fixed::ok());
        let s = settler_for(reader);
        let v = vd(ChainKind::Real, 100, 4, s.from_address()).with_test_deadline(0);
        match s.settle(v).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::DeadlineInvalid), .. } => {}
            other => panic!("want DeadlineInvalid, got {other:?}"),
        }
    }

    // FIX (D): nonce drift between verify and sign aborts with SETTLEMENT_STATE_CHANGED.
    #[tokio::test]
    async fn nonce_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, gas: 10u128.pow(15), nonce: 5, fail: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    // FIX (D): balance shortfall between verify and sign aborts with SETTLEMENT_STATE_CHANGED.
    #[tokio::test]
    async fn balance_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 50, gas: 10u128.pow(15), nonce: 4, fail: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    // FIX (D): chain id drift between verify and sign aborts with SETTLEMENT_STATE_CHANGED.
    #[tokio::test]
    async fn chain_id_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 42_161, bal: 10_000, gas: 10u128.pow(15), nonce: 4, fail: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    // Fix 6: gas drift is now caught too.
    #[tokio::test]
    async fn gas_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, gas: 1, nonce: 4, fail: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    // FIX (D): an RPC failure during the re-read fails closed (nothing signed).
    #[tokio::test]
    async fn recheck_rpc_failure_fails_closed() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, gas: 10u128.pow(15), nonce: 4, fail: true });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::OnchainRpcUnavailable), .. } => {}
            other => panic!("want OnchainRpcUnavailable, got {other:?}"),
        }
    }

    // ------------------------------------------------------------------------------------------
    // Broadcast path (round 2): sign once locally, send the same raw tx to EVERY endpoint.
    // Fully offline: the "endpoints" are tiny JSON-RPC servers on 127.0.0.1 in this process; the
    // key is generated at test time; nothing reaches a real network.

    use std::sync::Mutex as StdMutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone, Copy)]
    enum Mode {
        Accept,
        Reject,
        GasPrice(u128),
        /// (estimateGas, gasPrice) answered by this endpoint: endpoints that disagree.
        Quote(u64, u128),
    }

    /// Minimal HTTP/1.1 JSON-RPC server. Records every eth_sendRawTransaction payload.
    async fn fake_rpc(mode: Mode, raws: std::sync::Arc<StdMutex<Vec<String>>>) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = l.accept().await else { return };
                let raws = raws.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    loop {
                        // read one request
                        let (head_end, len) = loop {
                            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                let head = String::from_utf8_lossy(&buf[..i]).to_ascii_lowercase();
                                let len =
                                    head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                                break (i + 4, len);
                            }
                            let mut chunk = [0u8; 4096];
                            match sock.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            }
                        };
                        while buf.len() < head_end + len {
                            let mut chunk = [0u8; 4096];
                            match sock.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            }
                        }
                        let body: serde_json::Value = serde_json::from_slice(&buf[head_end..head_end + len]).unwrap_or_default();
                        buf.drain(..head_end + len);
                        let id = body["id"].clone();
                        let method = body["method"].as_str().unwrap_or("");
                        let result = match (method, mode) {
                            ("eth_estimateGas", Mode::Quote(g, _)) => Ok(serde_json::json!(format!("0x{g:x}"))),
                            ("eth_gasPrice", Mode::Quote(_, p)) => Ok(serde_json::json!(format!("0x{p:x}"))),
                            ("eth_estimateGas", _) => Ok(serde_json::json!("0x186a0")), // 100_000
                            ("eth_gasPrice", Mode::GasPrice(p)) => Ok(serde_json::json!(format!("0x{p:x}"))),
                            ("eth_gasPrice", _) => Ok(serde_json::json!("0x5f5e100")), // 0.1 gwei
                            ("eth_sendRawTransaction", Mode::Reject) => {
                                raws.lock().unwrap().push(body["params"][0].as_str().unwrap_or("").to_string());
                                Err("nonce too low")
                            }
                            ("eth_sendRawTransaction", _) => {
                                let raw = body["params"][0].as_str().unwrap_or("").to_string();
                                let bytes = alloy::hex::decode(raw.trim_start_matches("0x")).unwrap_or_default();
                                raws.lock().unwrap().push(raw);
                                Ok(serde_json::json!(format!("{:#x}", alloy::primitives::keccak256(bytes))))
                            }
                            _ => Err("method not supported"),
                        };
                        let resp = match result {
                            Ok(r) => serde_json::json!({"jsonrpc": "2.0", "id": id, "result": r}),
                            Err(m) => serde_json::json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": m}}),
                        }
                        .to_string();
                        let out = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{resp}", resp.len());
                        if sock.write_all(out.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        url
    }

    /// A port with nothing listening (bound, then dropped).
    async fn dead_url() -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        drop(l);
        url
    }

    /// Real-kind reader whose state reads are fixed, whose send providers are the given URLs, and
    /// whose receipts come from `mined` (hashes the "chain" has mined, with their success flag).
    struct Net {
        base: Fixed,
        urls: Vec<String>,
        mined: std::sync::Arc<StdMutex<std::collections::HashMap<String, bool>>>,
        /// Chain tip. Mined txs sit in block 10; tip 1000 = deep, tip 10 = depth 1 (shallow).
        tip: std::sync::Arc<std::sync::atomic::AtomicU64>,
    }
    #[tonic::async_trait]
    impl ChainReader for Net {
        async fn chain_id(&self) -> Result<u64, ChainError> {
            self.base.chain_id().await
        }
        async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
            self.base.code_len(a).await
        }
        async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> {
            self.base.erc20_decimals(t).await
        }
        async fn erc20_balance(&self, t: Address, o: Address) -> Result<U256, ChainError> {
            self.base.erc20_balance(t, o).await
        }
        async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
            self.base.eth_balance(a).await
        }
        async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
            self.base.nonce(a).await
        }
        async fn receipt(&self, h: &str) -> Result<crate::chain::TxReceipt, ChainError> {
            match self.mined.lock().unwrap().get(h) {
                Some(true) => Ok(crate::chain::TxReceipt::Success { block: 10 }),
                Some(false) => Ok(crate::chain::TxReceipt::Reverted { block: 10 }),
                None => Err(ChainError::NotFound(h.into())),
            }
        }
        async fn latest_block(&self) -> Result<u64, ChainError> {
            Ok(self.tip.load(std::sync::atomic::Ordering::SeqCst))
        }
        fn send_providers(&self) -> Vec<alloy::providers::DynProvider> {
            use alloy::providers::{Provider, ProviderBuilder};
            self.urls.iter().map(|u| ProviderBuilder::new().disable_recommended_fillers().connect_http(u.parse().unwrap()).erased()).collect()
        }
        fn describe(&self) -> String {
            "net".into()
        }
        fn kind(&self) -> ChainKind {
            ChainKind::Real
        }
    }

    fn net(urls: Vec<String>) -> (std::sync::Arc<Net>, std::sync::Arc<StdMutex<std::collections::HashMap<String, bool>>>) {
        let mined = std::sync::Arc::new(StdMutex::new(std::collections::HashMap::new()));
        let tip = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1000));
        (std::sync::Arc::new(Net { base: Fixed::ok(), urls, mined: mined.clone(), tip }), mined)
    }

    fn quick(reader: std::sync::Arc<dyn ChainReader>) -> AlloySettler {
        settler_for(reader).with_poll_interval(Duration::from_millis(20))
    }

    #[tokio::test]
    async fn signs_once_and_broadcasts_the_same_raw_tx_to_every_endpoint() {
        use alloy::consensus::Transaction as _;
        use alloy::eips::eip2718::Decodable2718;
        let (ra, rb) = (std::sync::Arc::new(StdMutex::new(vec![])), std::sync::Arc::new(StdMutex::new(vec![])));
        let urls = vec![fake_rpc(Mode::Accept, ra.clone()).await, fake_rpc(Mode::Accept, rb.clone()).await];
        let (reader, _mined) = net(urls);
        let s = quick(reader);
        let out = s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await;
        // No receipt within the (1s) timeout: tracked as submitted, hash kept.
        let SettleOutcome::Submitted { tx_hash, raw_tx } = out else { panic!("want Submitted, got {out:?}") };
        let (a, b) = (ra.lock().unwrap().clone(), rb.lock().unwrap().clone());
        assert_eq!(a.len(), 1, "endpoint A got exactly one tx");
        assert_eq!(a, b, "both endpoints got the SAME signed bytes");
        assert_eq!(raw_tx.to_lowercase(), a[0].to_lowercase(), "the stored raw tx is exactly the broadcast bytes");
        let raw = alloy::hex::decode(a[0].trim_start_matches("0x")).unwrap();
        assert_eq!(tx_hash, format!("{:#x}", alloy::primitives::keccak256(&raw)));
        let tx = alloy::consensus::TxEnvelope::decode_2718(&mut raw.as_slice()).unwrap();
        assert_eq!(tx.nonce(), 4, "nonce pinned to the attested nonce");
        assert_eq!(tx.chain_id(), Some(421_614));
        assert_eq!(tx.to(), Some(crate::symmetry::USDC_ARBITRUM_SEPOLIA));
        assert_eq!(tx.gas_limit(), 120_000, "estimate + 20%");
        assert!(tx.max_fee_per_gas() <= DEFAULT_MAX_FEE_PER_GAS_WEI as u128);
        let want = IERC20Transfer::transferCall { to: MERCHANT, amount: U256::from(100u64) }.abi_encode();
        assert_eq!(tx.input().as_ref(), want.as_slice());
    }

    #[tokio::test]
    async fn receipt_is_polled_through_the_reader_and_confirms() {
        let ra = std::sync::Arc::new(StdMutex::new(vec![]));
        let url = fake_rpc(Mode::Accept, ra.clone()).await;
        let (reader, mined) = net(vec![url]);
        let s = quick(reader);
        // "Mine" whatever hash gets broadcast, as soon as it is broadcast.
        let watcher = {
            let (ra, mined) = (ra.clone(), mined.clone());
            tokio::spawn(async move {
                loop {
                    if let Some(raw) = ra.lock().unwrap().first().cloned() {
                        let b = alloy::hex::decode(raw.trim_start_matches("0x")).unwrap();
                        mined.lock().unwrap().insert(format!("{:#x}", alloy::primitives::keccak256(b)), true);
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
        };
        let out = s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await;
        watcher.await.unwrap();
        assert!(matches!(out, SettleOutcome::Confirmed { block: 10, .. }), "{out:?}");
    }

    #[tokio::test]
    async fn a_shallow_receipt_is_not_confirmed() {
        // Mined in block 10 with the tip at 10 = depth 1 < 3 confirmations: still Submitted.
        let ra = std::sync::Arc::new(StdMutex::new(vec![]));
        let url = fake_rpc(Mode::Accept, ra.clone()).await;
        let (reader, mined) = net(vec![url]);
        reader.tip.store(10, std::sync::atomic::Ordering::SeqCst);
        let s = quick(reader.clone());
        let watcher = {
            let (ra, mined) = (ra.clone(), mined.clone());
            tokio::spawn(async move {
                loop {
                    if let Some(raw) = ra.lock().unwrap().first().cloned() {
                        let b = alloy::hex::decode(raw.trim_start_matches("0x")).unwrap();
                        mined.lock().unwrap().insert(format!("{:#x}", alloy::primitives::keccak256(b)), true);
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
        };
        let out = s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await;
        watcher.await.unwrap();
        assert!(matches!(out, SettleOutcome::Submitted { .. }), "shallow receipt must stay submitted: {out:?}");
    }

    #[tokio::test]
    async fn rebroadcast_sends_the_stored_bytes_unchanged_to_every_endpoint() {
        let (ra, rb) = (std::sync::Arc::new(StdMutex::new(vec![])), std::sync::Arc::new(StdMutex::new(vec![])));
        let urls = vec![fake_rpc(Mode::Accept, ra.clone()).await, fake_rpc(Mode::Accept, rb.clone()).await, dead_url().await];
        let (reader, _) = net(urls);
        let s = quick(reader.clone());
        let SettleOutcome::Submitted { raw_tx, .. } = s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await else { panic!() };
        let n = rebroadcast(&reader.send_providers(), &raw_tx, Duration::from_secs(2)).await;
        assert_eq!(n, 2, "two live endpoints accepted, the dead one did not");
        assert_eq!(ra.lock().unwrap().len(), 2);
        assert!(ra.lock().unwrap().iter().all(|r| r.eq_ignore_ascii_case(&raw_tx)), "same bytes, never re-signed");
        assert_eq!(rebroadcast(&reader.send_providers(), "0xzz", Duration::from_secs(1)).await, 0, "garbage is never sent");
    }

    #[tokio::test]
    async fn disagreeing_endpoints_gas_uses_the_max_of_every_answer() {
        // Round 3 item 4: A quotes 100k gas @ 0.1 gwei, B quotes 150k gas @ 0.5 gwei. The single
        // signed tx (sent to BOTH) must carry the max of each: 150k*1.2 = 180k gas and a fee cap
        // of 2 x 0.5 gwei = 1 gwei (under the 2 gwei cap).
        use alloy::consensus::Transaction as _;
        use alloy::eips::eip2718::Decodable2718;
        let (ra, rb) = (std::sync::Arc::new(StdMutex::new(vec![])), std::sync::Arc::new(StdMutex::new(vec![])));
        let urls = vec![fake_rpc(Mode::Quote(100_000, 100_000_000), ra.clone()).await, fake_rpc(Mode::Quote(150_000, 500_000_000), rb.clone()).await];
        let (reader, _) = net(urls);
        let s = quick(reader);
        let out = s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await;
        assert!(matches!(out, SettleOutcome::Submitted { .. }), "{out:?}");
        let a = ra.lock().unwrap().clone();
        assert_eq!(a, rb.lock().unwrap().clone(), "one tx, same bytes everywhere");
        let raw = alloy::hex::decode(a[0].trim_start_matches("0x")).unwrap();
        let tx = alloy::consensus::TxEnvelope::decode_2718(&mut raw.as_slice()).unwrap();
        assert_eq!(tx.gas_limit(), 180_000, "max estimate + 20%");
        assert_eq!(tx.max_fee_per_gas(), 1_000_000_000, "2 x max price");
    }

    #[tokio::test]
    async fn one_endpoint_quoting_above_the_cap_stops_the_send() {
        // The max is taken BEFORE the cap check: one endpoint (honest spike or liar) above the fee
        // cap refuses the whole send (fail closed); nothing is signed or broadcast anywhere.
        let (ra, rb) = (std::sync::Arc::new(StdMutex::new(vec![])), std::sync::Arc::new(StdMutex::new(vec![])));
        let urls = vec![fake_rpc(Mode::Quote(100_000, 100_000_000), ra.clone()).await, fake_rpc(Mode::Quote(100_000, 50_000_000_000), rb.clone()).await];
        let (reader, _) = net(urls);
        let s = quick(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { reason, .. } => assert!(reason.contains("max_fee_per_gas_wei"), "{reason}"),
            other => panic!("want NotSent, got {other:?}"),
        }
        assert!(ra.lock().unwrap().is_empty() && rb.lock().unwrap().is_empty(), "nothing broadcast");
    }

    #[tokio::test]
    async fn one_dead_endpoint_does_not_stop_the_broadcast() {
        let ra = std::sync::Arc::new(StdMutex::new(vec![]));
        let urls = vec![dead_url().await, fake_rpc(Mode::Accept, ra.clone()).await];
        let (reader, _) = net(urls);
        let s = quick(reader);
        let out = s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await;
        assert!(matches!(out, SettleOutcome::Submitted { .. }), "{out:?}");
        assert_eq!(ra.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn every_endpoint_rejecting_is_not_sent() {
        let (ra, rb) = (std::sync::Arc::new(StdMutex::new(vec![])), std::sync::Arc::new(StdMutex::new(vec![])));
        let urls = vec![fake_rpc(Mode::Reject, ra.clone()).await, fake_rpc(Mode::Reject, rb.clone()).await];
        let (reader, _) = net(urls);
        let s = quick(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { reason, .. } => assert!(reason.contains("rejected"), "{reason}"),
            other => panic!("want NotSent, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn rejection_plus_dead_endpoint_is_ambiguous_so_submitted_not_released() {
        // One node said no, the other could not be reached: the tx MAY be out there. It must be
        // tracked (submitted), never reported not_sent (which would release the spend).
        let ra = std::sync::Arc::new(StdMutex::new(vec![]));
        let urls = vec![fake_rpc(Mode::Reject, ra.clone()).await, dead_url().await];
        let (reader, _) = net(urls);
        let s = quick(reader);
        let out = s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await;
        assert!(matches!(out, SettleOutcome::Submitted { .. }), "{out:?}");
    }

    #[tokio::test]
    async fn gas_price_above_cap_signs_nothing() {
        let ra = std::sync::Arc::new(StdMutex::new(vec![]));
        let url = fake_rpc(Mode::GasPrice(50_000_000_000), ra.clone()).await; // 50 gwei > 2 gwei cap
        let (reader, _) = net(vec![url]);
        let s = quick(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { reason, .. } => assert!(reason.contains("max_fee_per_gas_wei"), "{reason}"),
            other => panic!("want NotSent, got {other:?}"),
        }
        assert!(ra.lock().unwrap().is_empty(), "nothing broadcast");
    }

    #[tokio::test]
    async fn gas_limit_above_cap_signs_nothing() {
        let ra = std::sync::Arc::new(StdMutex::new(vec![]));
        let url = fake_rpc(Mode::Accept, ra.clone()).await;
        let (reader, _) = net(vec![url]);
        let s = quick(reader).with_fee_caps(DEFAULT_MAX_FEE_PER_GAS_WEI, 100_000); // estimate*1.2 = 120k
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { reason, .. } => assert!(reason.contains("max_gas_limit"), "{reason}"),
            other => panic!("want NotSent, got {other:?}"),
        }
        assert!(ra.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_send_providers_signs_nothing() {
        let s = settler_for(std::sync::Arc::new(Fixed::ok()));
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { reason, .. } => assert!(reason.contains("no send providers"), "{reason}"),
            other => panic!("want NotSent, got {other:?}"),
        }
    }
}
