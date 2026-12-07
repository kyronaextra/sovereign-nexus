import test from 'node:test';
import assert from 'node:assert/strict';
import { BASE, ETH, TON, fixtureLanes, planRoute } from './route-planner.mjs';
import { MultiHopProof } from './multi-hop.mjs';
import { BASE_UNIT as B, TON_UNIT as T } from './bridge.mjs';
const alice = 'wallet:alice', bob = 'wallet:bob';

test('planner chooses the cheaper verified fixture path, but never uses fixtures as testnet lanes', () => {
  const expensiveDirect = {from: BASE, to: TON, adapter: 'fixture:direct', status: 'fixture', fee: 40n};
  const plan = planRoute([...fixtureLanes, expensiveDirect], BASE, TON, {mode: 'local_simulation'});
  assert.equal(plan.fee, 17n);
  assert.deepEqual(plan.hops.map(x => x.to), [ETH, TON]);
  assert.equal(planRoute(fixtureLanes, BASE, TON), null);
  assert.equal(planRoute(fixtureLanes.filter(x => x.from !== ETH), BASE, TON, {mode: 'local_simulation'}), null);
  assert.throws(() => planRoute(fixtureLanes, 'eip155:8453', TON), /invalid route/);
});
test('verified testnet lane search excludes unverified, fixture, and disabled directions', () => {
  const legs = [
    {from: BASE, to: ETH, adapter: 'candidate:first', status: 'verified_testnet', fee: 3n},
    {from: ETH, to: TON, adapter: 'candidate:second', status: 'verified_testnet', fee: 4n},
    {from: BASE, to: TON, adapter: 'candidate:unverified', status: 'documented_only', fee: 1n},
  ];
  const plan = planRoute(legs, BASE, TON);
  assert.deepEqual(plan.hops.map(x => x.to), [ETH, TON]);
  assert.equal(planRoute(legs, TON, BASE), null);
  assert.equal(planRoute([legs[0], {...legs[1], adapter:'fixture:not-verified'}], BASE, TON), null);
  assert.equal(planRoute(legs, BASE, TON, {maxHops: 1}), null);
});
test('Base → Ethereum → TON and reverse settle at the final hop only', () => {
  const p = new MultiHopProof();
  const id = p.burnBase(alice, bob, 100n * B);
  assert.throws(() => p.envelope(id, 0), /not delivered and finalized/);
  p.finalize(id, BASE);
  assert.throws(() => p.finalize(id, ETH), /nothing to finalize/);
  const first = p.envelope(id, 0);
  assert.equal(p.deliver(id, first), 'delivered');
  assert.equal(p.deliver(id, first), 'already_delivered');
  assert.equal(p.balance(TON, bob), 0n);
  assert.throws(() => p.envelope(id, 1), /not delivered and finalized/);
  p.finalize(id, ETH);
  const second = p.envelope(id, 1);
  assert.equal(p.deliver(id, second), 'delivered');
  assert.equal(p.deliver(id, second), 'already_delivered');
  assert.equal(p.balance(TON, bob), 100n * T);
  assert.equal(p.status(id).receipt, 'settled_local');

  const ret = p.burnTon(bob, alice, 100n * T);
  p.finalize(ret, TON);
  p.deliver(ret, p.envelope(ret, 0));
  assert.equal(p.balance(BASE, alice), 900n * B);
  p.finalize(ret, ETH);
  const final = p.envelope(ret, 1);
  p.deliver(ret, final);
  assert.equal(p.deliver(ret, final), 'already_delivered');
  assert.equal(p.balance(BASE, alice), 1000n * B);
  assert.equal(p.snapshot().inFlightBase, 0n);
  assert.equal(p.snapshot().tonOutstanding, 0n);
});
test('wrong adapter, forged signature, and cross-transfer replay are rejected', () => {
  const p = new MultiHopProof(), one = p.burnBase(alice, bob, B), two = p.burnBase(alice, bob, B);
  p.finalize(one, BASE);
  const first = p.envelope(one, 0);
  const mutate = diff => ({...first, message: {...first.message, ...diff}});
  assert.throws(() => p.deliver(one, mutate({adapter: 'untrusted'})), /unexpected route/);
  assert.throws(() => p.deliver(one, {...first, signature: '0'.repeat(128)}), /invalid hop proof/);
  assert.throws(() => p.deliver(two, first), /unexpected route/);
  p.deliver(one, first);
  p.finalize(one, ETH);
  const second = p.envelope(one, 1);
  assert.throws(() => p.deliver(one, {...second, message: {...second.message, prior: '0'.repeat(64)}}), /commitment mismatch/);
  assert.equal(p.balance(TON, bob), 0n);
  assert.equal(p.deliver(one, second), 'delivered');
});

test('a failed second hop cannot refund until destination cancellation is final', () => {
  const p = new MultiHopProof(), id = p.burnBase(alice, bob, B);
  p.finalize(id, BASE);
  p.deliver(id, p.envelope(id, 0));
  p.finalize(id, ETH);
  const delayedMint = p.envelope(id, 1);
  assert.throws(() => p.refund(id, '0'.repeat(128)), /not finalized/);
  assert.throws(() => p.cancelAtDestination(id, ETH), /cannot cancel/);
  p.cancelAtDestination(id, TON);
  assert.throws(() => p.refund(id, '0'.repeat(128)), /not finalized/);
  const confirmedCancel = p.finalizeCancellation(id, TON);
  assert.throws(() => p.refund(id, '0'.repeat(128)), /invalid cancellation proof/);
  assert.equal(p.refund(id, confirmedCancel), 'refunded_local');
  assert.equal(p.refund(id, confirmedCancel), 'already_refunded');
  assert.throws(() => p.deliver(id, delayedMint), /canceled or refunded/);
  assert.equal(p.balance(TON, bob), 0n);
  assert.equal(p.balance(BASE, alice), 1000n * B);
  assert.equal(p.snapshot().inFlightBase, 0n);
});
