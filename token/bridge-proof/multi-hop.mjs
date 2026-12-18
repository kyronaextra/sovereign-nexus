import { generateKeyPairSync, sign, verify, createHash } from 'node:crypto';
import { BASE_UNIT, TON_UNIT, SCALE } from './bridge.mjs';
import { BASE, ETH, TON, fixtureLanes, planRoute } from './route-planner.mjs';

const hash = data => createHash('sha256').update(data).digest('hex');
const pack = e => Buffer.from(JSON.stringify([e.transfer, e.route, e.index, e.from, e.to, e.adapter, e.payloadHash, e.prior]));
const payloadHash = p => hash(JSON.stringify(p));
const copy = structuredClone;

export class MultiHopProof {
  #base = new Map();
  #ton = new Map();
  #issued;
  #seq = 0;
  #records = new Map();
  #signers = new Map([BASE, ETH, TON].map(c => [c, generateKeyPairSync('ed25519')]));
  constructor({owner = 'wallet:alice', initial = 1000n * BASE_UNIT} = {}) {
    if (!this.#isWallet(owner) || typeof initial !== 'bigint' || initial <= 0n) throw Error('invalid fixture supply');
    this.#issued = initial;
    this.#base.set(owner, initial);
  }
  #isWallet(x) { return typeof x === 'string' && /^wallet:[a-z][a-z0-9-]{0,40}$/.test(x); }
  #map(chain) {
    if (chain === BASE) return this.#base;
    if (chain === TON) return this.#ton;
    throw Error('middle chain has no JANA balances');
  }
  #credit(chain, account, amount) {
    this.#map(chain).set(account, this.balance(chain, account) + amount);
  }
  #record(id) {
    const r = this.#records.get(id);
    if (!r) throw Error('unknown transfer');
    return r;
  }
  #burn(from, to, payer, recipient, amount) {
    if (!this.#isWallet(payer) || !this.#isWallet(recipient) || typeof amount !== 'bigint' || amount <= 0n)
      throw Error('invalid fixture burn');
    if (from === BASE && amount % SCALE !== 0n) throw Error('nonrepresentable dust');
    if (this.balance(from, payer) < amount) throw Error('insufficient fixture funds');
    const plan = planRoute(fixtureLanes, from, to, {mode: 'local_simulation'});
    if (!plan) throw Error('no verified fixture route');
    const id = from + '/' + (++this.#seq);
    this.#credit(from, payer, -amount);
    const payload = {asset: 'fixture:JANA', action: 'burn', from, to, payer, recipient,
      baseUnits: String(from === BASE ? amount : amount * SCALE)};
    this.#records.set(id, {id, plan, payload, finalized: [false, false], messages: [], delivered: 0, receipt: 'pending'});
    this.#assertSupply();
    return id;
  }
  burnBase(payer, tonRecipient, amount) { return this.#burn(BASE, TON, payer, tonRecipient, amount); }
  burnTon(holder, baseRecipient, amount) { return this.#burn(TON, BASE, holder, baseRecipient, amount); }
  finalize(id, chain) {
    const r = this.#record(id);
    if (chain === r.plan.hops[0].from) {
      if (!r.finalized[0]) {
        r.finalized[0] = true;
      }
    } else if (chain === ETH && r.delivered >= 1) {
      r.finalized[1] = true;
    } else throw Error('nothing to finalize on that chain');
  }
  envelope(id, index) {
    const r = this.#record(id), hop = r.plan.hops[index];
    if (!hop || !r.finalized[index] || r.delivered < index)
      throw Error('previous hop not delivered and finalized');
    if (!r.messages[index]) {
      const m = {transfer: id, route: r.plan.id, index, ...hop, payloadHash: payloadHash(r.payload),
        prior: index === 0 ? null : hash(pack(r.messages[index - 1].message))};
      r.messages[index] = {message: m, signature: sign(null, pack(m), this.#signers.get(hop.from).privateKey).toString('hex')};
    }
    return copy(r.messages[index]);
  }
  deliver(id, envelope) {
    const r = this.#record(id), m = envelope?.message, i = m?.index, hop = r.plan.hops[i];
    if (!Number.isInteger(i) || !hop || m.transfer !== id || m.route !== r.plan.id ||
        m.from !== hop.from || m.to !== hop.to || m.adapter !== hop.adapter)
      throw Error('unexpected route or hop');
    if (!r.finalized[i] || r.delivered < i) throw Error('out of order or unfinalized hop');
    const storedPrior = i === 0 ? null : hash(pack(r.messages[i - 1].message));
    if (m.payloadHash !== payloadHash(r.payload) || m.prior !== storedPrior)
      throw Error('origin or previous-hop commitment mismatch');
    if (!/^[a-f0-9]{128}$/.test(envelope.signature ?? '') ||
        !verify(null, pack(m), this.#signers.get(hop.from).publicKey, Buffer.from(envelope.signature, 'hex')))
      throw Error('invalid hop proof');
    if (r.delivered > i) return 'already_delivered';
    // Neither direction touches the endpoint balances at the middle hop.
    if (i === r.plan.hops.length - 1) {
      if (r.receipt !== 'pending') throw Error('destination canceled or refunded');
      const baseUnits = BigInt(r.payload.baseUnits);
      this.#credit(hop.to, r.payload.recipient, hop.to === BASE ? baseUnits : baseUnits / SCALE);
      r.receipt = 'settled_local';
      this.#assertSupply();
    }
    r.delivered++;
    return 'delivered';
  }
  status(id) {
    const r = this.#record(id);
    return copy({id, route: r.plan.hops, deliveredHops: r.delivered, receipt: r.receipt,
      sourceFinalized: r.finalized[0], relayFinalized: r.finalized[1], mode: 'local_simulation'});
  }
  // Only synthetic cancellation events are modeled here. A real deployment
  // needs an immutable destination tombstone and a verified return-path proof.
  cancelAtDestination(id, chain) {
    const r = this.#record(id);
    if (chain !== r.payload.to || !r.finalized[1] || r.delivered !== 1 || r.receipt !== 'pending')
      throw Error('destination cannot cancel');
    r.receipt = 'cancel_pending';
  }
  #cancelMessage(r) {
    return Buffer.from(JSON.stringify(['permanent_cancel', r.id, r.plan.id, r.payload.to, payloadHash(r.payload)]));
  }
  finalizeCancellation(id, chain) {
    const r = this.#record(id);
    if (chain !== r.payload.to || r.receipt !== 'cancel_pending') throw Error('no destination cancellation');
    r.receipt = 'cancel_finalized';
    return sign(null, this.#cancelMessage(r), this.#signers.get(chain).privateKey).toString('hex');
  }
  refund(id, signature) {
    const r = this.#record(id);
    if (!['cancel_finalized', 'refunded_local'].includes(r.receipt)) throw Error('destination cancellation not finalized');
    if (!/^[a-f0-9]{128}$/.test(signature ?? '') ||
        !verify(null, this.#cancelMessage(r), this.#signers.get(r.payload.to).publicKey, Buffer.from(signature, 'hex')))
      throw Error('invalid cancellation proof');
    if (r.receipt === 'refunded_local') return 'already_refunded';
    const baseUnits = BigInt(r.payload.baseUnits);
    this.#credit(r.payload.from, r.payload.payer, r.payload.from === BASE ? baseUnits : baseUnits / SCALE);
    r.receipt = 'refunded_local';
    this.#assertSupply();
    return 'refunded_local';
  }
  snapshot() {
    const sum = map => [...map.values()].reduce((a, b) => a + b, 0n);
    let inFlightBase = 0n;
    for (const r of this.#records.values())
      if (!['settled_local', 'refunded_local'].includes(r.receipt)) inFlightBase += BigInt(r.payload.baseUnits);
    return {baseOutstanding: sum(this.#base), tonOutstanding: sum(this.#ton), inFlightBase, issuedBaseUnits: this.#issued};
  }
  #assertSupply() {
    const s = this.snapshot();
    if (s.baseOutstanding + s.tonOutstanding * SCALE + s.inFlightBase !== s.issuedBaseUnits)
      throw Error('bridge supply invariant failed');
  }
  balance(chain, account) { return this.#map(chain).get(account) ?? 0n; }
}
