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
//! the token (on JANUS's allowlist, USDC by default; code present; decimals match), the payer's token and gas balances,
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
//!
//! A `VerifiedDecree` is single-use: `settle` consumes it, so one verification can pay at most once
//!
//! ```compile_fail,E0382
//! use janus_vault::settlement::{DisabledSettler, Settler};
//! async fn pay_twice(s: DisabledSettler, v: janus_vault::symmetry::VerifiedDecree) {
//!     s.settle(v).await;
//!     s.settle(v).await;
//! }
//! ```
//!
//! and it cannot be copied:
//!
//! ```compile_fail,E0277
//! use janus_vault::symmetry::VerifiedDecree;
//! fn dup(v: &VerifiedDecree) -> VerifiedDecree { Clone::clone(v) }
//! ```
//!
//! The crate-internal test constructor does not exist outside `cargo test` of this crate:
//!
//! ```compile_fail,E0599
//! use alloy::primitives::{Address, U256};
//! use janus_vault::chain::ChainKind;
//! let _ = janus_vault::symmetry::VerifiedDecree::for_test(ChainKind::Real, Address::ZERO, Address::ZERO, 1, U256::ZERO, 0);
//! ```

pub mod pb {
    //! Generated from shared-proto/nexus.proto (see shared-proto/generate.sh). Do not edit.
    #![allow(clippy::all)]
    include!("../../shared-proto/generated/rust/nexus.v1.rs");
}

pub mod lumina_pb {
    //! Generated from shared-proto/lumina.proto (Kyleigh's glyph lexicon; see docs/LUMINA.md).
    #![allow(clippy::all)]
    include!("../../shared-proto/generated/rust/lumina.v1.rs");
}

pub mod chain;
pub mod config;
pub mod eip3009;
pub mod grpc;
pub mod ledger;
pub mod lumina;
pub mod parser;
pub mod settlement;
pub mod symmetry;
pub mod vault;

pub const ARBITRUM_SEPOLIA_CHAIN_ID: u64 = 421_614;
pub const ARBITRUM_ONE_CHAIN_ID: u64 = 42_161;
