//! Round 3: confirmation depth, reorg window, re-broadcast gating, decree reload across restart,
//! the narrowed global lock (different payers overlap on chain; the ledger is re-checked before
//! reserve), and the test-only open-parts view.

mod common;
use common::*;

use alloy::primitives::{Address, U256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use janus_vault::chain::{ChainError, ChainKind, ChainReader, MockChain, TxReceipt};
use janus_vault::config::JanusConfig;
use janus_vault::ledger::{Ledger, PartStatus};
use janus_vault::pb::{Receipt, RejectionReason as R, SettlementStatus as S};
use janus_vault::settlement::SettleOutcome;
use janus_vault::vault::{Clock, Vault};

fn reason(r: &Receipt) -> R {
    R::try_from(r.reason).unwrap()
}

/// Honest chain whose receipts, tip and failure modes the test can change while the vault runs.
struct LiveChain {
    base: MockChain,
    receipts: Mutex<HashMap<String, TxReceipt>>,
    tip: AtomicU64,
    tip_down: AtomicBool,
    receipts_down: AtomicBool,
    /// Delay on the payer-nonce read (the on-chain check), to force two payers to overlap.
    nonce_delay: Duration,
}

impl LiveChain {
    fn new() -> Self {
        LiveChain {
            base: honest_chain(),
            receipts: Mutex::new(HashMap::new()),
            tip: AtomicU64::new(100),
            tip_down: AtomicBool::new(false),
            receipts_down: AtomicBool::new(false),
            nonce_delay: Duration::ZERO,
        }
    }
    fn set_receipt(&self, h: &str, r: Option<TxReceipt>) {
        let mut m = self.receipts.lock().unwrap();
        match r {
            Some(r) => m.insert(h.into(), r),
            None => m.remove(h),
        };
    }
}

#[tonic::async_trait]
impl ChainReader for LiveChain {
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
        tokio::time::sleep(self.nonce_delay).await;
        self.base.nonce(a).await
    }
    async fn mined_nonce(&self, a: Address) -> Result<u64, ChainError> {
        self.base.mined_nonce(a).await
    }
    async fn receipt(&self, h: &str) -> Result<TxReceipt, ChainError> {
        if self.receipts_down.load(Ordering::SeqCst) {
            return Err(ChainError::Unavailable("receipts down".into()));
        }
        self.receipts.lock().unwrap().get(h).cloned().ok_or_else(|| ChainError::NotFound(h.into()))
    }
    async fn latest_block(&self) -> Result<u64, ChainError> {
        if self.tip_down.load(Ordering::SeqCst) {
            return Err(ChainError::Unavailable("tip down".into()));
        }
        Ok(self.tip.load(Ordering::SeqCst))
    }
    fn describe(&self) -> String {
        "live mock".into()
    }
    fn kind(&self) -> ChainKind {
        ChainKind::Mock
    }
}

fn submitted(hash: &str, raw: &str) -> SettleOutcome {
    SettleOutcome::Submitted { tx_hash: hash.into(), raw_tx: raw.into() }
}

fn clocked(chain: Arc<LiveChain>, out: SettleOutcome, c: JanusConfig) -> (Vault, Arc<AtomicI64>) {
    let now = Arc::new(AtomicI64::new(NOW));
    let n2 = now.clone();
    let clock: Clock = Arc::new(move || n2.load(Ordering::SeqCst));
    (Vault::new(c, chain, settler(out), clock, Ledger::open_memory_blocking().unwrap()), now)
}

async fn part_one_submitted(v: &Vault) {
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r.status, S::Submitted as i32, "{}", r.message);
}

// ---------------- confirmation depth ----------------

#[tokio::test]
async fn success_counts_only_at_confirmation_depth() {
    let chain = Arc::new(LiveChain::new());
    chain.set_receipt("0xp1", Some(TxReceipt::Success { block: 100 }));
    chain.tip.store(101, Ordering::SeqCst); // depth 2 < 3
    let (v, _) = clocked(chain.clone(), submitted("0xp1", ""), cfg());
    part_one_submitted(&v).await;
    assert_eq!(v.reconcile_once().await, 0, "shallow receipt changes nothing");
    let r = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(reason(&r), R::PartSplitInvalid, "part 2 waits for depth");
    chain.tip.store(102, Ordering::SeqCst); // depth 3
    assert_eq!(v.reconcile_once().await, 1);
    let parts = v.open_parts_for_test().await;
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].status, PartStatus::Confirmed);
    assert_eq!(parts[0].mined_block, 100);
    let r = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 3))).await;
    assert!(r.symmetry.as_ref().unwrap().ok, "{}", r.message);
}

#[tokio::test]
async fn a_shallow_revert_does_not_release_the_part() {
    let chain = Arc::new(LiveChain::new());
    chain.set_receipt("0xp1", Some(TxReceipt::Reverted { block: 100 }));
    chain.tip.store(100, Ordering::SeqCst); // depth 1
    let (v, _) = clocked(chain.clone(), submitted("0xp1", ""), cfg());
    part_one_submitted(&v).await;
    assert_eq!(v.reconcile_once().await, 0);
    let r = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 2))).await;
    assert_ne!(r.status, S::Submitted as i32, "part 1 still live: a retry is refused");
    assert!(!r.symmetry.as_ref().unwrap().ok, "{}", r.message);
    chain.tip.store(102, Ordering::SeqCst);
    assert_eq!(v.reconcile_once().await, 1, "revert at depth releases");
    let r = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 3))).await;
    assert_eq!(r.status, S::Submitted as i32, "{}", r.message);
}

#[tokio::test]
async fn no_tip_means_nothing_is_confirmed_or_reverted() {
    let chain = Arc::new(LiveChain::new());
    chain.set_receipt("0xp1", Some(TxReceipt::Success { block: 1 }));
    chain.tip_down.store(true, Ordering::SeqCst);
    let (v, _) = clocked(chain.clone(), submitted("0xp1", ""), cfg());
    part_one_submitted(&v).await;
    assert_eq!(v.reconcile_once().await, 0);
    assert_eq!(v.open_parts_for_test().await[0].status, PartStatus::Submitted);
}

// ---------------- reorg window ----------------

#[tokio::test]
async fn reorg_inside_the_window_returns_a_confirmed_part_to_submitted() {
    let chain = Arc::new(LiveChain::new());
    chain.set_receipt("0xp1", Some(TxReceipt::Success { block: 100 }));
    chain.tip.store(110, Ordering::SeqCst);
    let (v, _) = clocked(chain.clone(), submitted("0xp1", ""), cfg());
    part_one_submitted(&v).await;
    assert_eq!(v.reconcile_once().await, 1);
    assert_eq!(v.open_parts_for_test().await[0].status, PartStatus::Confirmed);

    // An RPC outage is not evidence of a reorg: nothing changes.
    chain.receipts_down.store(true, Ordering::SeqCst);
    assert_eq!(v.reconcile_once().await, 0);
    assert_eq!(v.open_parts_for_test().await[0].status, PartStatus::Confirmed);
    chain.receipts_down.store(false, Ordering::SeqCst);

    // Same receipt, same block: nothing changes.
    assert_eq!(v.reconcile_once().await, 0);

    // The block is reorged out: receipt gone. Back to submitted, part 2 blocked again.
    chain.set_receipt("0xp1", None);
    assert_eq!(v.reconcile_once().await, 1);
    let p = &v.open_parts_for_test().await[0];
    assert_eq!((p.status, p.mined_block), (PartStatus::Submitted, 0));
    let r = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(reason(&r), R::PartSplitInvalid);

    // Re-mined in another block, deep again: confirmed at the new block.
    chain.set_receipt("0xp1", Some(TxReceipt::Success { block: 105 }));
    assert_eq!(v.reconcile_once().await, 1);
    let p = &v.open_parts_for_test().await[0];
    assert_eq!((p.status, p.mined_block), (PartStatus::Confirmed, 105));
}

#[tokio::test]
async fn reorg_to_a_different_block_is_rechecked() {
    let chain = Arc::new(LiveChain::new());
    chain.set_receipt("0xp1", Some(TxReceipt::Success { block: 100 }));
    chain.tip.store(110, Ordering::SeqCst);
    let (v, _) = clocked(chain.clone(), submitted("0xp1", ""), cfg());
    part_one_submitted(&v).await;
    assert_eq!(v.reconcile_once().await, 1);
    chain.set_receipt("0xp1", Some(TxReceipt::Reverted { block: 104 }));
    assert_eq!(v.reconcile_once().await, 1, "confirmed -> submitted");
    // Next sweep: the (deep) revert releases the part.
    assert_eq!(v.reconcile_once().await, 1);
    assert!(v.open_parts_for_test().await.is_empty());
}

#[tokio::test]
async fn parts_older_than_the_window_are_not_rechecked() {
    let chain = Arc::new(LiveChain::new());
    chain.set_receipt("0xp1", Some(TxReceipt::Success { block: 100 }));
    chain.tip.store(110, Ordering::SeqCst);
    let (v, _) = clocked(chain.clone(), submitted("0xp1", ""), cfg());
    part_one_submitted(&v).await;
    assert_eq!(v.reconcile_once().await, 1);
    chain.tip.store(100 + 64 + 5, Ordering::SeqCst); // outside reorg_window_blocks = 64
    chain.set_receipt("0xp1", None);
    assert_eq!(v.reconcile_once().await, 0);
    assert_eq!(v.open_parts_for_test().await[0].status, PartStatus::Confirmed);
}

// ---------------- re-broadcast gating ----------------

#[tokio::test]
async fn rebroadcast_is_rate_limited_and_needs_stored_bytes() {
    let chain = Arc::new(LiveChain::new());
    let (v, now) = clocked(chain.clone(), submitted("0xp1", "0x02f8"), cfg());
    part_one_submitted(&v).await;
    assert_eq!(v.open_parts_for_test().await[0].last_broadcast_unix, NOW);
    now.store(NOW + 30, Ordering::SeqCst);
    v.reconcile_once().await;
    assert_eq!(v.open_parts_for_test().await[0].last_broadcast_unix, NOW, "inside the interval: no re-broadcast");
    now.store(NOW + 60, Ordering::SeqCst);
    v.reconcile_once().await;
    let p = &v.open_parts_for_test().await[0];
    assert_eq!(p.last_broadcast_unix, NOW + 60, "interval passed: re-broadcast attempted");
    assert_eq!(p.status, PartStatus::Submitted, "re-broadcast never changes the part state");

    // Without stored bytes (legacy row) nothing is ever re-broadcast.
    let chain = Arc::new(LiveChain::new());
    let (v, now) = clocked(chain, submitted("0xp1", ""), cfg());
    part_one_submitted(&v).await;
    now.store(NOW + 600, Ordering::SeqCst);
    v.reconcile_once().await;
    assert_eq!(v.open_parts_for_test().await[0].last_broadcast_unix, NOW);
}

// ---------------- open parts view (user item 1) ----------------

#[tokio::test]
async fn open_parts_carry_the_intent() {
    let chain = Arc::new(LiveChain::new());
    let (v, _) = clocked(chain, submitted("0xp1", "0x02f8"), cfg());
    part_one_submitted(&v).await;
    let parts = v.open_parts_for_test().await;
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].intent, alloy::hex::encode(ID));
    assert_eq!((parts[0].part, parts[0].tx_hash.as_str(), parts[0].raw_tx.as_str()), (1, "0xp1", "0x02f8"));
}

// ---------------- decree reload ----------------

#[tokio::test]
async fn decrees_survive_a_restart() {
    let path = temp_db("reload");
    {
        let s = settler(confirmed());
        let v = vault_with_ledger(Arc::new(honest_chain()), s, cfg(), Ledger::open(&path).await.unwrap());
        assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    }
    let s = settler(confirmed());
    let v = vault_with_ledger(Arc::new(honest_chain()), s.clone(), cfg(), Ledger::open(&path).await.unwrap());
    // Before reload: unknown in memory.
    let r = v.verify_and_settle_bytes(&enc(&proposal(10_000, 1))).await;
    assert_eq!(reason(&r), R::DecreeNotRegistered);
    assert_eq!(v.reload_decrees().await.unwrap(), (1, 0));
    let r = v.verify_and_settle_bytes(&enc(&proposal(10_000, 2))).await;
    assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);
    // Same id, different content is still refused after the restart.
    let mut d = decree();
    d.max_price_units = 1;
    assert!(!v.register_decree_bytes(&enc(&d)).await.accepted);
    drop(v);

    // An expired decree is not reloaded.
    let later: Clock = Arc::new(|| NOW + 10_000);
    let v = Vault::new(cfg(), Arc::new(honest_chain()), settler(confirmed()), later, Ledger::open(&path).await.unwrap());
    assert_eq!(v.reload_decrees().await.unwrap(), (0, 1));
    drop(v);
    remove_db(&path);
}

// ---------------- narrowed global lock ----------------

fn payer_proposal(id: [u8; 16], amount: u64, nonce: u8) -> janus_vault::pb::SettlementProposal {
    janus_vault::pb::SettlementProposal { decree_id: id.to_vec(), ..proposal(amount, nonce) }
}

#[tokio::test]
async fn different_payers_overlap_on_chain_and_the_daily_cap_is_rechecked() {
    // Two payers, 200_000 each, daily cap 300_000. Both on-chain checks run at the same time on
    // the same (empty) ledger snapshot, so both pass the first look; the fresh re-check under the
    // lock must refuse the second one (DAILY_LIMIT), and nothing is signed for it.
    let mut chain = LiveChain::new();
    chain.nonce_delay = Duration::from_millis(300);
    let chain = Arc::new(chain);
    let s = settler(confirmed());
    let v = Arc::new(vault_with(chain, s.clone(), cfg()));
    let (a, b) = ([1u8; 16], [2u8; 16]);
    for (id, payer) in [(a, PAYER), (b, PAYER2)] {
        let mut d = mk_decree(id, payer);
        d.max_price_units = 200_000;
        assert!(v.register_decree_bytes(&enc(&d)).await.accepted);
    }
    let t0 = std::time::Instant::now();
    let (v1, v2) = (v.clone(), v.clone());
    let (r1, r2) = tokio::join!(async move { v1.verify_and_settle_bytes(&enc(&payer_proposal(a, 200_000, 1))).await }, async move {
        v2.verify_and_settle_bytes(&enc(&payer_proposal(b, 200_000, 2))).await
    },);
    let took = t0.elapsed();
    assert!(took < Duration::from_millis(550), "on-chain checks of different payers overlapped ({took:?})");
    let ok = [&r1, &r2].iter().filter(|r| r.status == S::Confirmed as i32).count();
    assert_eq!(ok, 1, "exactly one fits under the daily cap: {} / {}", r1.message, r2.message);
    let loser = if r1.status == S::Confirmed as i32 { &r2 } else { &r1 };
    assert_eq!(reason(loser), R::DailyLimit, "{}", loser.message);
    assert!(loser.message.contains("ledger changed"), "caught by the fresh re-check: {}", loser.message);
    assert!(!loser.symmetry.as_ref().unwrap().ok);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1, "the loser never reached the settler");
}

#[tokio::test]
async fn same_payer_still_serializes_with_the_narrowed_lock() {
    let mut chain = LiveChain::new();
    chain.nonce_delay = Duration::from_millis(200);
    let s = settler(confirmed());
    let v = Arc::new(vault_with(Arc::new(chain), s.clone(), cfg()));
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let (v1, v2) = (v.clone(), v.clone());
    let (r1, r2) = tokio::join!(async move { v1.verify_and_settle_bytes(&enc(&proposal(60_000, 1))).await }, async move {
        v2.verify_and_settle_bytes(&enc(&proposal(60_000, 2))).await
    },);
    // Decree max 100_000: only one 60_000 fits.
    let ok = [&r1, &r2].iter().filter(|r| r.status == S::Confirmed as i32).count();
    assert_eq!(ok, 1, "{} / {}", r1.message, r2.message);
    // Serialized: the second one already SAW the first's reservation in its first snapshot (it
    // failed the ordinary offline check, not the late re-check).
    let loser = if r1.status == S::Confirmed as i32 { &r2 } else { &r1 };
    assert!(!loser.message.contains("ledger changed"), "{}", loser.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
}

// ---------------- ledger-report (read-only operator view) ----------------

#[tokio::test]
async fn ledger_report_is_read_only_and_lists_open_parts() {
    let path = temp_db("report");
    {
        let ledger = Ledger::open(&path).await.unwrap();
        let v = Vault::new(cfg(), Arc::new(LiveChain::new()), settler(submitted("0xp1", "0x02f8")), Arc::new(|| NOW), ledger);
        part_one_submitted(&v).await;
    }
    let before: Vec<u8> = std::fs::read(&path).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_janus-vault"))
        .args(["ledger-report", "--db", &path])
        .env_remove("ARB_SEPOLIA_RPC_URL")
        .env_remove("JANUS_SIGNER_PRIVATE_KEY")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows = j["open_parts"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["intent"], alloy::hex::encode(ID));
    assert_eq!(rows[0]["status"], "submitted");
    assert_eq!(rows[0]["has_raw_tx"], true);
    assert_eq!(rows[0]["legacy"], false);
    // Lumina: a submitted part reads "Vault locked, recorded in the ledger, waiting for depth"; the seal is a marker only.
    assert_eq!(rows[0]["glyph_trace"], "S ↑ ◇ ↔ ⊛ ⛁");
    assert_eq!(j["seal"], "☿♊♋");
    assert_eq!(std::fs::read(&path).unwrap(), before, "the report never writes");

    // A missing DB is an error and is never created.
    let missing = temp_db("report-missing");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_janus-vault")).args(["ledger-report", "--db", &missing]).output().unwrap();
    assert!(!out.status.success());
    assert!(!std::path::Path::new(&missing).exists());
    remove_db(&path);
}

#[test]
fn there_is_no_cancel_or_replace_subcommand() {
    // Cancel/replace of a stuck tx stays a documented manual operator procedure.
    for cmd in ["cancel", "replace", "speed-up"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_janus-vault")).arg(cmd).output().unwrap();
        assert!(!out.status.success(), "{cmd} must not exist");
    }
}

// ---------------- client hang-up does not cancel a settlement ----------------

#[tokio::test]
async fn a_client_deadline_does_not_cancel_verify_and_settle() {
    use janus_vault::pb::SettlementProposal;
    let slow = Arc::new(SlowSettler { delay: Duration::from_millis(300), calls: std::sync::atomic::AtomicUsize::new(0) });
    let v = Arc::new(Vault::new(cfg(), Arc::new(LiveChain::new()), slow.clone(), Arc::new(|| NOW), Ledger::open_memory().await.unwrap()));
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let router = janus_vault::grpc::router(v.clone(), None).unwrap();
    tokio::spawn(router.serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(l)));

    let ch = tonic::transport::Channel::from_shared(format!("http://{addr}")).unwrap().connect().await.unwrap();
    let mut g = tonic::client::Grpc::new(ch);
    g.ready().await.unwrap();
    let mut req = tonic::Request::new(proposal(10_000, 1));
    req.set_timeout(Duration::from_millis(50));
    let path = tonic::codegen::http::uri::PathAndQuery::from_static("/nexus.v1.Janus/VerifyAndSettle");
    let codec = tonic::codec::ProstCodec::<SettlementProposal, Receipt>::default();
    let err = g.unary(req, path, codec).await.expect_err("the client gives up first");
    assert!(matches!(err.code(), tonic::Code::DeadlineExceeded | tonic::Code::Cancelled), "{err:?}");

    // The settlement still runs to completion and is recorded.
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(slow.calls.load(Ordering::SeqCst), 1);
    let parts = v.open_parts_for_test().await;
    assert_eq!(parts.len(), 1, "the part is recorded, not left reserved");
    assert_eq!(parts[0].status, PartStatus::Confirmed);
}
