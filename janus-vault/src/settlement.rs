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
//! * **Same endpoint (fix 6):** the transfer is sent through the provider the reader hands back
//!   (`send_provider`), never a separately built one, so send and re-read can never diverge.

use alloy::{
    network::EthereumWallet,
    primitives::U256,
    providers::{Provider, ProviderBuilder},
    signers::local::PrivateKeySigner,
    sol,
};
use std::time::Duration;

use crate::chain::{ChainKind, ChainReader};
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
    /// Broadcast; hash exists but no successful receipt yet.
    Submitted { tx_hash: String },
    /// Receipt received with status = success.
    Confirmed { tx_hash: String },
    /// Mined but reverted: nothing moved, but the hash is real and must be reported.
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

/// Real on-chain settler. NEVER RUN in this repo's tests (no key, nothing sent).
pub struct AlloySettler {
    signer: PrivateKeySigner,
    receipt_timeout: Duration,
    check_timeout: Duration,
    /// Gas floor the pre-sign re-check enforces. Copied from `JanusConfig::min_gas_wei`.
    min_gas_wei: u64,
    /// Reader used for the pre-sign re-check *and* for the send provider. `serve` wires the same
    /// reader JANUS verifies with.
    chain: std::sync::Arc<dyn ChainReader>,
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
    /// `chain` is used for the pre-sign re-check and the send provider.
    pub fn from_env(
        signer_key_env: &str,
        receipt_timeout: Duration,
        check_timeout: Duration,
        min_gas_wei: u64,
        chain: std::sync::Arc<dyn ChainReader>,
    ) -> Result<Self, String> {
        let key = std::env::var(signer_key_env).ok().filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("{signer_key_env} is not set"))?;
        let signer: PrivateKeySigner = key.trim().parse()
            .map_err(|_| format!("{signer_key_env} is not a valid hex private key"))?;
        drop(key);
        Ok(Self { signer, receipt_timeout, check_timeout, min_gas_wei, chain })
    }

    pub fn from_address(&self) -> alloy::primitives::Address {
        self.signer.address()
    }

    async fn reread(&self, v: &VerifiedDecree) -> Result<(), SettleOutcome> {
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
        Ok(())
    }
}

#[tonic::async_trait]
impl Settler for AlloySettler {
    async fn settle(&self, v: VerifiedDecree) -> SettleOutcome {
        // (B) Real-chain guard: never sign against a mock/unavailable attestation.
        if v.attestation().source() != ChainKind::Real {
            return SettleOutcome::not_sent(format!(
                "attestation source is {:?}, not real: settlement refused",
                v.attestation().source()
            ));
        }
        // Non-custodial guard: only ever sign from the user's own address named in the decree.
        if self.signer.address() != v.payer() {
            return SettleOutcome::not_sent("signer address is not the decree's payer address");
        }
        // (D + 6) Re-read chain state immediately before signing; abort on any drift.
        if let Err(o) = self.reread(&v).await {
            return o;
        }
        // Send provider comes from the reader, so send and re-read hit the same endpoint(s).
        let Some(provider) = self.chain.send_provider() else {
            return SettleOutcome::not_sent("reader has no send provider");
        };
        let provider = ProviderBuilder::new().wallet(EthereumWallet::from(self.signer.clone())).provider(provider);

        // Re-assert the chain the on-chain check attested to, at send time.
        match provider.get_chain_id().await {
            Ok(id) if id == v.chain_id() => {}
            Ok(id) => return SettleOutcome::not_sent(format!("RPC chain {id} != attested chain {}", v.chain_id())),
            Err(e) => return SettleOutcome::not_sent(format!("RPC error: {e}")),
        }

        let usdc = IERC20Transfer::new(v.token(), &provider);
        // Pin the nonce JANUS observed: if the payer's state moved since the check, this tx cannot
        // silently land on top of it.
        let call = usdc.transfer(v.merchant(), U256::from(v.amount_units())).nonce(v.attestation().payer_nonce());
        let pending = match call.send().await {
            Ok(p) => p,
            Err(e) => return SettleOutcome::not_sent(format!("send failed: {e}")),
        };
        let tx_hash = format!("{:#x}", pending.tx_hash());
        tracing::info!(%tx_hash, "USDC transfer submitted");
        match tokio::time::timeout(self.receipt_timeout, pending.get_receipt()).await {
            Ok(Ok(r)) if r.status() => SettleOutcome::Confirmed { tx_hash },
            Ok(Ok(_)) => SettleOutcome::Reverted { tx_hash },
            _ => SettleOutcome::Submitted { tx_hash },
        }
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

    struct Fixed {
        kind: ChainKind,
        chain_id: u64,
        bal: u128,
        gas: u128,
        nonce: u64,
        fail: bool,
    }
    #[tonic::async_trait]
    impl ChainReader for Fixed {
        async fn chain_id(&self) -> Result<u64, ChainError> { Ok(self.chain_id) }
        async fn code_len(&self, _: Address) -> Result<usize, ChainError> { Ok(1) }
        async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> { Ok(6) }
        async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
            if self.fail { return Err(ChainError::Unavailable("node down".into())); }
            Ok(U256::from(self.bal))
        }
        async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> { Ok(U256::from(self.gas)) }
        async fn nonce(&self, _: Address) -> Result<u64, ChainError> { Ok(self.nonce) }
        async fn receipt(&self, _: &str) -> Result<crate::chain::TxReceipt, ChainError> { Err(ChainError::NotFound("x".into())) }
        fn send_provider(&self) -> Option<alloy::providers::DynProvider> { None }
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
        unsafe { std::env::set_var("TEST_KEY_SETTLE_X", &k); }
        AlloySettler::from_env("TEST_KEY_SETTLE_X", Duration::from_secs(1), Duration::from_secs(1), 10_000_000_000_000, reader).unwrap()
    }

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
    async fn nonce_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, gas: 10u128.pow(15), nonce: 5, fail: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn balance_drift_aborts_with_typed_code() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 50, gas: 10u128.pow(15), nonce: 4, fail: false });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::SettlementStateChanged), .. } => {}
            other => panic!("want SettlementStateChanged, got {other:?}"),
        }
    }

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

    #[tokio::test]
    async fn recheck_rpc_failure_fails_closed() {
        let reader = std::sync::Arc::new(Fixed { kind: ChainKind::Real, chain_id: 421_614, bal: 10_000, gas: 10u128.pow(15), nonce: 4, fail: true });
        let s = settler_for(reader);
        match s.settle(vd(ChainKind::Real, 100, 4, s.from_address())).await {
            SettleOutcome::NotSent { code: Some(RejectionReason::OnchainRpcUnavailable), .. } => {}
            other => panic!("want OnchainRpcUnavailable, got {other:?}"),
        }
    }
}
