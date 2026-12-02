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

use alloy::{
    network::EthereumWallet,
    primitives::U256,
    providers::{Provider, ProviderBuilder},
    signers::local::PrivateKeySigner,
    sol,
};
use std::time::Duration;

use crate::symmetry::VerifiedDecree;

sol! {
    #[sol(rpc)]
    interface IERC20Transfer {
        function transfer(address to, uint256 amount) external returns (bool);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettleOutcome {
    /// Nothing broadcast. No tx hash exists.
    NotSent { reason: String },
    /// Broadcast; hash exists but no successful receipt yet.
    Submitted { tx_hash: String },
    /// Receipt received with status = success.
    Confirmed { tx_hash: String },
    /// Mined but reverted: nothing moved.
    Reverted { tx_hash: String },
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
        SettleOutcome::NotSent { reason: self.reason.clone() }
    }
    fn describe(&self) -> String {
        format!("disabled ({})", self.reason)
    }
}

/// Real on-chain settler. NEVER RUN in this repo's tests (no key, nothing sent).
pub struct AlloySettler {
    signer: PrivateKeySigner,
    rpc_url: String,
    receipt_timeout: Duration,
}

impl std::fmt::Debug for AlloySettler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlloySettler").field("from", &self.signer.address()).field("key", &"<redacted>").finish()
    }
}

impl AlloySettler {
    /// Reads RPC URL and signer key from the named env vars. Errors never include the key.
    pub fn from_env(rpc_url_env: &str, signer_key_env: &str, receipt_timeout: Duration) -> Result<Self, String> {
        let rpc_url = std::env::var(rpc_url_env).ok().filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("{rpc_url_env} is not set"))?;
        let key = std::env::var(signer_key_env).ok().filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("{signer_key_env} is not set"))?;
        let signer: PrivateKeySigner = key.trim().parse()
            .map_err(|_| format!("{signer_key_env} is not a valid hex private key"))?;
        drop(key);
        Ok(Self { signer, rpc_url, receipt_timeout })
    }

    pub fn from_address(&self) -> alloy::primitives::Address {
        self.signer.address()
    }
}

#[tonic::async_trait]
impl Settler for AlloySettler {
    async fn settle(&self, v: VerifiedDecree) -> SettleOutcome {
        // Non-custodial guard: only ever sign from the user's own address named in the decree.
        if self.signer.address() != v.payer() {
            return SettleOutcome::NotSent { reason: "signer address is not the decree's payer address".into() };
        }
        let url = match self.rpc_url.parse() {
            Ok(u) => u,
            Err(_) => return SettleOutcome::NotSent { reason: "RPC URL is invalid".into() },
        };
        let provider = ProviderBuilder::new().wallet(EthereumWallet::from(self.signer.clone())).connect_http(url);

        // Re-assert the chain the on-chain check attested to, at send time.
        match provider.get_chain_id().await {
            Ok(id) if id == v.chain_id() => {}
            Ok(id) => return SettleOutcome::NotSent { reason: format!("RPC chain {id} != attested chain {}", v.chain_id()) },
            Err(e) => return SettleOutcome::NotSent { reason: format!("RPC error: {e}") },
        }

        let usdc = IERC20Transfer::new(v.token(), &provider);
        // Pin the nonce JANUS observed: if the payer's state moved since the check, this tx cannot
        // silently land on top of it.
        let call = usdc.transfer(v.merchant(), U256::from(v.amount_units())).nonce(v.attestation().payer_nonce());
        let pending = match call.send().await {
            Ok(p) => p,
            Err(e) => return SettleOutcome::NotSent { reason: format!("send failed: {e}") },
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
