//! Harness flows (round 3, ported from Venice's draft and corrected): drive real W4Roman bytes
//! through the public Vault API with a scripted settler to prove revert -> retry -> confirm at
//! depth -> part 2, with no real signer and no `check`-binary backdoor (`check` stays verify-only).
mod common;
use common::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use janus_vault::chain::TxReceipt;
use janus_vault::ledger::PartStatus;
use janus_vault::pb::{RejectionReason as R, SettlementStatus as S};
use janus_vault::settlement::SettleOutcome;

#[tokio::test]
async fn revert_then_retry_then_confirm_part_one_and_part_two() {
    let mut chain = honest_chain();
    chain.latest_block = Some(1_000);
    chain.receipts.insert("0xok1".into(), TxReceipt::Success { block: 998 }); // depth 3
    let s = scripted(vec![
        SettleOutcome::Reverted { tx_hash: "0xrev1".into() },
        SettleOutcome::Submitted { tx_hash: "0xok1".into(), raw_tx: "0x02f8".into() },
        SettleOutcome::Confirmed { tx_hash: "0xok2".into(), block: 999 },
    ]);
    let v = vault_scripted(Arc::new(chain), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);

    // Part 1, attempt 1: reverted -> spend released, hash kept on the receipt.
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Reverted as i32, "{}", r1.message);
    assert_eq!(r1.tx_hash, "0xrev1");

    // Part 2 refused: part 1 is not confirmed. Never reaches the settler.
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(R::try_from(r2.reason).unwrap(), R::PartSplitInvalid, "{}", r2.message);

    // Part 1, attempt 2 (fresh nonce): submitted, then the reconciler confirms it at depth.
    let r3 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 3))).await;
    assert_eq!(r3.status, S::Submitted as i32, "{}", r3.message);
    assert_eq!(v.reconcile_once().await, 1);

    // Part 2 now verifies and confirms.
    let r4 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 4))).await;
    assert_eq!(r4.status, S::Confirmed as i32, "{}", r4.message);
    assert_eq!(s.calls.load(Ordering::SeqCst), 3);

    let parts = v.open_parts_for_test().await;
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|p| p.status == PartStatus::Confirmed));
}

#[tokio::test]
async fn single_part_revert_retry_confirms() {
    let mut chain = honest_chain();
    chain.latest_block = Some(1_000);
    chain.receipts.insert("0xok".into(), TxReceipt::Success { block: 999 }); // depth 2 < 3
    let s = scripted(vec![SettleOutcome::Reverted { tx_hash: "0xrev".into() }, SettleOutcome::Submitted { tx_hash: "0xok".into(), raw_tx: "0x02f8".into() }]);
    let v = vault_scripted(Arc::new(chain), s.clone(), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r1.status, S::Reverted as i32);
    let r2 = v.verify_and_settle_bytes(&enc(&proposal(80_000, 2))).await;
    assert_eq!(r2.status, S::Submitted as i32, "{}", r2.message);
    // Only two blocks deep: still submitted (Venice's draft expected this to confirm).
    assert_eq!(v.reconcile_once().await, 0);
    assert_eq!(v.open_parts_for_test().await[0].status, PartStatus::Submitted);
}
