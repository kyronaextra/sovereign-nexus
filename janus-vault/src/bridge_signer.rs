//! Isolated, test-only bridge signing policy. No RPC, keys, wire format, or broadcaster.
//! This module is not compiled into release binaries. The fake provider is not finality evidence.
#![cfg(test)]

use std::{collections::HashMap, sync::Mutex};

const BASE_SEPOLIA: u64 = 84_532;
const TON_TESTNET: i32 = -3;
const EVM_TO_TON_SCALE: u128 = 1_000_000_000; // Fixture asset: 18 to 9 decimals.

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct BurnRef {
    chain_id: u64,
    transaction: [u8; 32],
    log_index: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TonRecipient {
    workchain: i32,
    account: [u8; 32],
}

#[derive(Clone, Copy)]
struct BurnEvidence {
    reference: BurnRef,
    observed_chain_id: u64,
    source_contract: [u8; 20],
    finalized: bool,
    succeeded: bool,
    is_expected_burn_event: bool,
    amount_base_units: u128,
    destination: Option<(i32, TonRecipient)>,
}

trait BurnReader {
    fn read(&self, reference: BurnRef) -> Result<BurnEvidence, Error>;
}

/// A typed mock instruction, never serialized into a TON wallet message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Release {
    proof: BurnRef,
    recipient: TonRecipient,
    jetton: TonRecipient,
    amount_ton_units: u128,
}

trait FixtureSigner {
    fn simulate_signing(&self, release: Release) -> Result<(), Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Error {
    WrongSource,
    UnverifiedBurn,
    MissingOrWrongDestination,
    InvalidAmount,
    EvidenceUnavailable,
    NeedsReconciliation,
    StateUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Status {
    Reserved,
    Simulated,
    NeedsReconciliation,
}

struct Vault<R, S> {
    source_contract: [u8; 20],
    jetton: TonRecipient,
    max_ton_units: u128,
    reader: R,
    signer: S,
    // Process-local test fixture only. Production must durably reserve this tuple.
    claims: Mutex<HashMap<BurnRef, Status>>,
}

impl<R: BurnReader, S: FixtureSigner> Vault<R, S> {
    fn request(&self, reference: BurnRef) -> Result<Status, Error> {
        if reference.chain_id != BASE_SEPOLIA {
            return Err(Error::WrongSource);
        }
        if let Some(status) = self.claims.lock().map_err(|_| Error::StateUnavailable)?.get(&reference).copied() {
            return Ok(status);
        }
        let burn = self.reader.read(reference)?;
        if burn.reference != reference || burn.observed_chain_id != BASE_SEPOLIA || burn.source_contract != self.source_contract {
            return Err(Error::WrongSource);
        }
        if !burn.finalized || !burn.succeeded || !burn.is_expected_burn_event {
            return Err(Error::UnverifiedBurn);
        }
        let (network, recipient) = burn.destination.ok_or(Error::MissingOrWrongDestination)?;
        if network != TON_TESTNET || recipient.workchain != 0 || recipient.account == [0; 32] {
            return Err(Error::MissingOrWrongDestination);
        }
        // The fixture accepts an explicitly bounded u128 subset; a live reader must reject
        // overwide source values rather than truncate. Never round a conversion down.
        let amount = burn.amount_base_units / EVM_TO_TON_SCALE;
        if amount == 0 || amount > self.max_ton_units || burn.amount_base_units % EVM_TO_TON_SCALE != 0 {
            return Err(Error::InvalidAmount);
        }
        {
            use std::collections::hash_map::Entry;
            let mut claims = self.claims.lock().map_err(|_| Error::StateUnavailable)?;
            match claims.entry(reference) {
                Entry::Occupied(entry) => return Ok(*entry.get()),
                Entry::Vacant(entry) => {
                    entry.insert(Status::Reserved);
                }
            }
        }
        let release = Release { proof: reference, recipient, jetton: self.jetton, amount_ton_units: amount };
        let status = if self.signer.simulate_signing(release).is_ok() {
            Status::Simulated
        } else {
            // Do not free a claim if the signer outcome is uncertain.
            Status::NeedsReconciliation
        };
        self.claims.lock().map_err(|_| Error::StateUnavailable)?.insert(reference, status);
        Ok(status)
    }
}

struct Reader(Option<BurnEvidence>);
impl BurnReader for Reader {
    fn read(&self, _: BurnRef) -> Result<BurnEvidence, Error> {
        self.0.ok_or(Error::EvidenceUnavailable)
    }
}

#[derive(Default)]
struct Signer {
    calls: Mutex<Vec<Release>>,
    fail: bool,
}

impl FixtureSigner for Signer {
    fn simulate_signing(&self, release: Release) -> Result<(), Error> {
        self.calls.lock().unwrap().push(release);
        if self.fail {
            Err(Error::NeedsReconciliation)
        } else {
            Ok(())
        }
    }
}

fn reference() -> BurnRef {
    BurnRef { chain_id: BASE_SEPOLIA, transaction: [8; 32], log_index: 2 }
}
fn recipient() -> TonRecipient {
    TonRecipient { workchain: 0, account: [4; 32] }
}
fn evidence() -> BurnEvidence {
    BurnEvidence {
        reference: reference(),
        observed_chain_id: BASE_SEPOLIA,
        source_contract: [7; 20],
        finalized: true,
        succeeded: true,
        is_expected_burn_event: true,
        amount_base_units: 10_000 * EVM_TO_TON_SCALE,
        destination: Some((TON_TESTNET, recipient())),
    }
}
fn vault(burn: Option<BurnEvidence>) -> Vault<Reader, Signer> {
    Vault {
        source_contract: [7; 20],
        jetton: TonRecipient { workchain: 0, account: [5; 32] },
        max_ton_units: 10_000,
        reader: Reader(burn),
        signer: Signer::default(),
        claims: Mutex::new(HashMap::new()),
    }
}

#[test]
fn derives_destination_and_amount_only_from_burn() {
    let vault = vault(Some(evidence()));
    assert_eq!(vault.request(reference()), Ok(Status::Simulated));
    let calls = vault.signer.calls.lock().unwrap();
    assert_eq!(&calls[..], &[Release { proof: reference(), recipient: recipient(), jetton: vault.jetton, amount_ton_units: 10_000 }]);
}

#[test]
fn rejects_wrong_log_chain_or_contract() {
    for burn in [
        BurnEvidence { reference: BurnRef { log_index: 3, ..reference() }, ..evidence() },
        BurnEvidence { observed_chain_id: 8_453, ..evidence() },
        BurnEvidence { source_contract: [0; 20], ..evidence() },
    ] {
        let vault = vault(Some(burn));
        assert_eq!(vault.request(reference()), Err(Error::WrongSource));
        assert!(vault.signer.calls.lock().unwrap().is_empty());
    }
}

#[test]
fn rejects_unfinalized_failed_or_wrong_event() {
    for burn in [
        BurnEvidence { finalized: false, ..evidence() },
        BurnEvidence { succeeded: false, ..evidence() },
        BurnEvidence { is_expected_burn_event: false, ..evidence() },
    ] {
        let vault = vault(Some(burn));
        assert_eq!(vault.request(reference()), Err(Error::UnverifiedBurn));
        assert!(vault.signer.calls.lock().unwrap().is_empty());
    }
}

#[test]
fn rejects_missing_commitment_or_non_testnet_destination() {
    for destination in [None, Some((-239, recipient())), Some((TON_TESTNET, TonRecipient { workchain: 0, account: [0; 32] }))] {
        let vault = vault(Some(BurnEvidence { destination, ..evidence() }));
        assert_eq!(vault.request(reference()), Err(Error::MissingOrWrongDestination));
        assert!(vault.signer.calls.lock().unwrap().is_empty());
    }
}

#[test]
fn rejects_zero_fractional_and_above_cap() {
    for amount_base_units in [0, EVM_TO_TON_SCALE + 1, 10_001 * EVM_TO_TON_SCALE] {
        let vault = vault(Some(BurnEvidence { amount_base_units, ..evidence() }));
        assert_eq!(vault.request(reference()), Err(Error::InvalidAmount));
        assert!(vault.signer.calls.lock().unwrap().is_empty());
    }
}

#[test]
fn no_evidence_and_mainnet_never_reach_signer() {
    let vault = vault(None);
    assert_eq!(vault.request(reference()), Err(Error::EvidenceUnavailable));
    assert_eq!(vault.request(BurnRef { chain_id: 8_453, ..reference() }), Err(Error::WrongSource));
    assert!(vault.signer.calls.lock().unwrap().is_empty());
}

#[test]
fn concurrent_retries_sign_at_most_once() {
    let vault = vault(Some(evidence()));
    let barrier = std::sync::Barrier::new(12);
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                barrier.wait();
                assert!(matches!(vault.request(reference()), Ok(Status::Reserved | Status::Simulated)));
            });
        }
    });
    assert_eq!(vault.request(reference()), Ok(Status::Simulated));
    assert_eq!(vault.signer.calls.lock().unwrap().len(), 1);
}

#[test]
fn uncertain_signer_failure_never_issues_again_automatically() {
    let mut vault = vault(Some(evidence()));
    vault.signer.fail = true;
    assert_eq!(vault.request(reference()), Ok(Status::NeedsReconciliation));
    assert_eq!(vault.request(reference()), Ok(Status::NeedsReconciliation));
    assert_eq!(vault.signer.calls.lock().unwrap().len(), 1);
}
