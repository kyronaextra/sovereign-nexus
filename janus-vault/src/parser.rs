//! W4Roman binary deserializer (the wire-level "Mush" filter).
//!
//! prost on its own is lenient: it silently drops unknown fields, accepts duplicates (last wins)
//! and accepts non-minimal encodings. A W4Roman Decree must be deterministic, so JANUS adds:
//!
//! 1. a size cap ([`MAX_DECREE_BYTES`]);
//! 2. a wire scan against the schema: unknown field numbers, wrong wire types, groups, duplicate or
//!    out-of-order fields, and truncated input are rejected (nested messages too);
//! 3. a canonical round-trip: `encode(decode(bytes)) == bytes`, so explicit defaults, non-minimal
//!    varints and any other second encoding of the same value are rejected;
//! 4. semantic checks: version = 1, fixed lengths for ids/addresses/hashes, known non-zero enums.
//!
//! The same checks run inside the gRPC transport ([`StrictCodec`]), so no handler ever sees a
//! leniently-decoded message.

use alloy::primitives::Address;
use prost::bytes::Buf;
use prost::Message;
use std::marker::PhantomData;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::Status;

use crate::pb::{AssetClass, IntentClass, Priority, ProofType, RejectionReason, SettlementProposal, W4RomanDecree};

pub const W4ROMAN_VERSION: u32 = 1;
pub const MAX_DECREE_BYTES: usize = 4096;

/// A typed rejection. `reason` is the machine-readable code; `detail` is for humans/logs only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub reason: RejectionReason,
    pub detail: String,
}

impl Rejection {
    pub fn new(reason: RejectionReason, detail: impl Into<String>) -> Self {
        Self { reason, detail: detail.into() }
    }
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.reason.as_str_name(), self.detail)
    }
}

// ------------------------------------------------------------------------------------------
// Wire schema
// ------------------------------------------------------------------------------------------

const VARINT: u8 = 0;
const LEN: u8 = 2;

#[derive(Debug)]
pub struct FieldSpec {
    pub num: u32,
    pub wire: u8,
    pub nested: Option<&'static [FieldSpec]>,
}

const fn f(num: u32, wire: u8) -> FieldSpec {
    FieldSpec { num, wire, nested: None }
}

pub static DECREE_FIELDS: &[FieldSpec] =
    &[f(1, VARINT), f(2, LEN), f(3, VARINT), f(4, VARINT), f(5, VARINT), f(6, VARINT), f(7, VARINT), f(8, VARINT), f(9, LEN), f(10, LEN), f(11, LEN)];
pub static PROOF_FIELDS: &[FieldSpec] = &[f(1, VARINT), f(2, LEN)];
pub static REPORTED_FIELDS: &[FieldSpec] = &[f(1, VARINT), f(2, VARINT), f(3, VARINT)];
pub static PROPOSAL_FIELDS: &[FieldSpec] = &[
    f(1, VARINT),
    f(2, LEN),
    f(3, LEN),
    f(4, VARINT),
    f(5, VARINT),
    f(6, LEN),
    FieldSpec { num: 7, wire: LEN, nested: Some(PROOF_FIELDS) },
    f(8, LEN),
    f(9, VARINT),
    f(10, VARINT),
    f(11, VARINT),
    FieldSpec { num: 12, wire: LEN, nested: Some(REPORTED_FIELDS) },
    f(13, VARINT),
];

/// Message types that may arrive at JANUS. Each declares its exact wire schema.
pub trait W4Mold: Message + Default + Sized {
    const NAME: &'static str;
    fn schema() -> &'static [FieldSpec];
}

impl W4Mold for W4RomanDecree {
    const NAME: &'static str = "W4RomanDecree";
    fn schema() -> &'static [FieldSpec] {
        DECREE_FIELDS
    }
}

impl W4Mold for SettlementProposal {
    const NAME: &'static str = "SettlementProposal";
    fn schema() -> &'static [FieldSpec] {
        PROPOSAL_FIELDS
    }
}

fn malformed(d: impl Into<String>) -> Rejection {
    Rejection::new(RejectionReason::ParseMalformed, d)
}

fn read_varint(buf: &[u8], pos: &mut usize) -> Result<u64, Rejection> {
    let mut v: u64 = 0;
    for i in 0..10 {
        let Some(&b) = buf.get(*pos) else { return Err(malformed("truncated varint")) };
        *pos += 1;
        if i == 9 && b > 1 {
            return Err(malformed("varint overflow"));
        }
        v |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err(malformed("varint too long"))
}

/// Walks the wire format and rejects anything outside the schema.
pub fn scan(buf: &[u8], schema: &[FieldSpec], depth: u8) -> Result<(), Rejection> {
    if depth > 2 {
        return Err(malformed("nesting too deep"));
    }
    let mut pos = 0usize;
    let mut last = 0u32;
    while pos < buf.len() {
        let key = read_varint(buf, &mut pos)?;
        let num = (key >> 3) as u32;
        let wire = (key & 7) as u8;
        if num == 0 || key >> 3 > u64::from(u32::MAX >> 3) {
            return Err(malformed("invalid field number"));
        }
        let Some(spec) = schema.iter().find(|s| s.num == num) else {
            return Err(Rejection::new(RejectionReason::ParseUnknownField, format!("unknown field #{num} (wire type {wire})")));
        };
        if wire != spec.wire {
            return Err(malformed(format!("field #{num}: wire type {wire}, expected {}", spec.wire)));
        }
        if num <= last {
            return Err(Rejection::new(RejectionReason::ParseNonCanonical, format!("field #{num} duplicated or out of order")));
        }
        last = num;
        match wire {
            VARINT => {
                read_varint(buf, &mut pos)?;
            }
            LEN => {
                let len = read_varint(buf, &mut pos)? as usize;
                let end = pos.checked_add(len).filter(|e| *e <= buf.len()).ok_or_else(|| malformed(format!("field #{num}: length past end")))?;
                if let Some(nested) = spec.nested {
                    scan(&buf[pos..end], nested, depth + 1)?;
                }
                pos = end;
            }
            _ => return Err(malformed("unsupported wire type")),
        }
    }
    Ok(())
}

/// Size cap + schema scan + prost decode + canonical round-trip. Generic over JANUS's inbound types.
pub fn strict_decode<M: W4Mold>(bytes: &[u8]) -> Result<M, Rejection> {
    if bytes.len() > MAX_DECREE_BYTES {
        return Err(Rejection::new(RejectionReason::ParseTooLarge, format!("{} bytes > {MAX_DECREE_BYTES}", bytes.len())));
    }
    scan(bytes, M::schema(), 0)?;
    let m = M::decode(bytes).map_err(|e| malformed(format!("{}: {e}", M::NAME)))?;
    if m.encode_to_vec() != bytes {
        return Err(Rejection::new(RejectionReason::ParseNonCanonical, format!("{} is not canonically encoded", M::NAME)));
    }
    Ok(m)
}

// ------------------------------------------------------------------------------------------
// Semantic parse into typed values
// ------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reported {
    pub chain_id: u64,
    pub payer_token_units: u64,
    pub payer_nonce: u64,
}

/// A decree that passed the strict parser. Read-only; only `parse_decree` builds one.
#[derive(Debug, Clone, PartialEq, Eq)]
// Deliberate seal: only the parser can build this (kept explicit rather than #[non_exhaustive]).
#[allow(clippy::manual_non_exhaustive)]
pub struct ParsedDecree {
    pub decree_id: [u8; 16],
    pub intent_class: IntentClass,
    pub asset: AssetClass,
    pub priority: Priority,
    pub max_price_units: u64,
    pub expires_at_unix: i64,
    pub chain_id: u64,
    pub token: Address,
    pub payer: Address,
    pub merchant: Option<Address>,
    _sealed: (),
}

/// A proposal that passed the strict parser. Read-only; only `parse_proposal` builds one.
/// Passing the parser does NOT make it payable: settlement needs a `symmetry::VerifiedDecree`.
#[derive(Debug, Clone, PartialEq, Eq)]
// Deliberate seal: only the parser can build this (kept explicit rather than #[non_exhaustive]).
#[allow(clippy::manual_non_exhaustive)]
pub struct ParsedProposal {
    pub decree_id: [u8; 16],
    pub merchant: Address,
    pub amount_units: u64,
    pub chain_id: u64,
    pub token: Address,
    pub proof_type: ProofType,
    pub sha256_commitment: [u8; 32],
    pub proposal_nonce: [u8; 16],
    pub deadline_unix: i64,
    pub part: u32,
    pub total_parts: u32,
    /// Whole deal price across all parts (== amount_units for a single-part payment).
    pub total_amount_units: u64,
    pub reported: Option<Reported>,
    pub(crate) _sealed: (),
}

fn fixed<const N: usize>(field: &str, b: &[u8]) -> Result<[u8; N], Rejection> {
    if b.is_empty() {
        return Err(Rejection::new(RejectionReason::ParseMissingField, format!("{field} is required")));
    }
    b.try_into().map_err(|_| Rejection::new(RejectionReason::ParseBadLength, format!("{field}: {} bytes, expected {N}", b.len())))
}

fn addr(field: &str, b: &[u8]) -> Result<Address, Rejection> {
    Ok(Address::from(fixed::<20>(field, b)?))
}

fn known_enum<E: TryFrom<i32>>(field: &str, v: i32) -> Result<E, Rejection> {
    if v == 0 {
        return Err(Rejection::new(RejectionReason::ParseMissingField, format!("{field} is required")));
    }
    E::try_from(v).map_err(|_| Rejection::new(RejectionReason::ParseUnknownEnum, format!("{field}: unknown value {v}")))
}

fn version(v: u32) -> Result<(), Rejection> {
    if v != W4ROMAN_VERSION {
        return Err(Rejection::new(RejectionReason::ParseBadVersion, format!("version {v}, expected {W4ROMAN_VERSION}")));
    }
    Ok(())
}

pub fn parse_decree(bytes: &[u8]) -> Result<ParsedDecree, Rejection> {
    let d: W4RomanDecree = strict_decode(bytes)?;
    version(d.version)?;
    let merchant = if d.merchant_address.is_empty() { None } else { Some(addr("merchant_address", &d.merchant_address)?) };
    Ok(ParsedDecree {
        decree_id: fixed("decree_id", &d.decree_id)?,
        intent_class: known_enum("intent_class", d.intent_class)?,
        asset: known_enum("asset", d.asset)?,
        priority: known_enum("priority", d.priority)?,
        max_price_units: d.max_price_units,
        expires_at_unix: d.expires_at_unix,
        chain_id: d.chain_id,
        token: addr("token_address", &d.token_address)?,
        payer: addr("payer_address", &d.payer_address)?,
        merchant,
        _sealed: (),
    })
}

pub fn parse_proposal(bytes: &[u8]) -> Result<ParsedProposal, Rejection> {
    let p: SettlementProposal = strict_decode(bytes)?;
    version(p.version)?;
    let proof = p.proof.as_ref().ok_or_else(|| Rejection::new(RejectionReason::ParseMissingField, "proof is required (Quality Floor)"))?;
    Ok(ParsedProposal {
        decree_id: fixed("decree_id", &p.decree_id)?,
        merchant: addr("merchant_address", &p.merchant_address)?,
        amount_units: p.amount_units,
        chain_id: p.chain_id,
        token: addr("token_address", &p.token_address)?,
        proof_type: known_enum("proof.type", proof.r#type)?,
        sha256_commitment: fixed("proof.sha256_commitment", &proof.sha256_commitment)?,
        proposal_nonce: fixed("proposal_nonce", &p.proposal_nonce)?,
        deadline_unix: p.deadline_unix,
        part: p.part,
        total_parts: p.total_parts,
        total_amount_units: p.total_amount_units,
        reported: p.reported.map(|r| Reported { chain_id: r.chain_id, payer_token_units: r.payer_token_units, payer_nonce: r.payer_nonce }),
        _sealed: (),
    })
}

// ------------------------------------------------------------------------------------------
// gRPC codec: strict decode for every inbound request
// ------------------------------------------------------------------------------------------

/// tonic codec used by the generated JANUS server stubs (shared-proto/generate.sh sets
/// `codec_path = crate::parser::StrictCodec`). Inbound messages go through [`strict_decode`];
/// a wire-level violation becomes `INVALID_ARGUMENT` with the RejectionReason name as prefix.
pub struct StrictCodec<T, U>(PhantomData<(T, U)>);

impl<T, U> Default for StrictCodec<T, U> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T, U> Codec for StrictCodec<T, U>
where
    T: Message + Send + 'static,
    U: W4Mold + Send + 'static,
{
    type Encode = T;
    type Decode = U;
    type Encoder = StrictEncoder<T>;
    type Decoder = StrictDecoder<U>;
    fn encoder(&mut self) -> Self::Encoder {
        StrictEncoder(PhantomData)
    }
    fn decoder(&mut self) -> Self::Decoder {
        StrictDecoder(PhantomData)
    }
}

pub struct StrictEncoder<T>(PhantomData<T>);
impl<T: Message> Encoder for StrictEncoder<T> {
    type Item = T;
    type Error = Status;
    fn encode(&mut self, item: T, dst: &mut EncodeBuf<'_>) -> Result<(), Status> {
        item.encode(dst).map_err(|e| Status::internal(e.to_string()))
    }
}

pub struct StrictDecoder<U>(PhantomData<U>);
impl<U: W4Mold> Decoder for StrictDecoder<U> {
    type Item = U;
    type Error = Status;
    fn decode(&mut self, src: &mut DecodeBuf<'_>) -> Result<Option<U>, Status> {
        let raw = src.copy_to_bytes(src.remaining());
        strict_decode::<U>(&raw).map(Some).map_err(|r| Status::invalid_argument(r.to_string()))
    }
}
