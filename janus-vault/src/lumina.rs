//! PLACEHOLDER SL-X glyph state machine (see shared-proto/lumina.proto). OPEN QUESTION:
//! the brief does not define SL-X glyphs; this assumes a glyph = a decree's lifecycle state.
//! Nothing in settlement depends on this module.

use crate::lumina_pb::GlyphState as G;

pub fn transition_allowed(from: G, to: G) -> bool {
    matches!(
        (from, to),
        (G::Drafted, G::Registered)
            | (G::Registered, G::Proposed)
            | (G::Registered, G::Expired)
            | (G::Proposed, G::Verified)
            | (G::Proposed, G::Rejected)
            | (G::Verified, G::Settled)
            | (G::Verified, G::NotSent)
    )
}

pub fn is_terminal(s: G) -> bool {
    matches!(s, G::Settled | G::NotSent | G::Rejected | G::Expired)
}
