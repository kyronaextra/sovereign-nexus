//! Lumina: Kyleigh's glyph lexicon, and the glyph trace JANUS emits for every decree.
//!
//! The trace is a *display and audit* layer. It is derived from facts the vault has already decided
//! (a [`Receipt`], a [`RegisterDecreeResponse`], a ledger row, a reconciler event). It never gates,
//! signs, sends or releases anything, and nothing in the settlement path reads it back.
//!
//! ```text
//! S ↑ ◇ ↔ ⊛ ↑          Perfect Trade  (Will, Confirmed, Ghost-Routed, Symmetry Verified, Vault Locked, Settled)
//! S ↑ ◇ ↓↔ ×           Lying Gateway  (symmetry broken, terminated before any money moves)
//! S ↑ ◇ ↓↔ × ❽ ⚠☠      the same, and the failure was an attack: ❽ detected, ⚠☠ defense deployed
//! ```
//!
//! Kyleigh writes the same path with arrows (`S →↑→ ◇ →↔→ ⊛ →↑`); [`Trace::render_long`] produces that
//! form. Every glyph's meaning and who defined it (Kyleigh or Build Bot's proposal) is in [`LEXICON`]
//! and in `docs/LUMINA.md`; a test keeps the two in sync.
//!
//! The owner seal ☿♊♋ ([`OWNER_SEAL`]) is a marker only. It is not a secret and not a credential, and
//! no check anywhere reads it.

use crate::lumina_pb::{Glyph, GlyphStar, GlyphTrace};
use crate::pb::{Receipt, RegisterDecreeResponse, RejectionReason as R, SettlementStatus};

/// Kyleigh's personal code (☿ Mercury, ♊ Gemini, ♋ Cancer). Cosmetic owner/operator seal. NOT a credential.
pub const OWNER_SEAL: &str = "\u{263F}\u{264A}\u{264B}";

/// Where a glyph's meaning comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Defined by Kyleigh.
    Kyleigh,
    /// Kyleigh sent the symbol (and the meaning family); Build Bot proposed which symbol takes which meaning.
    KyleighSymbolProposedAssignment,
    /// Proposed by Build Bot. Needs Kyleigh's approval.
    Proposed,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Kyleigh => "Kyleigh",
            Source::KyleighSymbolProposedAssignment => "Kyleigh symbol, proposed assignment",
            Source::Proposed => "proposed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Vector,
    Anchor,
    Void,
    Star,
    Signal,
    Intent,
    Event,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Vector => "Vector",
            Category::Anchor => "Anchor",
            Category::Void => "Void",
            Category::Star => "Star",
            Category::Signal => "Signal",
            Category::Intent => "Intent",
            Category::Event => "Event",
        }
    }
}

pub struct Entry {
    pub glyph: Glyph,
    pub symbol: &'static str,
    pub name: &'static str,
    pub category: Category,
    pub meaning: &'static str,
    pub source: Source,
}

macro_rules! e {
    ($g:ident, $sym:expr, $name:expr, $cat:ident, $meaning:expr, $src:ident) => {
        Entry { glyph: Glyph::$g, symbol: $sym, name: $name, category: Category::$cat, meaning: $meaning, source: Source::$src }
    };
}

/// The full lexicon, one row per [`Glyph`] (the order is the order of `docs/LUMINA.md`).
pub const LEXICON: &[Entry] = &[
    e!(Ascent, "\u{2191}", "Ascent", Vector, "valid, funds present, intent clear", Kyleigh),
    e!(Descent, "\u{2193}", "Descent", Vector, "invalid / rejection", Kyleigh),
    e!(Symmetry, "\u{2194}", "Symmetry", Vector, "gateway claim matches chain: the Seal of Truth; nothing moves without it", Kyleigh),
    e!(Sovereignty, "S", "Sovereignty", Anchor, "JANA, the will; every tx starts with S", Kyleigh),
    e!(Ghost, "\u{25C7}", "Ghost", Anchor, "IMPER / HERMES: routing, privacy", Kyleigh),
    e!(Vault, "\u{229B}", "Vault", Anchor, "JANUS: law and finality", Kyleigh),
    e!(Terminated, "\u{00D7}", "Terminated", Void, "terminated; nothing moves after this (Kyleigh also writes \u{2613})", Kyleigh),
    e!(NotSent, "\u{2205}", "Not sent", Void, "absence: verified or reserved, but no transaction went out", Proposed),
    e!(Expired, "\u{2298}", "Expired", Void, "absence: the decree's window passed", Proposed),
    e!(StarFalse, "\u{2606}", "Star, unfilled", Star, "a boolean check is false (alias \u{2727})", Kyleigh),
    e!(StarTrue, "\u{2605}", "Star, filled", Star, "a boolean check is true (alias \u{2726})", Kyleigh),
    e!(Attack, "\u{277D}", "Attack", Signal, "an attack was detected", Kyleigh),
    e!(Return, "\u{2672}", "Return", Signal, "return path: the spend is released back, nothing moved", Kyleigh),
    e!(WarningDefense, "\u{26A0}\u{2620}", "Warning, defense deploying", Signal, "a defense engaged against a detected attack", Kyleigh),
    e!(
        OwnerSeal,
        "\u{263F}\u{264A}\u{264B}",
        "Owner seal",
        Signal,
        "Kyleigh's code (Mercury, Gemini, Cancer): owner/operator marker. NOT a credential",
        Kyleigh
    ),
    e!(Partial, "\u{26AC}", "Partial", Intent, "partial: some parts settled, others not", KyleighSymbolProposedAssignment),
    e!(GoodIntent, "\u{26AD}", "Joined", Intent, "joined, good intent: the claim and the chain agree", KyleighSymbolProposedAssignment),
    e!(NotSymmetric, "\u{26AE}", "Separated", Intent, "separated / not symmetric, but no hostility shown", KyleighSymbolProposedAssignment),
    e!(BadIntent, "\u{26AF}", "Bad intent", Intent, "bad intent: the failure is an attack", KyleighSymbolProposedAssignment),
    e!(Rebroadcast, "\u{27F3}", "Re-broadcast", Event, "the stored, already-signed tx was re-broadcast (never re-signed)", Proposed),
    e!(Ledger, "\u{26C1}", "Ledger", Event, "recorded in the durable ledger, waiting for confirmation depth", Proposed),
    e!(ReorgWindow, "\u{263E}", "Reorg window", Event, "a confirmed part was re-checked inside the reorg window and went back to waiting", Proposed),
    e!(Token, "\u{20BF}", "Token", Event, "token allowlist check (drawn in front of its star)", Proposed),
    e!(Warning, "\u{26A0}", "Warning", Signal, "warning alone: needs the operator's eyes, no attack shown", Proposed),
];

/// Extra spellings accepted when reading a trace. They are never emitted.
const ALIASES: &[(&str, Glyph)] = &[("\u{2613}", Glyph::Terminated), ("\u{2726}", Glyph::StarTrue), ("\u{2727}", Glyph::StarFalse)];

pub fn entry(g: Glyph) -> &'static Entry {
    LEXICON.iter().find(|x| x.glyph == g).expect("every Glyph except UNSPECIFIED is in LEXICON")
}

pub fn symbol(g: Glyph) -> &'static str {
    entry(g).symbol
}

fn is_vector(g: Glyph) -> bool {
    matches!(g, Glyph::Ascent | Glyph::Descent | Glyph::Symmetry)
}

/// Why a rejection happened, in glyph terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The wire bytes were refused by the Mush filter / parser.
    Parse,
    /// The decree itself (the Will) is unknown, expired, replaced or invalid.
    Decree,
    /// Symmetry was not established (offline checks or the on-chain check).
    Symmetry,
    /// Symmetry held, but the vault could not finish (ledger down, state drifted).
    Vault,
}

/// How a [`RejectionReason`] reads as a glyph path. Exhaustive on purpose: a new reason cannot be
/// added without deciding its stage and whether it is an attack.
///
/// `attack` is true when the reason can only come from a claim that contradicts the decree, the
/// chain or the parser's rules (a lie), or from a hostile input. Policy limits, outages and the
/// operator's own configuration are failures, not attacks.
pub fn classify(r: R) -> Option<(Stage, bool)> {
    use Stage::*;
    Some(match r {
        R::Unspecified => return None,
        R::ParseMalformed | R::ParseBadVersion | R::ParseBadLength | R::ParseMissingField => (Parse, false),
        R::ParseUnknownField | R::ParseNonCanonical | R::ParseUnknownEnum | R::ParseTooLarge => (Parse, true),
        R::DecreeNotRegistered | R::DecreeAlreadyRegistered => (Decree, true),
        R::DecreeExpired => (Decree, false),
        R::AmountZero => (Symmetry, false),
        R::AmountOverMaxPrice => (Symmetry, true),
        R::MerchantInvalid | R::MerchantDenylisted => (Symmetry, true),
        R::MerchantMismatch | R::ChainMismatch | R::TokenMismatch => (Symmetry, true),
        R::ChainNotAllowed | R::TokenNotAllowlisted => (Symmetry, false),
        R::DeadlineInvalid | R::PerTxLimit | R::DailyLimit | R::PartInvalid | R::ProofInvalid | R::PayerInvalid => (Symmetry, false),
        R::NonceReplay | R::PartSplitInvalid => (Symmetry, true),
        R::OnchainRpcUnavailable | R::OnchainTokenNoCode | R::OnchainDecimalsMismatch => (Symmetry, false),
        R::OnchainChainIdMismatch => (Symmetry, true),
        R::OnchainInsufficientToken | R::OnchainInsufficientGas | R::OnchainBalanceReadFailed => (Symmetry, false),
        R::OnchainMerchantIsContract => (Symmetry, true),
        R::GhostBalance | R::ReportedChainMismatch | R::ReportedNonceMismatch => (Symmetry, true),
        R::SettlementStateChanged | R::LedgerUnavailable => (Vault, false),
    })
}

/// Events that are not a receipt: the reconciler's own moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A stored signed tx was re-broadcast.
    Rebroadcast,
    /// A confirmed part inside the reorg window was re-checked and went back to submitted.
    ReorgReset,
    /// A part's tx reverted or was provably dropped; the spend was released.
    Released,
}

/// The structured glyph trace of one decree outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    pub path: Vec<Glyph>,
    pub attack: bool,
    pub intent: Option<Glyph>,
    pub stars: Vec<(String, bool)>,
}

use Glyph as G;

impl Trace {
    fn new(path: &[Glyph]) -> Self {
        Trace { path: path.to_vec(), attack: false, intent: None, stars: Vec::new() }
    }

    /// The trace of a registration answer (the Will reaching the vault).
    pub fn from_registration(r: &RegisterDecreeResponse) -> Trace {
        if r.accepted {
            let mut t = Trace::new(&[G::Sovereignty, G::Ascent]);
            t.intent = Some(G::GoodIntent);
            return t;
        }
        let reason = R::try_from(r.reason).unwrap_or(R::Unspecified);
        match classify(reason) {
            Some((Stage::Decree, _)) if reason == R::DecreeExpired => Self::with_attack(&[G::Sovereignty, G::Descent, G::Expired], false),
            Some((_, attack)) => Self::with_attack(&[G::Sovereignty, G::Descent, G::Terminated], attack),
            None => Self::with_attack(&[G::Sovereignty, G::Descent, G::Terminated], false),
        }
    }

    fn with_attack(path: &[Glyph], attack: bool) -> Trace {
        let mut t = Trace::new(path);
        t.attack = attack;
        t.intent = Some(if attack { G::BadIntent } else { G::NotSymmetric });
        t
    }

    /// The trace of one receipt. Pure function of the receipt: status, reason and the symmetry checks.
    pub fn from_receipt(r: &Receipt) -> Trace {
        let status = SettlementStatus::try_from(r.status).unwrap_or(SettlementStatus::Unspecified);
        let reason = R::try_from(r.reason).unwrap_or(R::Unspecified);
        let sym = r.symmetry.as_ref();
        let stars: Vec<(String, bool)> = sym.map(|s| s.checks.iter().map(|c| (c.name.clone(), c.passed)).collect()).unwrap_or_default();
        let mut t = Self::receipt_path(status, reason, sym.map(|s| s.ok), sym.map(|s| s.checks.as_slice()).unwrap_or(&[]));
        t.stars = stars;
        t
    }

    fn receipt_path(status: SettlementStatus, reason: R, sym_ok: Option<bool>, checks: &[crate::pb::SymmetryCheck]) -> Trace {
        use SettlementStatus as S;
        let failed_attack = checks.iter().filter(|c| !c.passed).any(|c| R::try_from(c.reason).ok().and_then(classify).is_some_and(|(_, a)| a));

        // Symmetry was not established.
        if sym_ok != Some(true) {
            let stage = classify(reason);
            return match stage {
                Some((Stage::Parse, attack)) => Self::with_attack(&[G::Sovereignty, G::Ascent, G::Ghost, G::Descent, G::Terminated], attack),
                Some((Stage::Decree, _)) if reason == R::DecreeExpired => Self::with_attack(&[G::Sovereignty, G::Descent, G::Expired], false),
                Some((Stage::Decree, attack)) => Self::with_attack(&[G::Sovereignty, G::Descent, G::Terminated], attack),
                Some((Stage::Symmetry | Stage::Vault, attack)) => {
                    Self::with_attack(&[G::Sovereignty, G::Ascent, G::Ghost, G::Descent, G::Symmetry, G::Terminated], attack || failed_attack)
                }
                None => Self::with_attack(&[G::Sovereignty, G::Ascent, G::Ghost, G::Descent, G::Symmetry, G::Terminated], failed_attack),
            };
        }

        // Symmetry held: S ↑ ◇ ↔ ⊛ then what the vault did.
        let head = [G::Sovereignty, G::Ascent, G::Ghost, G::Symmetry, G::Vault];
        let tail: &[Glyph] = match status {
            S::Confirmed => &[G::Ascent],
            S::Submitted => &[G::Ledger],
            S::Partial => &[G::Partial],
            S::Reverted => &[G::Descent, G::Return],
            S::NotSent | S::Rejected | S::Unspecified if reason != R::Unspecified => &[G::Descent, G::Terminated],
            S::NotSent | S::Unspecified => &[G::NotSent],
            S::Rejected => &[G::Descent, G::Terminated],
        };
        let mut path = head.to_vec();
        path.extend_from_slice(tail);
        let mut t = Trace::new(&path);
        t.intent = Some(match status {
            S::Partial => G::Partial,
            S::Reverted => G::NotSymmetric,
            _ if reason != R::Unspecified => G::NotSymmetric,
            _ => G::GoodIntent,
        });
        t
    }

    /// The trace of one open ledger part, for `ledger-report`.
    /// `status` is the ledger's text ("reserved" / "submitted"); `legacy` rows cannot be reconciled.
    pub fn from_open_part(status: &str, legacy: bool) -> Trace {
        let head = [G::Sovereignty, G::Ascent, G::Ghost, G::Symmetry, G::Vault];
        let mut path = head.to_vec();
        path.push(if status == "submitted" { G::Ledger } else { G::NotSent });
        if legacy {
            path.push(G::Warning);
        }
        let mut t = Trace::new(&path);
        t.intent = Some(if legacy { G::NotSymmetric } else { G::GoodIntent });
        t
    }

    /// The trace of a reconciler move.
    pub fn from_event(e: Event) -> Trace {
        let head = [G::Sovereignty, G::Ascent, G::Ghost, G::Symmetry, G::Vault];
        let tail: &[Glyph] = match e {
            Event::Rebroadcast => &[G::Rebroadcast],
            Event::ReorgReset => &[G::ReorgWindow, G::Ledger],
            Event::Released => &[G::Descent, G::Return],
        };
        let mut path = head.to_vec();
        path.extend_from_slice(tail);
        Trace::new(&path)
    }

    /// The path only, e.g. `S ↑ ◇ ↓↔ ×`. Adjacent vectors form one compound (`↓↔`).
    pub fn path_string(&self) -> String {
        let mut out = String::new();
        let mut prev: Option<Glyph> = None;
        for &g in &self.path {
            if let Some(p) = prev {
                if !(is_vector(p) && is_vector(g)) {
                    out.push(' ');
                }
            }
            out.push_str(symbol(g));
            prev = Some(g);
        }
        out
    }

    /// The compact trace JANUS emits: the path, then ` ❽ ⚠☠` when an attack was detected.
    pub fn render(&self) -> String {
        let mut s = self.path_string();
        if self.attack {
            s.push(' ');
            s.push_str(symbol(G::Attack));
            s.push(' ');
            s.push_str(symbol(G::WarningDefense));
        }
        s
    }

    /// Kyleigh's arrow form: `S →↑→ ◇ →↔→ ⊛ →↑`. A vector is wrapped in arrows; a final vector has no trailing arrow.
    pub fn render_long(&self) -> String {
        let mut groups: Vec<(bool, String)> = Vec::new();
        for &g in &self.path {
            match groups.last_mut() {
                Some((true, s)) if is_vector(g) => s.push_str(symbol(g)),
                _ => groups.push((is_vector(g), symbol(g).to_string())),
            }
        }
        let n = groups.len();
        let mut parts: Vec<String> = groups
            .into_iter()
            .enumerate()
            .map(|(i, (vec, s))| {
                if vec {
                    if i + 1 == n {
                        format!("\u{2192}{s}")
                    } else {
                        format!("\u{2192}{s}\u{2192}")
                    }
                } else {
                    s
                }
            })
            .collect();
        if self.attack {
            parts.push(symbol(G::Attack).into());
            parts.push(symbol(G::WarningDefense).into());
        }
        parts.join(" ")
    }

    /// One star per boolean check, in check order: ★ passed, ☆ failed. The token allowlist star is drawn as ₿★ / ₿☆.
    pub fn stars_line(&self) -> String {
        self.stars
            .iter()
            .map(|(name, ok)| {
                let star = symbol(if *ok { G::StarTrue } else { G::StarFalse });
                if name == "token_allowlisted" {
                    format!("{}{star}", symbol(G::Token))
                } else {
                    star.to_string()
                }
            })
            .collect()
    }

    /// The intent glyph (⚭ ⚯ ⚮ ⚬) as a string, or empty.
    pub fn intent_symbol(&self) -> &'static str {
        self.intent.map(symbol).unwrap_or("")
    }

    /// The structured proto form.
    pub fn to_proto(&self) -> GlyphTrace {
        GlyphTrace {
            path: self.path.iter().map(|g| *g as i32).collect(),
            attack: self.attack,
            intent: self.intent.map(|g| g as i32).unwrap_or(0),
            stars: self.stars.iter().map(|(c, v)| GlyphStar { check: c.clone(), value: *v }).collect(),
            rendered: self.render(),
        }
    }
}

/// Read a trace string back into glyphs, accepting the compact and the arrow form, the aliases
/// (☓ ✦ ✧) and text/emoji variation selectors. Returns `(path, attack_suffix_present)`.
pub fn parse_trace(s: &str) -> Result<(Vec<Glyph>, bool), String> {
    let cleaned: String = s.chars().filter(|c| !matches!(c, '\u{FE0E}' | '\u{FE0F}' | '\u{2192}' | ' ')).collect();
    // Longest symbols first so ⚠☠ and ☿♊♋ win over any single glyph they contain.
    let mut table: Vec<(&str, Glyph)> = LEXICON.iter().map(|e| (e.symbol, e.glyph)).collect();
    table.extend(ALIASES.iter().copied());
    table.sort_by_key(|(sym, _)| std::cmp::Reverse(sym.chars().count()));
    let mut rest = cleaned.as_str();
    let mut out = Vec::new();
    'outer: while !rest.is_empty() {
        for (sym, g) in &table {
            if let Some(r) = rest.strip_prefix(sym) {
                out.push(*g);
                rest = r;
                continue 'outer;
            }
        }
        return Err(format!("unknown glyph at {rest:?}"));
    }
    let attack = out.ends_with(&[Glyph::Attack, Glyph::WarningDefense]);
    if attack {
        out.truncate(out.len() - 2);
    }
    Ok((out, attack))
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    #[test]
    fn lexicon_has_one_row_per_glyph() {
        for v in 1..=24 {
            let g = Glyph::try_from(v).expect("contiguous");
            assert_eq!(LEXICON.iter().filter(|e| e.glyph == g).count(), 1, "{g:?}");
        }
        assert_eq!(LEXICON.len(), 24);
        assert!(Glyph::try_from(25).is_err(), "a new glyph needs a LEXICON row and a docs row");
    }

    #[test]
    fn symbols_are_unique_and_the_political_one_is_absent() {
        let mut seen = std::collections::HashSet::new();
        for e in LEXICON {
            assert!(seen.insert(e.symbol), "duplicate symbol {}", e.symbol);
            assert_ne!(e.symbol, "\u{262D}", "the hammer and sickle is deliberately not used");
        }
        assert_eq!(OWNER_SEAL, symbol(Glyph::OwnerSeal));
        assert_eq!(OWNER_SEAL, "☿♊♋");
    }

    #[test]
    fn kyleigh_examples_render_exactly() {
        let perfect = Trace::new(&[G::Sovereignty, G::Ascent, G::Ghost, G::Symmetry, G::Vault, G::Ascent]);
        assert_eq!(perfect.render(), "S ↑ ◇ ↔ ⊛ ↑");
        assert_eq!(perfect.render_long(), "S →↑→ ◇ →↔→ ⊛ →↑");
        let lying = Trace::new(&[G::Sovereignty, G::Ascent, G::Ghost, G::Descent, G::Symmetry, G::Terminated]);
        assert_eq!(lying.render(), "S ↑ ◇ ↓↔ ×");
        assert_eq!(lying.render_long(), "S →↑→ ◇ →↓↔→ ×");
    }

    #[test]
    fn parse_round_trips_and_accepts_aliases() {
        for t in [
            Trace::new(&[G::Sovereignty, G::Ascent, G::Ghost, G::Symmetry, G::Vault, G::Ascent]),
            Trace { attack: true, ..Trace::new(&[G::Sovereignty, G::Ascent, G::Ghost, G::Descent, G::Symmetry, G::Terminated]) },
            Trace::new(&[G::Sovereignty, G::Ascent, G::Ghost, G::Symmetry, G::Vault, G::Descent, G::Return]),
        ] {
            for s in [t.render(), t.render_long()] {
                let (p, a) = parse_trace(&s).unwrap();
                assert_eq!((p, a), (t.path.clone(), t.attack), "{s}");
            }
        }
        // Kyleigh's spellings: ☓ for ×, ✦ for a filled star, variation selectors from her keyboard.
        assert_eq!(parse_trace("S →↑→ ◇ →↓↔→ ☓").unwrap().0.last(), Some(&G::Terminated));
        assert_eq!(parse_trace("\u{2726}\u{2727}").unwrap().0, vec![G::StarTrue, G::StarFalse]);
        assert_eq!(parse_trace("⚠\u{FE0E}☠\u{FE0E}").unwrap().0, vec![G::WarningDefense]);
        assert!(parse_trace("S ☭").is_err());
    }

    #[test]
    fn every_reason_has_a_stage() {
        let mut n = 0;
        for v in 0..=70 {
            if let Ok(r) = R::try_from(v) {
                n += 1;
                assert_eq!(classify(r).is_none(), r == R::Unspecified, "{r:?}");
            }
        }
        assert!(n > 40);
        assert_eq!(classify(R::ReportedChainMismatch), Some((Stage::Symmetry, true)));
        assert_eq!(classify(R::PerTxLimit), Some((Stage::Symmetry, false)), "a policy limit is a failure, not an attack");
        assert_eq!(classify(R::OnchainRpcUnavailable), Some((Stage::Symmetry, false)), "an outage is not an attack");
        assert_eq!(classify(R::ParseUnknownField), Some((Stage::Parse, true)), "Mush injection is an attack");
    }

    fn receipt(status: SettlementStatus, reason: R, sym: Option<bool>) -> Receipt {
        Receipt {
            status: status as i32,
            reason: reason as i32,
            symmetry: sym.map(|ok| crate::pb::SymmetryResult { ok, onchain_checked: ok, checks: Vec::new() }),
            ..Default::default()
        }
    }

    #[test]
    fn receipts_map_to_the_documented_traces() {
        use SettlementStatus as S;
        let t = |r: Receipt| Trace::from_receipt(&r).render();
        assert_eq!(t(receipt(S::Confirmed, R::Unspecified, Some(true))), "S ↑ ◇ ↔ ⊛ ↑");
        assert_eq!(t(receipt(S::Submitted, R::Unspecified, Some(true))), "S ↑ ◇ ↔ ⊛ ⛁");
        assert_eq!(t(receipt(S::Partial, R::Unspecified, Some(true))), "S ↑ ◇ ↔ ⊛ ⚬");
        assert_eq!(t(receipt(S::NotSent, R::Unspecified, Some(true))), "S ↑ ◇ ↔ ⊛ ∅");
        assert_eq!(t(receipt(S::Reverted, R::Unspecified, Some(true))), "S ↑ ◇ ↔ ⊛ ↓ ♲");
        assert_eq!(t(receipt(S::NotSent, R::SettlementStateChanged, Some(true))), "S ↑ ◇ ↔ ⊛ ↓ ×");
        assert_eq!(t(receipt(S::Rejected, R::PerTxLimit, Some(false))), "S ↑ ◇ ↓↔ ×");
        assert_eq!(t(receipt(S::Rejected, R::MerchantMismatch, Some(false))), "S ↑ ◇ ↓↔ × ❽ ⚠☠");
        assert_eq!(t(receipt(S::Rejected, R::DecreeNotRegistered, Some(false))), "S ↓ × ❽ ⚠☠");
        assert_eq!(t(receipt(S::Rejected, R::DecreeExpired, Some(false))), "S ↓ ⊘");
        assert_eq!(t(receipt(S::Rejected, R::ParseUnknownField, None)), "S ↑ ◇ ↓ × ❽ ⚠☠");
        assert_eq!(t(receipt(S::Rejected, R::ParseMalformed, None)), "S ↑ ◇ ↓ ×");
        assert_eq!(t(receipt(S::Rejected, R::LedgerUnavailable, None)), "S ↑ ◇ ↓↔ ×");
        // Intent glyphs: ⚭ good, ⚯ bad, ⚮ not symmetric, ⚬ partial.
        assert_eq!(Trace::from_receipt(&receipt(S::Confirmed, R::Unspecified, Some(true))).intent_symbol(), "⚭");
        assert_eq!(Trace::from_receipt(&receipt(S::Rejected, R::TokenMismatch, Some(false))).intent_symbol(), "⚯");
        assert_eq!(Trace::from_receipt(&receipt(S::Rejected, R::DeadlineInvalid, Some(false))).intent_symbol(), "⚮");
        assert_eq!(Trace::from_receipt(&receipt(S::Partial, R::Unspecified, Some(true))).intent_symbol(), "⚬");
    }

    #[test]
    fn an_attack_is_also_found_in_the_failed_checks() {
        // The first failure is a limit (not an attack) but a later failed check is a lie: attack.
        let r = Receipt {
            status: SettlementStatus::Rejected as i32,
            reason: R::PerTxLimit as i32,
            symmetry: Some(crate::pb::SymmetryResult {
                ok: false,
                onchain_checked: false,
                checks: vec![
                    crate::pb::SymmetryCheck { name: "per_tx_limit".into(), passed: false, reason: R::PerTxLimit as i32 },
                    crate::pb::SymmetryCheck { name: "token_allowlisted".into(), passed: false, reason: R::TokenNotAllowlisted as i32 },
                    crate::pb::SymmetryCheck { name: "merchant_matches_decree".into(), passed: false, reason: R::MerchantMismatch as i32 },
                    crate::pb::SymmetryCheck { name: "nonce_unused".into(), passed: true, reason: 0 },
                ],
            }),
            ..Default::default()
        };
        let t = Trace::from_receipt(&r);
        assert_eq!(t.render(), "S ↑ ◇ ↓↔ × ❽ ⚠☠");
        assert_eq!(t.stars_line(), "☆₿☆☆★");
    }

    #[test]
    fn registration_traces() {
        let ok = RegisterDecreeResponse { accepted: true, reason: 0, message: String::new() };
        assert_eq!(Trace::from_registration(&ok).render(), "S ↑");
        let bad = |r: R| Trace::from_registration(&RegisterDecreeResponse { accepted: false, reason: r as i32, message: String::new() }).render();
        assert_eq!(bad(R::DecreeAlreadyRegistered), "S ↓ × ❽ ⚠☠");
        assert_eq!(bad(R::DecreeExpired), "S ↓ ⊘");
        assert_eq!(bad(R::AmountZero), "S ↓ ×");
    }

    #[test]
    fn report_rows_and_events() {
        assert_eq!(Trace::from_open_part("submitted", false).render(), "S ↑ ◇ ↔ ⊛ ⛁");
        assert_eq!(Trace::from_open_part("reserved", false).render(), "S ↑ ◇ ↔ ⊛ ∅");
        assert_eq!(Trace::from_open_part("submitted", true).render(), "S ↑ ◇ ↔ ⊛ ⛁ ⚠");
        assert_eq!(Trace::from_event(Event::Rebroadcast).render(), "S ↑ ◇ ↔ ⊛ ⟳");
        assert_eq!(Trace::from_event(Event::ReorgReset).render(), "S ↑ ◇ ↔ ⊛ ☾ ⛁");
        assert_eq!(Trace::from_event(Event::Released).render(), "S ↑ ◇ ↔ ⊛ ↓ ♲");
    }

    #[test]
    fn proto_form_round_trips() {
        let t = Trace::from_receipt(&receipt(SettlementStatus::Rejected, R::MerchantMismatch, Some(false)));
        let p = t.to_proto();
        let back = GlyphTrace::decode(p.encode_to_vec().as_slice()).unwrap();
        assert_eq!(back, p);
        assert!(back.attack && back.rendered == "S ↑ ◇ ↓↔ × ❽ ⚠☠");
    }
}
