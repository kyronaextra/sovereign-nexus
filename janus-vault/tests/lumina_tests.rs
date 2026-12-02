//! Lumina glyph traces, end to end through the public Vault API (mock chain, mock settler).
//! The trace is display only: these tests also prove it changes no outcome.
mod common;
use alloy::primitives::Address;
use common::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use janus_vault::chain::TxReceipt;
use janus_vault::lumina::{parse_trace, Trace};
use janus_vault::lumina_pb::Glyph;
use janus_vault::pb::{RejectionReason as R, SettlementStatus as S};
use janus_vault::settlement::SettleOutcome;

const PERFECT_TRADE: &str = "S ↑ ◇ ↔ ⊛ ↑";
const LYING_GATEWAY: &str = "S ↑ ◇ ↓↔ ×";
const ATTACK_SUFFIX: &str = " ❽ ⚠☠";

#[tokio::test]
async fn the_happy_path_is_the_perfect_trade() {
    let mut p = proposal(80_000, 1);
    p.reported = honest_report();
    let s = settler(confirmed());
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    let reg = v.register_decree_bytes(&enc(&decree())).await;
    assert_eq!(Trace::from_registration(&reg).render(), "S ↑", "the Will is registered");
    let r = v.verify_and_settle_bytes(&enc(&p)).await;
    assert_eq!(r.status, S::Confirmed as i32, "{}", r.message);
    // Will, Confirmed, Ghost-Routed, Symmetry Verified, Vault Locked, Settled.
    assert_eq!(r.glyph_trace, PERFECT_TRADE);
    assert_eq!(Trace::from_receipt(&r).render_long(), "S →↑→ ◇ →↔→ ⊛ →↑", "Kyleigh's arrow form");
    assert_eq!(Trace::from_receipt(&r).intent_symbol(), "⚭");
    assert!(Trace::from_receipt(&r).stars_line().chars().all(|c| c == '★' || c == '₿'), "every check passed");
    assert_eq!(s.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_lying_gateway_is_terminated_before_any_money_moves() {
    let s = settler(confirmed());
    let v = vault_with(Arc::new(honest_chain()), s.clone(), cfg());
    let mut d = decree();
    d.merchant_address = MERCHANT.to_vec(); // the Will names its merchant
    assert!(v.register_decree_bytes(&enc(&d)).await.accepted);
    let mut p = proposal(80_000, 1);
    p.merchant_address = Address::repeat_byte(0x77).to_vec(); // swapped recipient
    let r = v.verify_and_settle_bytes(&enc(&p)).await;
    assert_eq!(R::try_from(r.reason).unwrap(), R::MerchantMismatch);
    assert_eq!(r.glyph_trace, format!("{LYING_GATEWAY}{ATTACK_SUFFIX}"));
    assert_eq!(Trace::from_receipt(&r).render_long(), "S →↑→ ◇ →↓↔→ × ❽ ⚠☠");
    assert_eq!(Trace::from_receipt(&r).intent_symbol(), "⚯");
    assert!(Trace::from_receipt(&r).stars_line().contains('☆'));
    assert_eq!(s.calls.load(Ordering::SeqCst), 0, "terminated before the settler");
    assert_eq!(r.amount_units, 0);
}

#[tokio::test]
async fn a_failure_that_is_not_an_attack_has_no_attack_marker() {
    let c = janus_vault::config::JanusConfig::from_toml_str("max_per_tx_units = 50000\nmax_daily_units = 300000\nrequire_two_part = false\n").unwrap();
    let v = vault_with(Arc::new(honest_chain()), settler(confirmed()), c);
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await; // over the operator's per-tx limit: policy, not a lie
    assert_eq!(R::try_from(r.reason).unwrap(), R::PerTxLimit);
    assert_eq!(r.glyph_trace, LYING_GATEWAY);
    assert_eq!(Trace::from_receipt(&r).intent_symbol(), "⚮");
}

#[tokio::test]
async fn a_mush_injection_and_a_ghost_decree_are_attacks() {
    let v = vault_with(Arc::new(honest_chain()), settler(confirmed()), cfg());
    // Unregistered decree: the Will never spoke.
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(R::try_from(r.reason).unwrap(), R::DecreeNotRegistered);
    assert_eq!(r.glyph_trace, "S ↓ × ❽ ⚠☠");
    // Unknown trailing field = Mush injection at the wire.
    let mut raw = enc(&proposal(80_000, 2));
    raw.extend_from_slice(&[0xFA, 0x06, 0x01, 0x01]); // field 111, length-delimited
    let r = v.verify_and_settle_bytes(&raw).await;
    assert!(matches!(R::try_from(r.reason).unwrap(), R::ParseUnknownField | R::ParseNonCanonical), "{:?}", r.reason);
    assert_eq!(r.glyph_trace, "S ↑ ◇ ↓ × ❽ ⚠☠");
    // Plain garbage is invalid, not an attack.
    let r = v.verify_and_settle_bytes(&[0xFF, 0xFF]).await;
    assert_eq!(r.glyph_trace, "S ↑ ◇ ↓ ×");
}

#[tokio::test]
async fn registration_replacement_is_an_attack() {
    let v = vault_with(Arc::new(honest_chain()), settler(confirmed()), cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let mut other = decree();
    other.max_price_units += 1;
    let reg = v.register_decree_bytes(&enc(&other)).await;
    assert!(!reg.accepted);
    assert_eq!(Trace::from_registration(&reg).render(), "S ↓ × ❽ ⚠☠");
}

#[tokio::test]
async fn revert_submit_and_partial_traces_follow_the_ledger() {
    let mut chain = honest_chain();
    chain.latest_block = Some(1_000);
    chain.receipts.insert("0xok1".into(), TxReceipt::Success { block: 998 });
    let s = scripted(vec![SettleOutcome::Reverted { tx_hash: "0xrev1".into() }, SettleOutcome::Submitted { tx_hash: "0xok1".into(), raw_tx: "0x02f8".into() }]);
    let v = vault_scripted(Arc::new(chain), s, cfg());
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r1 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 1))).await;
    assert_eq!(r1.status, S::Reverted as i32);
    assert_eq!(r1.glyph_trace, "S ↑ ◇ ↔ ⊛ ↓ ♲", "reverted: nothing moved, the spend returns");
    let r2 = v.verify_and_settle_bytes(&enc(&two_part(72_000, 2, 80_000, 2))).await;
    assert_eq!(R::try_from(r2.reason).unwrap(), R::PartSplitInvalid);
    assert_eq!(r2.glyph_trace, format!("{LYING_GATEWAY}{ATTACK_SUFFIX}"));
    let r3 = v.verify_and_settle_bytes(&enc(&two_part(8_000, 1, 80_000, 3))).await;
    assert_eq!(r3.status, S::Submitted as i32);
    assert_eq!(r3.glyph_trace, "S ↑ ◇ ↔ ⊛ ⛁");
}

#[tokio::test]
async fn settlement_off_is_verified_but_not_sent() {
    use janus_vault::ledger::Ledger;
    use janus_vault::settlement::DisabledSettler;
    let v = janus_vault::vault::Vault::new(
        cfg(),
        Arc::new(honest_chain()),
        Arc::new(DisabledSettler { reason: "off".into() }),
        Arc::new(|| NOW),
        Ledger::open_memory().await.unwrap(),
    );
    assert!(v.register_decree_bytes(&enc(&decree())).await.accepted);
    let r = v.verify_and_settle_bytes(&enc(&proposal(80_000, 1))).await;
    assert_eq!(r.status, S::NotSent as i32);
    // The Perfect Trade up to the vault, then the Void: nothing was sent.
    assert_eq!(r.glyph_trace, "S ↑ ◇ ↔ ⊛ ∅");
    assert!(r.tx_hash.is_empty() && r.amount_units == 0);
}

#[test]
fn docs_lexicon_matches_the_code_row_for_row() {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/LUMINA.md")).unwrap();
    for e in janus_vault::lumina::LEXICON {
        let row = doc
            .lines()
            .find(|l| l.starts_with('|') && l.contains(&format!("| {} |", e.symbol)))
            .unwrap_or_else(|| panic!("docs/LUMINA.md has no row for {} ({})", e.symbol, e.name));
        assert!(row.contains(e.name), "name for {}: {row}", e.symbol);
        assert!(row.contains(e.category.label()), "category for {}: {row}", e.symbol);
        assert!(row.trim_end().ends_with(&format!("| {} |", e.source.label())), "source for {}: {row}", e.symbol);
    }
    assert!(!doc.contains('\u{262D}'), "☭ is deliberately not used anywhere");
    assert!(doc.contains("NOT a credential") || doc.contains("not a credential"));
}

#[test]
fn every_documented_example_trace_parses() {
    for t in [PERFECT_TRADE, LYING_GATEWAY, "S ↑ ◇ ↓↔ × ❽ ⚠☠", "S →↑→ ◇ →↔→ ⊛ →↑", "S →↑→ ◇ →↓↔→ ×"] {
        let (path, _) = parse_trace(t).unwrap();
        assert_eq!(path.first(), Some(&Glyph::Sovereignty), "every tx starts with S");
    }
}
