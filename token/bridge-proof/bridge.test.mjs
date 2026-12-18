import { strict as assert } from 'node:assert';
import test from 'node:test';
import { BridgeProof, BASE, TON, BASE_UNIT as B, TON_UNIT as T } from './bridge.mjs';

const a = 'wallet:alice', b = 'wallet:bob';
const confirmed = (p, id) => { p.finalize(id); return p.proof(id); };
test('round trip releases original Base escrow without new Base issuance', () => {
  const p = new BridgeProof();
  const locked = p.lock(a, b, 100n * B);
  assert.equal(p.balance(TON, b), 0n);
  assert.equal(p.snapshot().pendingLocksBase, 100n * B);
  assert.equal(p.deliver(confirmed(p, locked)), 'delivered');
  assert.equal(p.balance(TON, b), 100n * T);
  const burned = p.burn(b, a, 100n * T);
  assert.equal(p.snapshot().pendingReturnsBase, 100n * B);
  assert.equal(p.balance(BASE, a), 900n * B);
  assert.equal(p.deliver(confirmed(p, burned)), 'delivered');
  assert.equal(p.balance(BASE, a), 1000n * B);
  assert.equal(p.snapshot().baseLocked, 0n);
  assert.equal(p.snapshot().tonOutstanding, 0n);
});
test('unfinalized source events cannot produce delivery proofs', () => {
  const p = new BridgeProof();
  const id = p.lock(a, b, B);
  assert.throws(() => p.proof(id), /not finalized/);
  assert.equal(p.balance(TON, b), 0n);
});
test('deposit retry and return retry settle exactly once', () => {
  const p = new BridgeProof();
  const m = confirmed(p, p.lock(a, b, 3n * B));
  assert.equal(p.deliver(m), 'delivered');
  assert.equal(p.deliver(m), 'already_delivered');
  assert.equal(p.balance(TON, b), 3n * T);
  const r = confirmed(p, p.burn(b, a, 3n * T));
  assert.equal(p.deliver(r), 'delivered');
  assert.equal(p.deliver(r), 'already_delivered');
  assert.equal(p.balance(BASE, a), 1000n * B);
});
test('rejects mainnet, untrusted peer, wrong asset and altered recipient/amount', () => {
  const p = new BridgeProof();
  const original = confirmed(p, p.lock(a, b, B));
  for (const [edit, error] of [
    [{from: 'eip155:8453'}, /wrong route/], [{peer: 'fixture:imposter'}, /wrong peer/],
    [{asset: 'fixture:other'}, /wrong peer/], [{recipient: a}, /invalid proof/],
    [{amount: String(1000n * T)}, /invalid proof/], [{finalized: false}, /not finalized/],
  ]) assert.throws(() => p.deliver({...original, message: {...original.message, ...edit}}), error);
  assert.equal(p.balance(TON, b), 0n);
  assert.equal(p.deliver(original), 'delivered');
});
test('rejects a proof signed by a different simulator', () => {
  const p = new BridgeProof(), other = new BridgeProof();
  const proof = confirmed(other, other.lock(a, b, B));
  assert.throws(() => p.deliver(proof), /invalid proof/);
});
test('rejects dust and overdraws before changing balances', () => {
  const p = new BridgeProof();
  const before = p.snapshot();
  assert.throws(() => p.lock(a, b, B + 1n), /dust/);
  assert.throws(() => p.lock(a, b, 1001n * B), /insufficient/);
  assert.throws(() => p.burn(b, a, T), /insufficient/);
  assert.deepEqual(p.snapshot(), before);
});
test('conservation holds across partial, out-of-order deliveries and retries', () => {
  const p = new BridgeProof();
  const ids = Array.from({length: 30}, (_, i) => p.lock(a, b, BigInt(i + 1) * B));
  for (const id of ids.reverse()) {
    const message = confirmed(p, id);
    p.deliver(message);
    p.deliver(message);
    p.assertBacking();
  }
  const returns = Array.from({length: 29}, (_, i) => p.burn(b, a, BigInt(i + 1) * T));
  for (const id of returns.reverse()) {
    p.deliver(confirmed(p, id));
    p.assertBacking();
  }
  assert.equal(p.snapshot().baseLocked, 30n * B);
  assert.equal(p.snapshot().tonOutstanding, 30n * T);
});
