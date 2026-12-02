//! JANUS's OWN view of the chain. Read-only except for [`ChainReader::send_providers`], which the
//! settler uses (to broadcast one already-signed tx) only after `symmetry::verify` has run. Used by `symmetry::verify` for the
//! mandatory independent on-chain check and by the reconciler.
//!
//! * [`AlloyChainReader`]: real JSON-RPC (alloy).
//! * [`QuorumChainReader`]: N real readers; every read needs k identical answers.
//! * [`UnavailableChain`]: used when no RPC is configured, so every proposal fails closed.
//! * [`MockChain`]: deterministic in-memory chain for unit tests and the stress scripts.

use alloy::primitives::{Address, B256, U256};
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

    #[sol(rpc)]
    interface IEIP712 {
        function DOMAIN_SEPARATOR() external view returns (bytes32);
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

/// Receipt of a mined transaction as JANUS sees it, with the block it was mined in. The block is
/// part of equality, so quorum readers that saw the tx in DIFFERENT blocks (a reorg in progress)
/// do not agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxReceipt {
    /// Mined with receipt status = success.
    Success { block: u64 },
    /// Mined with receipt status = failure (reverted).
    Reverted { block: u64 },
}

impl TxReceipt {
    pub fn block(&self) -> u64 {
        match *self {
            TxReceipt::Success { block } | TxReceipt::Reverted { block } => block,
        }
    }
}

/// True when a tx mined in `block` has at least `confirmations` blocks on top of it, counting its
/// own block (so `confirmations = 1` means "mined"). A `latest` below `block` (a lagging node) is
/// never deep.
pub fn is_deep(block: u64, latest: u64, confirmations: u64) -> bool {
    latest >= block && latest - block + 1 >= confirmations.max(1)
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
    /// Transaction count of `a` in the latest MINED block (excludes the mempool). Used by the
    /// reconciler: once this is past a stuck tx's nonce and the tx has no receipt, that tx can
    /// never be mined. Default: unsupported, which the reconciler treats as "do not release".
    async fn mined_nonce(&self, _a: Address) -> Result<u64, ChainError> {
        Err(ChainError::Unavailable("mined_nonce not supported by this reader".into()))
    }
    /// Latest block number. Used for confirmation depth and the reorg window. Default:
    /// unsupported, which keeps every part SUBMITTED (never confirmed, never released).
    async fn latest_block(&self) -> Result<u64, ChainError> {
        Err(ChainError::Unavailable("latest_block not supported by this reader".into()))
    }
    /// Providers for *broadcasting* a signed tx: every real endpoint behind this reader, so the
    /// same raw tx goes to all of them. Empty for readers that cannot send (mock, unavailable).
    fn send_providers(&self) -> Vec<DynProvider> {
        Vec::new()
    }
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

    /// On-chain `DOMAIN_SEPARATOR()` of an EIP-712 token, if the contract implements it.
    /// Used by `probe` to check the allowlist's EIP-712 name/version against the live contract.
    /// A revert (the token has no such function) is `Ok(None)`, not an error.
    pub async fn eip712_domain_separator(&self, token: Address) -> Result<Option<B256>, ChainError> {
        let c = IEIP712::new(token, &self.provider);
        match c.DOMAIN_SEPARATOR().call().await {
            Ok(sep) => Ok(Some(sep)),
            Err(_) => Ok(None),
        }
    }
}

/// Replace every `http(s)://...` / `ws(s)://...` token with `<rpc-url>`. RPC URLs often embed an
/// API key, and transport errors (reqwest) quote the URL; these messages end up in receipts and
/// logs, so every chain error is redacted at the source.
pub fn redact_urls(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let next = ["https://", "http://", "wss://", "ws://"].iter().filter_map(|p| rest.find(p)).min();
        match next {
            None => {
                out.push_str(rest);
                return out;
            }
            Some(i) => {
                out.push_str(&rest[..i]);
                out.push_str("<rpc-url>");
                let tail = &rest[i..];
                let end = tail.find(|c: char| c.is_whitespace() || matches!(c, ')' | '"' | '\'' | ',' | '>')).unwrap_or(tail.len());
                rest = &tail[end..];
            }
        }
    }
}

fn transport<E: std::fmt::Display>(e: E) -> ChainError {
    ChainError::Unavailable(redact_urls(&e.to_string()))
}

fn call_err(e: alloy::contract::Error) -> ChainError {
    use alloy::contract::Error as E;
    match e {
        E::TransportError(t) if t.is_error_resp() => ChainError::CallFailed(redact_urls(&t.to_string())),
        E::TransportError(t) => ChainError::Unavailable(redact_urls(&t.to_string())),
        other => ChainError::CallFailed(redact_urls(&other.to_string())),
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
        // A malformed hash is a CallFailed, never NotFound: NotFound can lead to a release.
        let h: B256 = tx_hash.trim().parse().map_err(|_| ChainError::CallFailed(format!("malformed tx hash {tx_hash}")))?;
        match self.provider.get_transaction_receipt(h).await {
            // A receipt without a block number (pending) is treated as not mined.
            Ok(Some(r)) => match r.block_number {
                Some(block) if r.status() => Ok(TxReceipt::Success { block }),
                Some(block) => Ok(TxReceipt::Reverted { block }),
                None => Err(ChainError::NotFound(tx_hash.into())),
            },
            Ok(None) => Err(ChainError::NotFound(tx_hash.into())),
            Err(e) => Err(transport(e)),
        }
    }
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.provider.get_transaction_count(a).latest().await.map_err(transport)
    }
    async fn latest_block(&self) -> Result<u64, ChainError> {
        self.provider.get_block_number().await.map_err(transport)
    }
    fn send_providers(&self) -> Vec<DynProvider> {
        vec![self.provider.clone()]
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
    fn describe(&self) -> String {
        format!("unavailable ({})", self.reason)
    }
    fn kind(&self) -> ChainKind {
        ChainKind::Unavailable
    }
}

// ------------------------------------------------------------------------------------------

/// N real readers. Every read needs at least `quorum` identical answers or it fails closed as
/// `Unavailable`. `quorum` must be a strict majority of N, so at most one value can reach it.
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
        // Strict majority: with 2*quorum <= n two different answers could each reach quorum
        // (e.g. 2 honest + 2 lying of 4), and "first one wins" would be arbitrary.
        if 2 * quorum <= readers.len() {
            return Err(format!("quorum {quorum} of {} must be a strict majority (> {})", readers.len(), readers.len() / 2));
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
        let mut not_found = 0usize;
        for r in results {
            match r {
                Ok(v) => values.push(v),
                Err(ChainError::NotFound(_)) => not_found += 1,
                Err(_) => {}
            }
        }
        for v in &values {
            if values.iter().filter(|x| *x == v).count() >= self.quorum {
                return Ok(*v);
            }
        }
        // "Not found" is itself an answer that needs a quorum (round 2): one lagging or lying node
        // cannot make a mined tx look missing, and with a strict-majority quorum a NotFound quorum
        // and a Success/Reverted quorum cannot both exist.
        if not_found >= self.quorum {
            return Err(ChainError::NotFound(h));
        }
        Err(ChainError::Unavailable(format!("receipt: no quorum on {h}")))
    }
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.vote("mined_nonce", move |r| async move { r.mined_nonce(a).await }).await
    }
    async fn latest_block(&self) -> Result<u64, ChainError> {
        // Nodes a block apart would never agree on an exact number; the quorum answer is the
        // LOWEST height reported by at least `quorum` readers (every one of them has seen at
        // least that block), which can only under-count depth (fail closed).
        let futs: Vec<_> = self.readers.iter().map(|r| async move { r.latest_block().await }).collect();
        let mut heights: Vec<u64> = futures::future::join_all(futs).await.into_iter().filter_map(Result::ok).collect();
        if heights.len() < self.quorum {
            return Err(ChainError::Unavailable(format!("latest_block: only {} of {} readers answered", heights.len(), self.readers.len())));
        }
        // Sort descending: the quorum-th highest is a height that `quorum` readers have reached.
        heights.sort_unstable_by(|a, b| b.cmp(a));
        Ok(heights[self.quorum - 1])
    }
    fn send_providers(&self) -> Vec<DynProvider> {
        // Only when every inner reader is real (same rule as `kind`); then broadcast to all.
        if self.kind() != ChainKind::Real {
            return Vec::new();
        }
        self.readers.iter().flat_map(|r| r.send_providers()).collect()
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
    /// Latest MINED nonce per address. Falls back to `nonces` when absent.
    pub mined_nonces: HashMap<Address, u64>,
    /// Latest block. `None` = far ahead of every mock receipt (so they are all deep).
    pub latest_block: Option<u64>,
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
    /// tx hash -> success flag (mined in block 1).
    #[serde(default)]
    pub receipts: HashMap<String, bool>,
    #[serde(default)]
    pub latest_block: Option<u64>,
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
            m.receipts.insert(k, if v { TxReceipt::Success { block: 1 } } else { TxReceipt::Reverted { block: 1 } });
        }
        m.latest_block = s.latest_block;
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
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.tick()?;
        Ok(*self.mined_nonces.get(&a).or_else(|| self.nonces.get(&a)).unwrap_or(&0))
    }
    async fn latest_block(&self) -> Result<u64, ChainError> {
        self.tick()?;
        Ok(self.latest_block.unwrap_or(u64::MAX / 4))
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
            async fn chain_id(&self) -> Result<u64, ChainError> {
                Ok(self.0)
            }
            async fn code_len(&self, _: Address) -> Result<usize, ChainError> {
                Ok(1)
            }
            async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> {
                Ok(6)
            }
            async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
                Ok(U256::from(1u64))
            }
            async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> {
                Ok(U256::from(1u64))
            }
            async fn nonce(&self, _: Address) -> Result<u64, ChainError> {
                Ok(0)
            }
            async fn receipt(&self, _: &str) -> Result<TxReceipt, ChainError> {
                Err(ChainError::NotFound("x".into()))
            }
            fn describe(&self) -> String {
                format!("k{}", self.0)
            }
            fn kind(&self) -> ChainKind {
                self.1
            }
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
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Mock)], 2).unwrap();
        assert_eq!(q.kind(), ChainKind::Mock);
    }

    #[tokio::test]
    async fn quorum_validates_parameters() {
        assert!(QuorumChainReader::new(vec![], 1).is_err());
        assert!(QuorumChainReader::new(vec![reader(1, ChainKind::Real)], 0).is_err());
        assert!(QuorumChainReader::new(vec![reader(1, ChainKind::Real)], 2).is_err());
        // not a strict majority: 1 of 2, 2 of 4
        assert!(QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Real)], 1).is_err());
        let four = (0..4).map(|_| reader(1, ChainKind::Real)).collect();
        assert!(QuorumChainReader::new(four, 2).is_err());
    }

    struct Rcpt(Option<TxReceipt>);
    #[tonic::async_trait]
    impl ChainReader for Rcpt {
        async fn chain_id(&self) -> Result<u64, ChainError> {
            Ok(1)
        }
        async fn code_len(&self, _: Address) -> Result<usize, ChainError> {
            Ok(1)
        }
        async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> {
            Ok(6)
        }
        async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
            Ok(U256::ZERO)
        }
        async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> {
            Ok(U256::ZERO)
        }
        async fn nonce(&self, _: Address) -> Result<u64, ChainError> {
            Ok(0)
        }
        async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> {
            self.0.ok_or_else(|| ChainError::NotFound(h.into()))
        }
        fn describe(&self) -> String {
            "rcpt".into()
        }
        fn kind(&self) -> ChainKind {
            ChainKind::Real
        }
    }

    #[tokio::test]
    async fn receipt_not_found_needs_a_quorum_too() {
        let r = |x: Option<TxReceipt>| -> Arc<dyn ChainReader> { Arc::new(Rcpt(x)) };
        // 2 of 3 say not found -> NotFound
        let q = QuorumChainReader::new(vec![r(None), r(None), r(Some(TxReceipt::Success { block: 5 }))], 2).unwrap();
        assert!(matches!(q.receipt("0x1").await, Err(ChainError::NotFound(_))));
        // only 1 of 3 says not found -> the 2 agreeing receipts win
        let q = QuorumChainReader::new(vec![r(None), r(Some(TxReceipt::Reverted { block: 5 })), r(Some(TxReceipt::Reverted { block: 5 }))], 2).unwrap();
        assert_eq!(q.receipt("0x1").await.unwrap(), TxReceipt::Reverted { block: 5 });
        // 1 not found, 1 success, 1 reverted -> no quorum: Unavailable (never NotFound, never a guess)
        let q = QuorumChainReader::new(vec![r(None), r(Some(TxReceipt::Success { block: 5 })), r(Some(TxReceipt::Reverted { block: 5 }))], 2).unwrap();
        assert!(matches!(q.receipt("0x1").await, Err(ChainError::Unavailable(_))));
    }

    #[tokio::test]
    async fn receipts_in_different_blocks_do_not_agree() {
        let r = |x: Option<TxReceipt>| -> Arc<dyn ChainReader> { Arc::new(Rcpt(x)) };
        let q = QuorumChainReader::new(vec![r(Some(TxReceipt::Success { block: 5 })), r(Some(TxReceipt::Success { block: 6 })), r(None)], 2).unwrap();
        assert!(matches!(q.receipt("0x1").await, Err(ChainError::Unavailable(_))));
    }

    struct Height(Option<u64>);
    #[tonic::async_trait]
    impl ChainReader for Height {
        async fn chain_id(&self) -> Result<u64, ChainError> {
            Ok(1)
        }
        async fn code_len(&self, _: Address) -> Result<usize, ChainError> {
            Ok(1)
        }
        async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> {
            Ok(6)
        }
        async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
            Ok(U256::ZERO)
        }
        async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> {
            Ok(U256::ZERO)
        }
        async fn nonce(&self, _: Address) -> Result<u64, ChainError> {
            Ok(0)
        }
        async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> {
            Err(ChainError::NotFound(h.into()))
        }
        async fn latest_block(&self) -> Result<u64, ChainError> {
            self.0.ok_or(ChainError::Unavailable("down".into()))
        }
        fn describe(&self) -> String {
            "height".into()
        }
        fn kind(&self) -> ChainKind {
            ChainKind::Real
        }
    }

    #[tokio::test]
    async fn quorum_latest_block_is_a_height_a_quorum_has_reached() {
        let h = |x: Option<u64>| -> Arc<dyn ChainReader> { Arc::new(Height(x)) };
        // one liar claims a huge height: ignored (2 of 3 must have reached the answer)
        let q = QuorumChainReader::new(vec![h(Some(100)), h(Some(101)), h(Some(u64::MAX))], 2).unwrap();
        assert_eq!(q.latest_block().await.unwrap(), 101);
        let q = QuorumChainReader::new(vec![h(Some(100)), h(None), h(None)], 2).unwrap();
        assert!(q.latest_block().await.is_err());
    }

    #[test]
    fn depth_rule() {
        assert!(is_deep(10, 10, 1));
        assert!(!is_deep(10, 10, 2));
        assert!(is_deep(10, 12, 3));
        assert!(!is_deep(10, 11, 3));
        assert!(!is_deep(10, 9, 1), "lagging node is never deep");
        assert!(is_deep(10, 10, 0), "0 is treated as 1");
    }

    #[test]
    fn urls_are_redacted_from_errors() {
        let e = redact_urls("error sending request for url (https://arb.example/v2/SECRETKEY): connection refused");
        assert!(!e.contains("SECRETKEY") && !e.contains("arb.example"), "{e}");
        assert!(e.contains("<rpc-url>") && e.contains("connection refused"));
        assert_eq!(redact_urls("no url here"), "no url here");
        assert_eq!(redact_urls("a http://x/y b wss://z c"), "a <rpc-url> b <rpc-url> c");
    }

    #[tokio::test]
    async fn quorum_mixed_mock_never_offers_send_providers() {
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Mock)], 2).unwrap();
        assert!(q.send_providers().is_empty());
    }

    #[tokio::test]
    async fn quorum_too_few_answers_fails() {
        let q = QuorumChainReader::new(vec![reader(1, ChainKind::Real), reader(1, ChainKind::Real)], 2).unwrap();
        assert_eq!(q.chain_id().await.unwrap(), 1);
        // Only one reader can answer a call the other does not have; simulate with a poisoned reader.
        struct Bad;
        #[tonic::async_trait]
        impl ChainReader for Bad {
            async fn chain_id(&self) -> Result<u64, ChainError> {
                Err(ChainError::Unavailable("dead".into()))
            }
            async fn code_len(&self, _: Address) -> Result<usize, ChainError> {
                Ok(1)
            }
            async fn erc20_decimals(&self, _: Address) -> Result<u8, ChainError> {
                Ok(6)
            }
            async fn erc20_balance(&self, _: Address, _: Address) -> Result<U256, ChainError> {
                Ok(U256::from(1u64))
            }
            async fn eth_balance(&self, _: Address) -> Result<U256, ChainError> {
                Ok(U256::from(1u64))
            }
            async fn nonce(&self, _: Address) -> Result<u64, ChainError> {
                Ok(0)
            }
            async fn receipt(&self, _: &str) -> Result<TxReceipt, ChainError> {
                Err(ChainError::NotFound("x".into()))
            }
            fn describe(&self) -> String {
                "bad".into()
            }
        }
        let q2 = QuorumChainReader::new(vec![reader(1, ChainKind::Real), Arc::new(Bad)], 2).unwrap();
        assert!(matches!(q2.chain_id().await, Err(ChainError::Unavailable(_))));
    }
}
