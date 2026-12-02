//! JANUS's OWN view of the chain. Read-only. Used by `symmetry::verify` for the mandatory
//! independent on-chain check. Nothing here signs or sends.
//!
//! * [`AlloyChainReader`]: real JSON-RPC (alloy, read-only provider, no wallet).
//! * [`UnavailableChain`]: used when no RPC is configured, so every proposal fails closed.
//! * [`MockChain`]: deterministic in-memory chain for unit tests and the stress scripts.
//! * [`QuorumChainReader`]: wraps N readers and requires a strict majority to agree on every value.
//!
//! Mixed mock/real quorum: a `QuorumChainReader` is `Real` only if EVERY inner reader is `Real`.
//! That is deliberate and fail-closed +- one mock endpoint in the set downgrades the whole reader to
//! `Mock` and the real-chain guard then refuses to settle. Never mix a mock endpoint into a
//! production set hoping for "mostly real".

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
    /// A receipt lookup found nothing (not mined yet, or reorged out). Distinct from Unavailable.
    #[error("not found: {0}")]
    NotFound(String),
}

/// A receipt lookup result. `Success` carries the block number so confirmation depth can be
/// measured (fix 1). `Reverted` also carries a block for the same reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxReceipt {
    Success { block: u64 },
    Reverted { block: u64 },
}

impl TxReceipt {
    pub fn block(&self) -> u64 {
        match self {
            TxReceipt::Success { block } | TxReceipt::Reverted { block } => *block,
        }
    }
    pub fn reverted(&self) -> bool {
        matches!(self, TxReceipt::Reverted { .. })
    }
}

/// Strip the query string (and any userinfo) from every URL-looking substring in a chain error
/// message. Provider URLs carry API keys in the path/query; those must never reach a log.
pub fn redact_urls(msg: &str) -> String {
    // Cheap and dependency-free: walk the string, when we see "://" take the token up to the next
    // whitespace, strip userinfo before the host, and drop everything from the first '?' or '#'.
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(pos) = rest.find("://") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 3..];
        let end = after.find(|c: char| c.is_whitespace() || c == ',' || c == ')' || c == ']').unwrap_or(after.len());
        let token = &after[..end];
        // userinfo@host/... -> host/...
        let host_part = token.split_once('@').map(|(_, h)| h).unwrap_or(token);
        let cut = host_part.find(|c: char| c == '?' || c == '#').unwrap_or(host_part.len());
        out.push_str("://");
        out.push_str(&host_part[..cut]);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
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
    /// Latest MINED transaction count of `a` (excludes pending). Used by the reconciler to prove a
    /// stuck tx can no longer land (fix 2). Default: unsupported.
    async fn mined_nonce(&self, _a: Address) -> Result<u64, ChainError> {
        Err(ChainError::Unavailable("mined_nonce unsupported by this reader".into()))
    }
    /// Receipt of `hash`. `NotFound` when it is not (or no longer) mined.
    async fn receipt(&self, hash: &str) -> Result<TxReceipt, ChainError>;
    /// Current latest block number (confirmation-depth measurement, fix 1).
    async fn latest_block(&self) -> Result<u64, ChainError>;
    /// Raw send providers (empty by default). Only a quorum of all-real readers returns any.
    fn send_providers(&self) -> Vec<DynProvider> {
        vec![]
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
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.provider.get_transaction_count(a).latest().await.map_err(transport)
    }
    async fn receipt(&self, hash: &str) -> Result<TxReceipt, ChainError> {
        let h: alloy::primitives::B256 = hash.trim().parse().map_err(|_| ChainError::NotFound(hash.to_string()))?;
        match self.provider.get_transaction_receipt(h).await {
            Ok(Some(r)) => Ok(if r.status() { TxReceipt::Success { block: r.block_number.unwrap_or(0) } } else { TxReceipt::Reverted { block: r.block_number.unwrap_or(0) } }),
            Ok(None) => Err(ChainError::NotFound(hash.to_string())),
            Err(e) => Err(transport(e)),
        }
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
    async fn latest_block(&self) -> Result<u64, ChainError> {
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
    /// Mined nonces (default: mirrors `nonces` when absent, so tests that do not set it still work).
    pub mined_nonces: HashMap<Address, u64>,
    /// tx hash -> receipt. Absent = NotFound.
    pub receipts: HashMap<String, TxReceipt>,
    /// Latest block height. Receipts above it are treated as "not yet mined" only when callers ask;
    /// depth is measured from `latest - receipt.block + 1`.
    pub latest_block: u64,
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
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.tick()?;
        Ok(*self.mined_nonces.get(&a).or_else(|| self.nonces.get(&a)).unwrap_or(&0))
    }
    async fn receipt(&self, hash: &str) -> Result<TxReceipt, ChainError> {
        self.tick()?;
        self.receipts.get(hash).cloned().ok_or_else(|| ChainError::NotFound(hash.to_string()))
    }
    async fn latest_block(&self) -> Result<u64, ChainError> {
        self.tick()?;
        Ok(self.latest_block)
    }
    fn describe(&self) -> String {
        format!("mock chain {}", self.chain_id)
    }
}

// ------------------------------------------------------------------------------------------

/// Wraps N readers and requires a strict majority to agree on every value (fix 5 + fix 1 +
/// fix 2). `kind()` is `Real` only if EVERY inner reader is `Real` (mixed mock/real stays
/// fail-closed). `send_providers()` returns every inner provider only when every reader is `Real`.
pub struct QuorumChainReader {
    readers: Vec<Arc<dyn ChainReader>>,
    quorum: usize,
}

/// Tallies answers. A value wins only when at least `quorum` readers returned exactly it.
/// `Ok` values need a quorum of identical `Ok`; `NotFound` needs a quorum of `NotFound`; anything
/// else (transport error / disagreement short of quorum) is `ONCHAIN_RPC_UNAVAILABLE`.
fn tally<T: PartialEq + Clone>(answers: &[Result<T, ChainError>], quorum: usize) -> Result<T, ChainError> {
    let oks: Vec<&T> = answers.iter().filter_map(|a| a.as_ref().ok()).collect();
    for cand in &oks {
        if oks.iter().filter(|x| **x == *cand).count() >= quorum {
            return Ok((*cand).clone());
        }
    }
    let nf = answers.iter().filter(|a| matches!(a, Err(ChainError::NotFound(_)))).count();
    if nf >= quorum {
        return Err(ChainError::NotFound("not found by quorum".into()));
    }
    let sample = answers.iter().find_map(|a| a.as_ref().err().map(|e| e.to_string())).unwrap_or_default();
    Err(ChainError::Unavailable(format!("no quorum ({quorum} of {})", answers.len()).pipe(&sample)))
}

impl QuorumChainReader {
    /// `quorum` must be a strict majority of `readers` (checked by the caller/config too).
    pub fn new(readers: Vec<Arc<dyn ChainReader>>, quorum: usize) -> Result<Self, String> {
        if readers.is_empty() {
            return Err("quorum reader needs at least one reader".into());
        }
        if quorum == 0 || 2 * quorum <= readers.len() {
            return Err(format!("quorum {quorum} is not a strict majority of {}", readers.len()));
        }
        Ok(Self { readers, quorum })
    }

    async fn ask<T, F, Fut>(&self, f: F) -> Result<T, ChainError>
    where
        T: PartialEq + Clone,
        F: Fn(Arc<dyn ChainReader>) -> Fut,
        Fut: std::future::Future<Output = Result<T, ChainError>>,
    {
        let mut answers = Vec::with_capacity(self.readers.len());
        for r in &self.readers {
            answers.push(f(r.clone()).await);
        }
        tally(&answers, self.quorum)
    }
}

#[tonic::async_trait]
impl ChainReader for QuorumChainReader {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        self.ask(|r| async move { r.chain_id().await }).await
    }
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
        self.ask(move |r| async move { r.code_len(a).await }).await
    }
    async fn erc20_decimals(&self, token: Address) -> Result<u8, ChainError> {
        self.ask(move |r| async move { r.erc20_decimals(token).await }).await
    }
    async fn erc20_balance(&self, token: Address, owner: Address) -> Result<U256, ChainError> {
        self.ask(move |r| async move { r.erc20_balance(token, owner).await }).await
    }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
        self.ask(move |r| async move { r.eth_balance(a).await }).await
    }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.ask(move |r| async move { r.nonce(a).await }).await
    }
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.ask(move |r| async move { r.mined_nonce(a).await }).await
    }
    async fn receipt(&self, hash: &str) -> Result<TxReceipt, ChainError> {
        let h = hash.to_string();
        self.ask(move |r| {
            let h = h.clone();
            async move { r.receipt(&h).await }
        })
        .await
    }
    async fn latest_block(&self) -> Result<u64, ChainError> {
        self.ask(|r| async move { r.latest_block().await }).await
    }
    fn send_providers(&self) -> Vec<DynProvider> {
        if self.readers.iter().all(|r| r.is_real()) {
            self.readers.iter().flat_map(|r| r.send_providers()).collect()
        } else {
            vec![]
        }
    }
    fn describe(&self) -> String {
        format!("quorum {}/{}", self.quorum, self.readers.len())
    }
    fn kind(&self) -> ChainKind {
        if self.readers.iter().all(|r| r.kind() == ChainKind::Real) {
            ChainKind::Real
        } else {
            ChainKind::Mock
        }
    }
}

/// Small helper so `format!` reads naturally in `tally`.
trait Pipe: Sized {
    fn pipe(self, other: &str) -> String;
}
impl Pipe for String {
    fn pipe(self, other: &str) -> String {
        if other.is_empty() {
            self
        } else {
            format!("{self}; {other}")
        }
    }
}

/// Collect every send provider from a reader for a rebroadcast, or `None` if none are available.
pub fn send_targets(reader: &dyn ChainReader) -> Option<Vec<DynProvider>> {
    let v = reader.send_providers();
    if v.is_empty() { None } else { Some(v) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy::primitives::address;

    fn mock(id: u64, block: u64) -> Arc<dyn ChainReader> {
        Arc::new(MockChain { chain_id: id, latest_block: block, ..Default::default() })
    }

    #[tokio::test]
    async fn quorum_requires_majority_for_values_and_notfound() {
        // 2 of 3 agree on chain id; the third disagrees. quorum=2.
        let q = QuorumChainReader::new(vec![mock(1, 0), mock(1, 0), mock(2, 0)], 2).unwrap();
        assert_eq!(q.chain_id().await.unwrap(), 1);
        // Only 1 of 3 has the receipt -> below quorum -> Unavailable, not Success.
        let mut a = MockChain::default();
        a.receipts.insert("0xaa".into(), TxReceipt::Success { block: 5 });
        let q = QuorumChainReader::new(vec![Arc::new(a), mock(1, 0), mock(1, 0)], 2).unwrap();
        assert!(matches!(q.receipt("0xaa").await, Err(ChainError::Unavailable(_))));
    }

    #[tokio::test]
    async fn notfound_needs_a_quorum_too() {
        let q = QuorumChainReader::new(vec![mock(1, 0), mock(1, 0), mock(1, 0)], 2).unwrap();
        assert!(matches!(q.receipt("0xdead").await, Err(ChainError::NotFound(_))));
    }

    #[test]
    fn quorum_must_be_strict_majority() {
        assert!(QuorumChainReader::new(vec![mock(1, 0), mock(1, 0)], 1).is_err()); // 1 of 2 is not strict
        assert!(QuorumChainReader::new(vec![mock(1, 0), mock(1, 0), mock(1, 0)], 2).is_ok());
    }

    #[test]
    fn redacts_query_strings_and_userinfo() {
        let s = redact_urls("rpc unavailable: https://user:pw@arb.example.io/v3/SECRETKEY?api-key=Z at call");
        assert!(!s.contains("SECRETKEY") && !s.contains("api-key") && !s.contains("user:pw"), "{s}");
        assert!(s.contains("arb.example.io/v3/"), "{s}");
    }

    #[test]
    fn redacts_nothing_when_no_url() {
        assert_eq!(redact_urls("plain error"), "plain error");
    }

    #[tokio::test]
    async fn mock_reports_receipt_block_and_notfound() {
        let mut m = MockChain::default();
        m.receipts.insert("0x1".into(), TxReceipt::Success { block: 9 });
        assert_eq!(m.receipt("0x1").await.unwrap().block(), 9);
        assert!(matches!(m.receipt("0x2").await, Err(ChainError::NotFound(_))));
    }

    #[test]
    fn receipt_block_accessor() {
        assert_eq!(TxReceipt::Reverted { block: 4 }.block(), 4);
        assert!(TxReceipt::Reverted { block: 4 }.reverted());
    }

    #[test]
    fn quorum_kind_is_real_only_when_all_real() {
        // Two mocks -> Mock.
        let q = QuorumChainReader::new(vec![mock(1, 0), mock(1, 0), mock(1, 0)], 2).unwrap();
        assert_eq!(q.kind(), ChainKind::Mock);
        let _ = address!("00000000000000000000000000000000000000aa");
    }
}
