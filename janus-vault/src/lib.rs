//! JANUS (The Law): the Sovereign Nexus vault.
//!
//! Pipeline, enforced by the type system:
//!
//! ```text
//! raw bytes ──parser.rs──▶ ParsedDecree / ParsedProposal      (strict W4Roman deserializer, Mush filter)
//!           ──symmetry.rs─▶ VerifiedDecree                      (offline symmetry + MANDATORY on-chain check)
//!           ──settlement.rs (Settler::settle(VerifiedDecree))   (only entry point to signing)
//! ```
//!
//! `VerifiedDecree` has private fields and no public constructor. The only code that can create
//! one is `symmetry::verify`, and it only does so after JANUS's own RPC has confirmed the chain id,
//! the USDC contract (code + exact Circle address + decimals = 6), the payer's USDC and gas balances,
//! the payer's nonce, and that the merchant is not a contract (unless allowlisted). Nothing IMPER
//! (HERMES) reports is trusted. There is no runtime flag that skips this.
//!
//! Outside `symmetry.rs` a `VerifiedDecree` cannot be built:
//!
//! ```compile_fail,E0451
//! let v = janus_vault::symmetry::VerifiedDecree { amount_units: 1, ..todo!() };
//! ```
//!
//! and settlement cannot be called with anything else (e.g. an unverified, merely parsed proposal):
//!
//! ```compile_fail,E0308
//! use janus_vault::settlement::{DisabledSettler, Settler};
//! async fn skip_symmetry(s: DisabledSettler, p: janus_vault::parser::ParsedProposal) {
//!     s.settle(p).await;
//! }
//! ```

pub mod pb {
    //! Generated from shared-proto/nexus.proto (see shared-proto/generate.sh). Do not edit.
    #![allow(clippy::all)]
    include!("../../shared-proto/generated/rust/nexus.v1.rs");
}

pub mod lumina_pb {
    //! Generated from shared-proto/lumina.proto (PLACEHOLDER SL-X glyph state machine).
    #![allow(clippy::all)]
    include!("../../shared-proto/generated/rust/lumina.v1.rs");
}

pub mod chain;
pub mod config;
pub mod grpc;
pub mod ledger;
pub mod lumina;
pub mod parser;
pub mod settlement;
pub mod symmetry;
pub mod vault;

pub const ARBITRUM_SEPOLIA_CHAIN_ID: u64 = 421_614;
pub const ARBITRUM_ONE_CHAIN_ID: u64 = 42_161;

// Test-only bridge release policy; never included in the running vault.
#[cfg(test)]
mod bridge_signer;
