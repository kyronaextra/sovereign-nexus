//! Harness flows (fix 3): drive forged W4Roman bytes through a scripted settler to prove
//! revert-then-retry and confirm-at-depth without any real signer or `check`-binary backdoor.
mod common;
use common::*;
use std::sync::Arc;

use janus_vault::chain::{MockChain, TxReceipt};
use janus_vault::ledger::{Ledger, PartStatus};
use janus_vault::pb::SettlementStatus as S;
use janus_vault::settlement::SettleOutcome;

#[tokio::test]
async fn revert_then_retry_then_confirm_part_one_and_part_two() {
    // Chain with a receipt for the eventual confirmed part 1 hash, and depth for it.
    let mut chain = honest_chain();
    chain.latest_block = 1_000;
    chain.receipts.insert("0xok1".into(), TxReceipt::Success { block: 998 });

    // part 1 reverts, part 1 retried confirms, part 2 confirms.
    let s = scripted(vec![
        SettleOutcome::Reverted { tx_hash: "0xrev1".into() },
        SettleOutcome::Submitted { tx_hash: "0xok1".into(), raw_tx: "0xdead".into() },
        SettleOutcome::Confirmed { tx_hash: "0xok2".into() },
    ]);
    let chain: Arc<dyn janus_vault::chain::ChainReader> = Arc::new(chain);
    let v = vault_with_ledger(chain, s.clone(), cfg(), Ledger::open_memory().await.unwrap());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);

    // part 1 attempt 1: reverted -> REVERTED, spend released.
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Reverted as i32, "{}", r1.message);
    assert_eq!(r1.tx_hash, "0xrev1");

    // part 2 refused: part 1 is not confirmed.
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(r2.status, S::Rejected as i32);

    // part 1 attempt 2 (fresh nonce): submitted, then the reconciler confirms at depth.
    let r3 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 3))).await;
    assert_eq!(r3.status, S::Submitted as i32, "{}", r3.message);
    assert_eq!(v.reconcile_once().await, 1);

    // part 2 now verifies and confirms.
    let r4 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 4))).await;
    assert_eq!(r4.status, S::Confirmed as i32, "{}", r4.message);

    // Both parts are confirmed in the ledger.
    let parts = v.open_parts_for_test().await;
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|p| p.status == PartStatus::Confirmed));
}

#[tokio::test]
async fn single_part_revert_retry_confirms() {
    let mut chain: MockChain = honest_chain();
    chain.latest_block = 1_000;
    chain.receipts.insert("0xok".into(), TxReceipt::Success { block: 999 });
    let s = scripted(vec![
        SettleOutcome::Reverted { tx_hash: "0xrev".into() },
        SettleOutcome::Submitted { tx_hash: "0xok".into(), raw_tx: "0xbeef".into() },
    ]);
    let chain: Arc<dyn janus_vault::chain::ChainReader> = Arc::new(chain);
    let mut c = cfg();
    c.require_two_part = false;
    let v = vault_with_ledger(chain, s.clone(), c, Ledger::open_memory().await.unwrap());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);

    let r1 = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r1.status, S::Reverted as i32);
    let r2 = v.verify_and_settle_bytes(&enc(&proposal(80_000, 2))).await;
    assert_eq!(r2.status, S::Submitted as i32);
    assert_eq!(v.reconcile_once().await, 1);
    let parts = v.open_parts_for_test().await;
    assert_eq!(parts[0].status, PartStatus::Confirmed);
}
