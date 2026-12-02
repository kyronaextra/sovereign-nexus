#![allow(dead_code)]
use alloy::primitives::{address, Address, U256};
use prost::Message;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use janus_vault::chain::{ChainError, ChainKind, ChainReader, MockChain, TxReceipt};
use janus_vault::config::JanusConfig;
use janus_vault::ledger::Ledger;
use janus_vault::pb::{ProofRequirement, ReportedChainState, SettlementProposal, W4RomanDecree};
use janus_vault::settlement::{SettleOutcome, Settler};
use janus_vault::symmetry::VerifiedDecree;
use janus_vault::vault::Vault;

pub const USDC: Address = address!("75faf114eafb1BDbe2F0316DF893fd58CE46AA4d");
pub const PAYER: Address = address!("00000000000000000000000000000000000000aa");
pub const PAYER2: Address = address!("00000000000000000000000000000000000000bb");
pub const MERCHANT: Address = address!("1111111111111111111111111111111111111111");
pub const DENIED: Address = address!("2222222222222222222222222222222222222222");
pub const NOW: i64 = 1_800_000_000;
pub const ID: [u8; 16] = [7u8; 16];

/// Test config. `require_two_part` defaults to TRUE in production; most vault tests drive single
/// parts, so it is switched off here and switched back on by the tests that exercise it.
pub fn cfg() -> JanusConfig {
    JanusConfig::from_toml_str(&format!("merchant_deny_list = [\"{DENIED}\"]\nmax_per_tx_units = 200000\nmax_daily_units = 300000\nrequire_two_part = false\n"))
        .unwrap()
}

pub fn mk_decree(id: [u8; 16], payer: Address) -> W4RomanDecree {
    W4RomanDecree {
        version: 1,
        decree_id: id.to_vec(),
        intent_class: 1,
        asset: 1,
        priority: 3,
        max_price_units: 100_000,
        expires_at_unix: NOW + 600,
        chain_id: 421_614,
        token_address: USDC.to_vec(),
        payer_address: payer.to_vec(),
        merchant_address: vec![],
    }
}

pub fn decree() -> W4RomanDecree {
    mk_decree(ID, PAYER)
}

pub fn proposal(amount: u64, nonce: u8) -> SettlementProposal {
    SettlementProposal {
        version: 1,
        decree_id: ID.to_vec(),
        merchant_address: MERCHANT.to_vec(),
        amount_units: amount,
        chain_id: 421_614,
        token_address: USDC.to_vec(),
        proof: Some(ProofRequirement { r#type: 1, sha256_commitment: vec![0xab; 32] }),
        proposal_nonce: vec![nonce; 16],
        deadline_unix: NOW + 60,
        part: 1,
        total_parts: 1,
        reported: None,
        total_amount_units: amount,
    }
}

pub fn two_part(amount: u64, part: u32, total: u64, nonce: u8) -> SettlementProposal {
    SettlementProposal {
        part,
        total_parts: 2,
        total_amount_units: total,
        proof: Some(ProofRequirement { r#type: 2, sha256_commitment: vec![0xab; 32] }),
        ..proposal(amount, nonce)
    }
}

pub fn temp_db(tag: &str) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("janus-it-{tag}-{}-{nanos}.sqlite", std::process::id())).to_string_lossy().into_owned()
}

pub fn remove_db(path: &str) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{path}{suffix}"));
    }
}

pub fn honest_report() -> Option<ReportedChainState> {
    Some(ReportedChainState { chain_id: 421_614, payer_token_units: 5_000_000, payer_nonce: 7 })
}

pub fn enc<M: Message>(m: &M) -> Vec<u8> {
    m.encode_to_vec()
}

pub fn honest_chain() -> MockChain {
    let mut m = MockChain { chain_id: 421_614, ..Default::default() };
    m.code_len.insert(USDC, 1800);
    m.decimals.insert(USDC, 6);
    m.token_balances.insert((USDC, PAYER), U256::from(5_000_000u64));
    m.token_balances.insert((USDC, PAYER2), U256::from(5_000_000u64));
    m.eth.insert(PAYER, U256::from(10u64.pow(15)));
    m.eth.insert(PAYER2, U256::from(10u64.pow(15)));
    m.nonces.insert(PAYER, 7);
    m.nonces.insert(PAYER2, 7);
    m
}

pub struct RealKindChain(pub MockChain);
#[tonic::async_trait]
impl ChainReader for RealKindChain {
    async fn chain_id(&self) -> Result<u64, ChainError> {
        self.0.chain_id().await
    }
    async fn code_len(&self, a: Address) -> Result<usize, ChainError> {
        self.0.code_len(a).await
    }
    async fn erc20_decimals(&self, t: Address) -> Result<u8, ChainError> {
        self.0.erc20_decimals(t).await
    }
    async fn erc20_balance(&self, t: Address, o: Address) -> Result<U256, ChainError> {
        self.0.erc20_balance(t, o).await
    }
    async fn eth_balance(&self, a: Address) -> Result<U256, ChainError> {
        self.0.eth_balance(a).await
    }
    async fn nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.0.nonce(a).await
    }
    async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> {
        self.0.receipt(h).await
    }
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.0.mined_nonce(a).await
    }
    fn describe(&self) -> String {
        "real-kind mock".into()
    }
    fn kind(&self) -> ChainKind {
        ChainKind::Real
    }
}

pub struct MockSettler {
    pub calls: AtomicUsize,
    pub outcome: SettleOutcome,
}

#[tonic::async_trait]
impl Settler for MockSettler {
    async fn settle(&self, _v: VerifiedDecree) -> SettleOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.outcome.clone()
    }
    fn describe(&self) -> String {
        "mock".into()
    }
}

pub fn settler(outcome: SettleOutcome) -> Arc<MockSettler> {
    Arc::new(MockSettler { calls: AtomicUsize::new(0), outcome })
}

pub fn confirmed() -> SettleOutcome {
    SettleOutcome::Confirmed { tx_hash: "0xmocktesthash".into(), block: 1 }
}

/// Settler that sleeps before confirming; used to force a race between two payers (fix 1).
pub struct SlowSettler {
    pub delay: Duration,
    pub calls: AtomicUsize,
}

#[tonic::async_trait]
impl Settler for SlowSettler {
    async fn settle(&self, _v: VerifiedDecree) -> SettleOutcome {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        tokio::time::sleep(self.delay).await;
        SettleOutcome::Confirmed { tx_hash: format!("0xslow{n:02}"), block: 1 }
    }
    fn describe(&self) -> String {
        "slow".into()
    }
}

pub fn vault_with(chain: Arc<dyn ChainReader>, s: Arc<MockSettler>, c: JanusConfig) -> Vault {
    Vault::new(c, chain, s, Arc::new(|| NOW), Ledger::open_memory_blocking().unwrap())
}

pub fn vault_with_ledger(chain: Arc<dyn ChainReader>, s: Arc<MockSettler>, c: JanusConfig, ledger: Ledger) -> Vault {
    Vault::new(c, chain, s, Arc::new(|| NOW), ledger)
}

/// Settler that returns a fixed script of outcomes, one per call (round 3 harness flows). Calls
/// past the end of the script are a test bug and panic.
pub struct ScriptedSettler {
    pub script: std::sync::Mutex<std::collections::VecDeque<SettleOutcome>>,
    pub calls: AtomicUsize,
}

#[tonic::async_trait]
impl Settler for ScriptedSettler {
    async fn settle(&self, _v: VerifiedDecree) -> SettleOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.script.lock().unwrap().pop_front().expect("scripted settler: script exhausted")
    }
    fn describe(&self) -> String {
        "scripted".into()
    }
}

pub fn scripted(outcomes: Vec<SettleOutcome>) -> Arc<ScriptedSettler> {
    Arc::new(ScriptedSettler { script: std::sync::Mutex::new(outcomes.into()), calls: AtomicUsize::new(0) })
}

pub fn vault_scripted(chain: Arc<dyn ChainReader>, s: Arc<ScriptedSettler>, c: JanusConfig) -> Vault {
    Vault::new(c, chain, s, Arc::new(|| NOW), Ledger::open_memory_blocking().unwrap())
}
