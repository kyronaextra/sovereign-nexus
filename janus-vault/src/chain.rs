//! JANUS's OWN view of the chain. Read-only. Used by `symmetry::verify` for the mandatory
//! independent on-chain check. Nothing here signs or sends.
//!
//! * [`AlloyChainReader`]: real JSON-RPC (alloy, read-only provider, no wallet).
//! * [`UnavailableChain`]: used when no RPC is configured, so every proposal fails closed.
//! * [`MockChain`]: deterministic in-memory chain for unit tests and the stress scripts.

use alloy::primitives::{Address, U256};
use alloy::providers::{DynProvider, Provider, ProviderBuilder};
use alloy::sol;
use serde::Deserialize;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};

sol! {
    #[sol(rpc)]
    interface IERC20Read {
        function decimals() external view returns (uint8);
        function balanceOf(address owner) external view returns (uint256);
    }
}

/// What kind of reader answered. Baked into the attestation so settlement can refuse a mock
/// regardless of who called `verify`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainKind {
    Real,
    Mock,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChainError {
    /// Could not reach / talk to the node. Always fails closed as ONCHAIN_RPC_UNAVAILABLE.
    #[error("rpc unavailable: {0}")]
    Unavailable(String),
    /// The node answered but the call reverted / returned no data (e.g. no contract there).
    #[error("call failed: {0}")]
    CallFailed(String),
}

#[tonic::async_trait]
pub trait ChainReader: Send + Sync {
    async fn chain_id(&self) -> Result<u64, ChainError>;
    /// Length of deployed bytecode at `a` (0 = no contract / EOA).
    async fn code_len(&self, a: Address) -> Result<usize, ChainError>;
    async fn erc20_decimals(&self, token: Address) -> Result<u8, ChainError>;
    async fn erc20_balance(&self, token: Address, owner: Address) -> Result<U256, ChainError>;
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError>;
    /// Pending transaction count of `a`.
    async fn nonce(&self, a: Address) -> Result<u64, ChainError>;
    fn describe(&self) -> String;
    /// What kind of reader this is. Default `Mock` (safe: only `AlloyChainReader` says `Real`).
    fn kind(&self) -> ChainKind {
        ChainKind::Mock
    }
    /// True only for a real RPC. Kept for call sites that predate `kind`.
    fn is_real(&self) -> bool {
        self.kind() == ChainKind::Real
    }
}

// ------------------------------------------------------------------------------------------

pub struct AlloyChainReader {
    provider: DynProvider,
}

impl AlloyChainReader {
    pub fn from_url(url: &str) -> Result<Self, String> {
        let u = url.trim().parse().map_err(|_| "RPC URL is invalid".to_string())?;
        let provider = ProviderBuilder::new().disable_recommended_fillers().connect_http(u).erased();
        Ok(Self { provider })
    }

    pub fn from_env(var: &str) -> Result<Self, String> {
        let url = std::env::var(var).ok().filter(|v| !v.trim().is_empty()).ok_or_else(|| format!("{var} is not set"))?;
        Self::from_url(&url)
    }
}

fn transport<E: std::fmt::Display>(e: E) -> ChainError {
    ChainError::Unavailable(e.to_string())
}

fn call_err(e: alloy::contract::Error) -> ChainError {
    use alloy::contract::Error as E;
    match e {
        E::TransportError(t) if t.is_error_resp() => ChainError::CallFailed(t.to_string()),
        E::TransportError(t) => ChainError::Unavailable(t.to_string()),
        other => ChainError::CallFailed(other.to_string()),
    }
}

#[tonic::async_trait]
impl ChainReader for AlloyChainReader {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        self.provider.get_chain_id().await.map_err(transport)
    }
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
        self.provider.get_code_at(a).await.map(|c| c.len()).map_err(transport)
    }
    async fn erc20_decimals(&self, token: Address) -> Result<u8, ChainError> {
        IERC20Read::new(token, &self.provider).decimals().call().await.map_err(call_err)
    }
    async fn erc20_balance(&self, token: Address, owner: Address) -> Result<U256, ChainError> {
        IERC20Read::new(token, &self.provider).balanceOf(owner).call().await.map_err(call_err)
    }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
        self.provider.get_balance(a).await.map_err(transport)
    }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.provider.get_transaction_count(a).pending().await.map_err(transport)
    }
    fn describe(&self) -> String {
        "alloy json-rpc (read-only)".into()
    }
    fn kind(&self) -> ChainKind {
        ChainKind::Real
    }
}

// ------------------------------------------------------------------------------------------

pub struct UnavailableChain {
    pub reason: String,
}

#[tonic::async_trait]
impl ChainReader for UnavailableChain {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        Err(ChainError::Unavailable(self.reason.clone()))
    }
    async fn code_len(&self, _: Address) -> Result<usize, ChainError> {
        Err(ChainError::Unavailable(self.reason.clone()))
    }
    async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> {
        Err(ChainError::Unavailable(self.reason.clone()))
    }
    async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
        Err(ChainError::Unavailable(self.reason.clone()))
    }
    async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> {
        Err(ChainError::Unavailable(self.reason.clone()))
    }
    async fn nonce(&self, _: Address) -> Result<u64, ChainError> {
        Err(ChainError::Unavailable(self.reason.clone()))
    }
    fn describe(&self) -> String {
        format!("unavailable ({})", self.reason)
    }
    fn kind(&self) -> ChainKind {
        ChainKind::Unavailable
    }
}

// ------------------------------------------------------------------------------------------

/// Deterministic mock chain. TEST ONLY: JANUS refuses to settle when the attestation source is not Real.
#[derive(Debug, Default)]
pub struct MockChain {
    pub chain_id: u64,
    pub code_len: HashMap<Address, usize>,
    pub decimals: HashMap<Address, u8>,
    /// (token, owner) -> balance
    pub token_balances: HashMap<(Address, Address), U256>,
    pub eth: HashMap<Address, U256>,
    pub nonces: HashMap<Address, u64>,
    /// When set, every call fails with this error (simulates a dead / lying RPC).
    pub fail_all: Option<ChainError>,
    /// Number of RPC calls answered (lets tests prove the check really ran).
    pub calls: AtomicUsize,
}

/// JSON form used by the stress scripts (test-suite/symmetry-tests/lib/forge.py writes it).
#[derive(Debug, Deserialize)]
pub struct MockChainSpec {
    pub chain_id: u64,
    #[serde(default)]
    pub contracts: HashMap<String, usize>,
    #[serde(default)]
    pub decimals: HashMap<String, u8>,
    /// "token:owner" -> decimal string
    #[serde(default)]
    pub token_balances: HashMap<String, String>,
    #[serde(default)]
    pub eth_wei: HashMap<String, String>,
    #[serde(default)]
    pub nonces: HashMap<String, u64>,
    #[serde(default)]
    pub rpc_down: bool,
}

fn a(s: &str) -> Result<Address, String> {
    Address::from_str(s.trim()).map_err(|e| format!("bad address {s}: {e}"))
}
fn u(s: &str) -> Result<U256, String> {
    U256::from_str(s.trim()).map_err(|e| format!("bad number {s}: {e}"))
}

impl MockChain {
    pub fn from_spec(s: MockChainSpec) -> Result<Self, String> {
        let mut m = MockChain { chain_id: s.chain_id, ..Default::default() };
        for (k, v) in s.contracts {
            m.code_len.insert(a(&k)?, v);
        }
        for (k, v) in s.decimals {
            m.decimals.insert(a(&k)?, v);
        }
        for (k, v) in s.token_balances {
            let (t, o) = k.split_once(':').ok_or("token_balances key must be token:owner")?;
            m.token_balances.insert((a(t)?, a(o)?), u(&v)?);
        }
        for (k, v) in s.eth_wei {
            m.eth.insert(a(&k)?, u(&v)?);
        }
        for (k, v) in s.nonces {
            m.nonces.insert(a(&k)?, v);
        }
        if s.rpc_down {
            m.fail_all = Some(ChainError::Unavailable("mock rpc down".into()));
        }
        Ok(m)
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        Self::from_spec(serde_json::from_str(json).map_err(|e| e.to_string())?)
    }

    fn tick(&self) -> Result<(), ChainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match &self.fail_all {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }
}

#[tonic::async_trait]
impl ChainReader for MockChain {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        self.tick()?;
        Ok(self.chain_id)
    }
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
        self.tick()?;
        Ok(*self.code_len.get(&a).unwrap_or(&0))
    }
    async fn erc20_decimals(&self, token: Address) -> Result<u8, ChainError> {
        self.tick()?;
        if self.code_len.get(&token).copied().unwrap_or(0) == 0 {
            return Err(ChainError::CallFailed("no contract code".into()));
        }
        self.decimals.get(&token).copied().ok_or_else(|| ChainError::CallFailed("decimals() reverted".into()))
    }
    async fn erc20_balance(&self, token: Address, owner: Address) -> Result<U256, ChainError> {
        self.tick()?;
        if self.code_len.get(&token).copied().unwrap_or(0) == 0 {
            return Err(ChainError::CallFailed("no contract code".into()));
        }
        Ok(self.token_balances.get(&(token, owner)).copied().unwrap_or(U256::ZERO))
    }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
        self.tick()?;
        Ok(self.eth.get(&a).copied().unwrap_or(U256::ZERO))
    }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.tick()?;
        Ok(*self.nonces.get(&a).unwrap_or(&0))
    }
    fn describe(&self) -> String {
        format!("mock chain {}", self.chain_id)
    }
}
