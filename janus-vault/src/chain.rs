//! JANUS's OWN view of the chain. Read-only except for [`ChainReader::send_provider`], which the
//! settler borrows only after `symmetry::verify` has run. Used by `symmetry::verify` for the
//! mandatory independent on-chain check and by the reconciler.
//!
//! * [`AlloyChainReader`]: real JSON-RPC (alloy).
//! * [`QuorumChainReader`]: N real readers; every read needs k identical answers.
//! * [`UnavailableChain`]: used when no RPC is configured, so every proposal fails closed.
//! * [`MockChain`]: deterministic in-memory chain for unit tests and the stress scripts.

use alloy::primitives::{Address, U256};
use alloy::providers::{DynProvider, Provider, ProviderBuilder};
use alloy::sol;
use serde::Deserialize;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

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
    /// The node answered, and there is no such transaction (reconciler only).
    #[error("not found: {0}")]
    NotFound(String),
}

/// Receipt of a mined transaction as JANUS sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxReceipt {
    /// Mined with receipt status = success.
    Success,
    /// Mined with receipt status = failure (reverted).
    Reverted,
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
    /// Mined receipt for `tx_hash` (0x-prefixed hex). `NotFound` when the node has no such tx.
    async fn receipt(&self, tx_hash: &str) -> Result<TxReceipt, ChainError>;
    /// A provider suitable for *sending*, backed by the same endpoint(s) the reads used.
    /// `None` for readers that cannot send (mock, unavailable).
    fn send_provider(&self) -> Option<DynProvider>;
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
    async fn receipt(&self, tx_hash: &str) -> Result<TxReceipt, ChainError> {
        use alloy::primitives::B256;
        let h: B256 = tx_hash.trim().parse().map_err(|_| ChainError::NotFound(tx_hash.into()))?;
        match self.provider.get_transaction_receipt(h).await {
            Ok(Some(r)) if r.status() => Ok(TxReceipt::Success),
            Ok(Some(_)) => Ok(TxReceipt::Reverted),
            Ok(None) => Err(ChainError::NotFound(tx_hash.into())),
            Err(e) => Err(transport(e)),
        }
    }
    fn send_provider(&self) -> Option<DynProvider> {
        Some(self.provider.clone())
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
    async fn receipt(&self, _: &str) -> Result<TxReceipt, ChainError> {
        Err(ChainError::Unavailable(self.reason.clone()))
    }
    fn send_provider(&self) -> Option<DynProvider> {
        None
    }
    fn describe(&self) -> String {
        format!("unavailable ({})", self.reason)
    }
    fn kind(&self) -> ChainKind {
        ChainKind::Unavailable
    }
}

// ------------------------------------------------------------------------------------------

/// N real readers. Every read needs at least `quorum` identical answers or it fails closed as
/// `Unavailable`. When the answers disagree, the first value with a quorum wins; ties fail.
pub struct QuorumChainReader {
    readers: Vec<Arc<dyn ChainReader>>,
    quorum: usize,
}

impl QuorumChainReader {
    pub fn new(readers: Vec<Arc<dyn ChainReader>>, quorum: usize) -> Result<Self, String> {
        if readers.is_empty() {
            return Err("quorum needs at least one reader".into());
        }
        if quorum == 0 || quorum > readers.len() {
            return Err(format!("quorum {quorum} must be 1..={}", readers.len()));
        }
        Ok(Self { readers, quorum })
    }

    /// Run one read against every reader in parallel and return the value `quorum` readers agree on.
    /// A reader that errors is dropped; if fewer than `quorum` succeed, or the successful answers
    /// split so no value reaches quorum, this fails closed.
    async fn vote<T, F, Fut>(&self, what: &str, f: F) -> Result<T, ChainError>
    where
        T: Eq + Clone,
        F: Fn(Arc<dyn ChainReader>) -> Fut + Send + Sync + Clone,
        Fut: std::future::Future<Output = Result<T, ChainError>> + Send,
    {
        let mut futs = Vec::with_capacity(self.readers.len());
        for r in &self.readers {
            futs.push(f(r.clone()));
        }
        let results = futures::future::join_all(futs).await;
        let mut values: Vec<T> = Vec::new();
        let mut last_err: Option<ChainError> = None;
        for r in results {
            match r {
                Ok(v) => values.push(v),
                Err(e) => last_err = Some(e),
            }
        }
        if values.len() < self.quorum {
            let why = last_err.map(|e| e.to_string()).unwrap_or_else(|| "not enough readers".into());
            return Err(ChainError::Unavailable(format!("{what}: only {} of {} readers answered ({why})", values.len(), self.readers.len())));
        }
        // Count identical answers; the first to reach quorum wins.
        for v in &values {
            if values.iter().filter(|x| *x == v).count() >= self.quorum {
                return Ok(v.clone());
            }
        }
        Err(ChainError::Unavailable(format!("{what}: no value reached quorum {}", self.quorum)))
    }
}

#[tonic::async_trait]
impl ChainReader for QuorumChainReader {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        self.vote("chain_id", |r| async move { r.chain_id().await }).await
    }
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
        self.vote("code_len", move |r| async move { r.code_len(a).await }).await
    }
    async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> {
        self.vote("decimals", move |r| async move { r.erc20_decimals(t).await }).await
    }
    async fn erc20_balance(&self, t: Address, o: Address) -> Result<U256, ChainError> {
        self.vote("balance", move |r| async move { r.erc20_balance(t, o).await }).await
    }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
        self.vote("eth_balance", move |r| async move { r.eth_balance(a).await }).await
    }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.vote("nonce", move |r| async move { r.nonce(a).await }).await
    }
    async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> {
        let h = h.to_string();
        // `receipt` errors `NotFound` legitimately; only agreement on Success/Reverted counts.
        let mut futs = Vec::with_capacity(self.readers.len());
        for r in &self.readers {
            let h = h.clone();
            futs.push(async move { r.receipt(&h).await });
        }
        let results = futures::future::join_all(futs).await;
        let mut values: Vec<TxReceipt> = Vec::new();
        let mut saw_not_found = false;
        for r in results {
            match r {
                Ok(v) => values.push(v),
                Err(ChainError::NotFound(_)) => saw_not_found = true,
                Err(_) => {}
            }
        }
        for v in &values {
            if values.iter().filter(|x| *x == v).count() >= self.quorum {
                return Ok(*v);
            }
        }
        if values.is_empty() && saw_not_found && self.quorum == 1 {
            return Err(ChainError::NotFound(h));
        }
        Err(ChainError::Unavailable(format!("receipt: no quorum on {h}")))
    }
    fn send_provider(&self) -> Option<DynProvider> {
        self.readers.iter().find_map(|r| r.send_provider())
    }
    fn describe(&self) -> String {
        format!("quorum {}/{} [{}]", self.quorum, self.readers.len(), self.readers.iter().map(|r| r.describe()).collect::<Vec<_>>().join(", "))
    }
    fn kind(&self) -> ChainKind {
        if self.readers.iter().all(|r| r.kind() == ChainKind::Real) {
            ChainKind::Real
        } else if self.readers.iter().any(|r| r.kind() == ChainKind::Mock) {
            ChainKind::Mock
        } else {
            ChainKind::Unavailable
        }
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
    /// tx_hash -> receipt
    pub receipts: HashMap<String, TxReceipt>,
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
    pub receipts: HashMap<String, bool>,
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
        for (k, v) in s.receipts {
            m.receipts.insert(k, if v { TxReceipt::Success } else { TxReceipt::Reverted });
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
    async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> {
        self.tick()?;
        self.receipts.get(h).copied().ok_or_else(|| ChainError::NotFound(h.into()))
    }
    fn send_provider(&self) -> Option<DynProvider> {
        None
    }
    fn describe(&self) -> String {
        format!("mock chain {}", self.chain_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(chain_id: u64, kind: ChainKind) -> Arc<dyn ChainReader> {
        // Small wrapper so tests can vary the kind without needing a full AlloyChainReader.
        struct K(u64, ChainKind);
        #[tonic::async_trait]
        impl ChainReader for K {
            async fn chain_id(&self) -> Result<u64, ChainError> { Ok(self.0) }
            async fn code_len(&self, _: Address) -> Result<usize, ChainError> { Ok(1) }
            async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> { Ok(6) }
            async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> { Ok(U256::from(1u64)) }
            async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> { Ok(U256::from(1u64)) }
            async fn nonce(&self, _: Address) -> Result<u64, ChainError> { Ok(0) }
            async fn receipt(&self, _: &str) -> Result<TxReceipt, ChainError> { Err(ChainError::NotFound("x".into())) }
            fn send_provider(&self) -> Option<DynProvider> { None }
            fn describe(&self) -> String { format!("k{}", self.0) }
            fn kind(&self) -> ChainKind { self.1 }
        }
        Arc::new(K(chain_id, kind))
    }

    #[tokio::test]
    async fn quorum_agrees() {
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Real)], 2).unwrap();
        assert_eq!(q.chain_id().await.unwrap(), 1);
        assert_eq!(q.kind(), ChainKind::Real);
    }

    #[tokio::test]
    async fn quorum_disagreement_fails_closed() {
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(2, ChainKind::Real)], 2).unwrap();
        assert!(matches!(q.chain_id().await, Err(ChainError::Unavailable(_))));
        // kind is still Real: the reader is real, only this answer split.
        assert_eq!(q.kind(), ChainKind::Real);
    }

    #[tokio::test]
    async fn quorum_majority_with_one_lie() {
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Real), reader(2, ChainKind::Real)], 2).unwrap();
        assert_eq!(q.chain_id().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn quorum_kind_downgrades_on_any_mock() {
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Mock)], 1).unwrap();
        assert_eq!(q.kind(), ChainKind::Mock);
    }

    #[tokio::test]
    async fn quorum_validates_parameters() {
        assert!(QuorumChainReader::new(vec![], 1).is_err());
        assert!(QuorumChainReader::new(vec![reader(1, ChainKind::Real)], 0).is_err());
        assert!(QuorumChainReader::new(vec![reader(1, ChainKind::Real)], 2).is_err());
    }

    #[tokio::test]
    async fn quorum_too_few_answers_fails() {
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Real)], 2).unwrap();
        // Only one reader can answer a call the other does not have; simulate with a poisoned reader.
        struct Bad;
        #[tonic::async_trait]
        impl ChainReader for Bad {
            async fn chain_id(&self) -> Result<u64, ChainError> { Err(ChainError::Unavailable("dead".into())) }
            async fn code_len(&self, _: Address) -> Result<usize, ChainError> { Ok(1) }
            async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> { Ok(6) }
            async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> { Ok(U256::from(1u64)) }
            async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> { Ok(U256::from(1u64)) }
            async fn nonce(&self, _: Address) -> Result<u64, ChainError> { Ok(0) }
            async fn receipt(&self, _: &str) -> Result<TxReceipt, ChainError> { Err(ChainError::NotFound("x".into())) }
            fn send_provider(&self) -> Option<DynProvider> { None }
            fn describe(&self) -> String { "bad".into() }
        }
        let q2 = QuorumChainReader::new(vec![reader(1, ChainKind::Real), Arc::new(Bad)], 2).unwrap();
        assert!(matches!(q2.chain_id().await, Err(ChainError::Unavailable(_))));
    }
}
