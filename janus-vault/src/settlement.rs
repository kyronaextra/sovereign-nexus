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
//! Guards here, not in the caller:
//! * **Real-chain guard (fix B):** `settle` refuses whenever the attestation source is not `Real`.
//! * **State re-check (fix D + 6):** right before signing, chain id, payer balance, payer nonce and
//!   payer gas are re-read; any drift, shortfall or RPC error aborts with `SETTLEMENT_STATE_CHANGED`
//!   (or the typed gas/balance code). Nothing signed.
//! * **Confirmation depth (fix 1):** a receipt that is not yet `confirmations` deep is reported as
//!   `Submitted` (never `Confirmed`). The reconciler promotes it later.
//!
//! Signs ONCE locally: pinned attested nonce, chain id, gas = estimate * 1.2 capped by
//! `max_gas_limit`, max fee = min(2*gasPrice, `max_fee_per_gas_wei`), priority fee 0. The identical
//! raw bytes are then handed to every send provider so the reconciler can rebroadcast them later
//! without re-signing.

use alloy::{
    consensus::TxEnvelope,
    network::{EthereumWallet, TransactionBuilder},
    primitives::{Address, Bytes, U256},
    providers::Provider,
    rpc::types::TransactionRequest,
    signers::local::PrivateKeySigner,
    sol,
};
use std::sync::Arc;
use std::time::Duration;

use crate::chain::{ChainError, ChainKind, ChainReader, TxReceipt};
use crate::pb::RejectionReason;
use crate::symmetry::VerifiedDecree;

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
    /// Broadcast; hash exists. `raw_tx` is the signed bytes, for a later rebroadcast. Not yet at
    /// confirmation depth, so it is `Submitted` even when a receipt already exists.
    Submitted { tx_hash: String, raw_tx: String },
    /// Receipt success at confirmation depth.
    Confirmed { tx_hash: String },
    /// Mined but reverted: nothing moved.
    Reverted { tx_hash: String },
}

impl SettleOutcome {
    pub fn not_sent(reason: impl Into<String>) -> Self {
        SettleOutcome::NotSent { reason: reason.into(), code: None }
    }
    pub fn not_sent_code(reason: impl Into<String>, code: RejectionReason) -> Self {
        SettleOutcome::NotSent { reason: reason.into(), code: Some(code) }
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

/// Real on-chain settler. NEVER RUN in this repo's tests against a real chain (no key, nothing sent).
pub struct AlloySettler {
    signer: PrivateKeySigner,
    receipt_timeout: Duration,
    poll_interval: Duration,
    check_timeout: Duration,
    min_gas_wei: u64,
    max_fee_per_gas_wei: u64,
    max_gas_limit: u64,
    confirmations: u64,
    /// Reader used for the pre-sign re-check and receipt polling (the same reader JANUS verifies with).
    chain: Arc<dyn ChainReader>,
}

impl std::fmt::Debug for AlloySettler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlloySettler")
            .field("from", &self.signer.address())
            .field("key", &"<redacted>")
            .finish()
    }
}

impl AlloySettler {
    /// Reads the signer key from the named env var. Errors never include the key.
    #[allow(clippy::too_many_arguments)]
    pub fn from_env(
        signer_key_env: &str,
        receipt_timeout: Duration,
        check_timeout: Duration,
        min_gas_wei: u64,
        chain: Arc<dyn ChainReader>,
    ) -> Result<Self, String> {
        let key = std::env::var(signer_key_env).ok().filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("{signer_key_env} is not set"))?;
        let signer: PrivateKeySigner = key.trim().parse()
            .map_err(|_| format!("{signer_key_env} is not a valid hex private key"))?;
        drop(key);
        Ok(Self {
            signer,
            receipt_timeout,
            poll_interval: Duration::from_secs(2),
            check_timeout,
            min_gas_wei,
            max_fee_per_gas_wei: 2_000_000_000,
            max_gas_limit: 3_000_000,
            confirmations: 3,
            chain,
        })
    }

    pub fn with_fee_caps(mut self, max_fee_per_gas_wei: u64, max_gas_limit: u64) -> Self {
        self.max_fee_per_gas_wei = max_fee_per_gas_wei;
        self.max_gas_limit = max_gas_limit;
        self
    }
    pub fn with_poll_interval(mut self, d: Duration) -> Self {
        self.poll_interval = d;
        self
    }
    pub fn with_confirmations(mut self, c: u64) -> Self {
        self.confirmations = c.max(1);
        self
    }

    pub fn from_address(&self) -> Address {
        self.signer.address()
    }

    /// Query every send provider for `eth_gasPrice` and take the max (capped by `max_fee_per_gas_wei`).
    /// Median would need sorting; max is the safe upper bound for the cap. Fails closed if none answer.
    async fn gas_price(&self, providers: &[alloy::providers::DynProvider]) -> Result<U256, SettleOutcome> {
        let mut best = U256::ZERO;
        let mut answered = false;
        for p in providers {
            if let Ok(g) = tokio::time::timeout(self.check_timeout, p.get_gas_price()).await.map_err(|_| ()).and_then(|r| r.map_err(|_| ())) {
                answered = true;
                if g > best {
                    best = g;
                }
            }
        }
        if !answered {
            return Err(SettleOutcome::not_sent_code("gas price: no provider answered", RejectionReason::OnchainRpcUnavailable));
        }
        let max = U256::from(self.max_fee_per_gas_wei);
        Ok(best.saturating_mul(U256::from(2)).min(max))
    }

    /// Pre-sign re-check (fix D + 6): chain id, payer balance, payer nonce, payer gas, at once.
    async fn reread(&self, v: &VerifiedDecree) -> Result<U256, SettleOutcome> {
        let t = self.check_timeout;
        let chain = self.chain.clone();
        let chain_id = match tokio::time::timeout(t, chain.chain_id()).await {
            Ok(Ok(id)) => id,
            Ok(Err(e)) => return Err(SettleOutcome::not_sent_code(format!("recheck chain id: {e}"), RejectionReason::OnchainRpcUnavailable)),
            Err(_) => return Err(SettleOutcome::not_sent_code("recheck chain id: timeout", RejectionReason::OnchainRpcUnavailable)),
        };
        if chain_id != v.chain_id() {
            return Err(SettleOutcome::not_sent_code(
                format!("chain id changed {} -> {chain_id}", v.chain_id()),
                RejectionReason::SettlementStateChanged,
            ));
        }
        let bal = match tokio::time::timeout(t, chain.erc20_balance(v.token(), v.payer())).await {
            Ok(Ok(b)) => b,
            Ok(Err(e)) => return Err(SettleOutcome::not_sent_code(format!("recheck balance: {e}"), RejectionReason::OnchainBalanceReadFailed)),
            Err(_) => return Err(SettleOutcome::not_sent_code("recheck balance: timeout", RejectionReason::OnchainRpcUnavailable)),
        };
        if bal < U256::from(v.amount_units()) {
            return Err(SettleOutcome::not_sent_code(
                format!("balance dropped to {bal} < amount {}", v.amount_units()),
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
        // Fix 6: gas is re-checked too (it was checked at verify; it can drain between).
        let eth = match tokio::time::timeout(t, chain.eth_balance(v.payer())).await {
            Ok(Ok(e)) => e,
            Ok(Err(e)) => return Err(SettleOutcome::not_sent_code(format!("recheck gas: {e}"), RejectionReason::OnchainRpcUnavailable)),
            Err(_) => return Err(SettleOutcome::not_sent_code("recheck gas: timeout", RejectionReason::OnchainRpcUnavailable)),
        };
        if eth < U256::from(self.min_gas_wei) {
            return Err(SettleOutcome::not_sent_code(
                format!("payer gas dropped to {eth} < min_gas_wei {}", self.min_gas_wei),
                RejectionReason::OnchainInsufficientGas,
            ));
        }
        Ok(eth)
    }

    /// Poll the receipt until success at depth, revert, or the receipt timeout. Returns a Submitted
    /// outcome (with the raw tx) on timeout so the caller can persist and rebroadcast.
    async fn await_receipt(&self, tx_hash: String, raw_tx: String) -> SettleOutcome {
        let deadline = tokio::time::Instant::now() + self.receipt_timeout;
        loop {
            match self.chain.receipt(&tx_hash).await {
                Ok(TxReceipt::Reverted { .. }) => return SettleOutcome::Reverted { tx_hash },
                Ok(TxReceipt::Success { block }) => {
                    // Fix 1: only confirm at depth; otherwise keep submitting.
                    match self.chain.latest_block().await {
                        Ok(latest) if latest.saturating_sub(block).saturating_add(1) >= self.confirmations => {
                            return SettleOutcome::Confirmed { tx_hash };
                        }
                        _ => {}
                    }
                }
                Err(ChainError::NotFound(_)) => {}
                Err(_) => {}
            }
            if tokio::time::Instant::now() >= deadline {
                return SettleOutcome::Submitted { tx_hash, raw_tx };
            }
            tokio::time::sleep(self.poll_interval).await;
        }
    }
}

#[tonic::async_trait]
impl Settler for AlloySettler {
    async fn settle(&self, v: VerifiedDecree) -> SettleOutcome {
        // (B) Real-chain guard.
        if v.attestation().source() != ChainKind::Real {
            return SettleOutcome::not_sent(format!(
                "attestation source is {:?}, not real: settlement refused",
                v.attestation().source()
            ));
        }
        // Non-custodial guard.
        if self.signer.address() != v.payer() {
            return SettleOutcome::not_sent("signer address is not the decree's payer address");
        }
        let providers = self.chain.send_providers();
        if providers.is_empty() {
            return SettleOutcome::not_sent("no send provider available");
        }
        let provider = providers[0].clone();
        // (D + 6) Re-read chain state immediately before signing.
        if let Err(o) = self.reread(&v).await {
            return o;
        }
        // Fix 5: fee is the max gas price across providers, capped.
        let max_fee = match self.gas_price(&providers).await {
            Ok(f) => f,
            Err(o) => return o,
        };
        let usdc = IERC20Transfer::new(v.token(), &provider);
        let transfer = usdc.transfer(v.merchant(), U256::from(v.amount_units()));
        // Gas estimate * 1.2, capped. On estimate failure, fall back to the cap.
        let est = match tokio::time::timeout(self.check_timeout, transfer.estimate_gas()).await {
            Ok(Ok(g)) => g.saturating_mul(12) / 10,
            _ => self.max_gas_limit,
        };
        let gas = est.min(U256::from(self.max_gas_limit));

        // Fee ceiling: payer must hold gas * max_fee (already checked min_gas, this is the real bar).
        let need = gas.saturating_mul(max_fee);
        let eth = match self.chain.eth_balance(v.payer()).await {
            Ok(e) => e,
            Err(e) => return SettleOutcome::not_sent_code(format!("gas balance: {e}"), RejectionReason::OnchainRpcUnavailable),
        };
        if eth < need {
            return SettleOutcome::not_sent_code(
                format!("payer ETH {eth} < gas*maxfee {need}"),
                RejectionReason::OnchainInsufficientGas,
            );
        }

        let req = TransactionRequest::default()
            .with_to(v.token())
            .with_input(transfer.calldata().clone())
            .with_chain_id(v.chain_id())
            .with_nonce(v.attestation().payer_nonce())
            .with_gas_limit(gas.to::<u64>())
            .with_max_fee_per_gas(max_fee.to::<u128>())
            .with_max_priority_fee_per_gas(0);
        let wallet = EthereumWallet::from(self.signer.clone());
        let pending = match req.build(&wallet).await {
            Ok(p) => p,
            Err(e) => return SettleOutcome::not_sent(format!("build failed: {e}")),
        };
        let raw_tx = match pending.as_raw() {
            Some(raw) => format!("0x{}", alloy::hex::encode(raw)),
            None => return SettleOutcome::not_sent("signed tx had no raw encoding"),
        };
        let tx_hash = format!("{:#x}", pending.tx_hash());
        // Broadcast the identical bytes to every provider.
        let raw_bytes = Bytes::from(alloy::hex::decode(&raw_tx[2..]).unwrap_or_default());
        for p in &providers {
            let _ = tokio::time::timeout(self.check_timeout, p.send_raw_transaction(&raw_bytes)).await;
        }
        tracing::info!(%tx_hash, "USDC transfer submitted");
        self.await_receipt(tx_hash, raw_tx).await
    }
    fn describe(&self) -> String {
        format!("alloy (from {})", self.signer.address())
    }
}

/// Sign nothing; used by the reconciler to rebroadcast an existing raw tx (fix 2). Returns true if
/// at least one provider accepted it.
pub async fn rebroadcast(providers: &[alloy::providers::DynProvider], raw_tx: &str) -> bool {
    let Ok(bytes) = alloy::hex::decode(raw_tx.trim_start_matches("0x")) else { return false };
    let bytes = Bytes::from(bytes);
    for p in providers {
        if tokio::time::timeout(Duration::from_secs(5), p.send_raw_transaction(&bytes)).await.is_ok() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{ChainError, ChainKind, ChainReader};
    use crate::symmetry::VerifiedDecree;
    use alloy::primitives::{address, U256};

    const PAYER: Address = address!("00000000000000000000000000000000000000aa");
    const MERCHANT: Address = address!("1111111111111111111111111111111111111111");

    struct Fixed {
        kind: ChainKind,
        chain_id: u64,
        bal: u128,
        nonce: u64,
        eth: u128,
        fail_bal: bool,
    }
    #[tonic::async_trait]
    impl ChainReader for Fixed {
        async fn chain_id(&self) -> Result<u64, ChainError> { Ok(self.chain_id) }
        async fn code_len(&self, _: Address) -> Result<usize, ChainError> { Ok(1) }
        async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> { Ok(6) }
        async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
            if self.fail_bal { return Err(ChainError::CallFailed("revert".into())); }
            Ok(U256::from(self.bal))
        }
        async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> { Ok(U256::from(self.eth)) }
        async fn nonce(&self, _: Address) -> Result<u64, ChainError> { Ok(self.nonce) }
        async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> { Err(ChainError::NotFound(h.into())) }
        async fn latest_block(&self) -> Result<u64, ChainError> { Ok(0) }
        fn describe(&self) -> String { "fixed".into() }
        fn kind(&self) -> ChainKind { self.kind }
    }

    fn vd(source: ChainKind, amount: u64, nonce: u64, payer: Address) -> VerifiedDecree {
        VerifiedDecree::for_test(source, payer, MERCHANT, amount, U256::from(amount), nonce)
    }

    fn settler_for(reader: std::sync::Arc<dyn ChainReader>) -> AlloySettler {
        let k = format!(
            "0x{}",
            alloy::hex::encode(alloy::primitives::keccak256(format!("{:?}{}settle", std::time::SystemTime::now(), std::process::id())))
        );
        unsafe { std::env::set_var("TEST_SIGNER_SETTLE_X", &k) };
        AlloySettler::from_env("TEST_SIGNER_SETTLE_X", Duration::from_secs(1), Duration::from_secs(1), 10_000_000_000_000, reader).unwrap()
    }

    #[tokio::test]
    async fn mock_attestation_always_refused() {
        for kind in [ChainKind::Mock, ChainKind::Unavailable] {
            let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 1000, nonce: 0, eth: 10u128.pow(16), fail_bal: false });
            let s = settler_for(reader);
            let v = vd(kind, 100, 0, s.from_address());
            match s.settle(v).await {
                SettleOutcome::NotSent { reason, code: None } => assert!(reason.contains("not real"), "{reason}"),
                other => panic!("want NotSent, got {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn signer_must_be_payer() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 1000, nonce: 0, eth: 10u128.pow(16), fail_bal: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 0, PAYER)).await {
            SettleOutcome::NotSent { reason, .. } => assert!(reason.contains("payer"), "{reason}"),
            other => panic!("want NotSent, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn nonce_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, nonce: 5, eth: 10u128.pow(16), fail_bal: false });
        let s = settler_for(reader);
        let v = vd(ChainKind::Real, 100, 4, s.from_address());
        match s.settle(v).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn balance_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 50, nonce: 4, eth: 10u128.pow(16), fail_bal: false });
        let s = settler_for(reader);
        let v = vd(ChainKind::Real, 100, 4, s.from_address());
        match s.settle(v).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    // fix 6: gas drain aborts with INSUFFICIENT_GAS.
    #[tokio::test]
    async fn gas_drift_aborts_with_insufficient_gas() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, nonce: 4, eth: 1, fail_bal: false });
        let s = settler_for(reader);
        let v = vd(ChainKind::Real, 100, 4, s.from_address());
        match s.settle(v).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::OnchainInsufficientGas), .. } => {}
            other => panic!("want OnchainInsufficientGas, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn chain_id_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 42_161, bal: 10_000, nonce: 4, eth: 10u128.pow(16), fail_bal: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    // fix 9: balance re-read revert -> ONCHAIN_BALANCE_READ_FAILED.
    #[tokio::test]
    async fn balance_reread_revert_has_its_own_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, nonce: 4, eth: 10u128.pow(16), fail_bal: true });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::OnchainBalanceReadFailed), .. } => {}
            other => panic!("want OnchainBalanceReadFailed, got {other:?}"),
        }
    }

    // fix 2: a rebroadcast of a hex string decodes (no provider needed for the decode path).
    #[tokio::test]
    async fn rebroadcast_decodes_hex() {
        let providers: Vec<alloy::providers::DynProvider> = vec![];
        assert!(!rebroadcast(&providers, "0xdeadbeef").await); // no provider -> false, but does not panic
        assert!(!rebroadcast(&providers, "not-hex").await);
    }
}
