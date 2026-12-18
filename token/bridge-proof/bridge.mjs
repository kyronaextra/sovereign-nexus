import { generateKeyPairSync, sign, verify } from 'node:crypto';

export const BASE = 'eip155:84532';
export const TON = 'tvm:-3';
export const BASE_UNIT = 10n ** 18n;
export const TON_UNIT = 10n ** 9n;
export const SCALE = BASE_UNIT / TON_UNIT;

const peer = {
  [BASE]: 'fixture:base-vault',
  [TON]: 'fixture:ton-master',
};
const asset = 'fixture:JANA';
const key = (chain, id) => chain + '/' + id;

function positive(x) {
  if (typeof x !== 'bigint' || x <= 0n) throw Error('invalid amount');
}
function address(x) {
  if (typeof x !== 'string' || !/^wallet:[a-z][a-z0-9-]{0,40}$/.test(x)) throw Error('invalid fixture recipient');
}
function encode(m) {
  return Buffer.from(JSON.stringify([m.id, m.from, m.to, m.peer, m.target, m.asset, m.recipient, m.amount, m.finalized]));
}

// This is an in-memory model. The ephemeral key simulates a verified transport;
// it must not be replaced by a production bot signing observed deposits.
export class BridgeProof {
  #keys = generateKeyPairSync('ed25519');
  #base = new Map();
  #ton = new Map();
  #events = new Map();
  #consumed = new Set();
  #locked = 0n;
  #minted;
  #seq = 0;

  constructor({owner = 'wallet:alice', initial = 1000n * BASE_UNIT} = {}) {
    address(owner);
    positive(initial);
    this.#minted = initial;
    this.#base.set(owner, initial);
    this.assertBacking();
  }
  balance(chain, account) {
    if (chain !== BASE && chain !== TON) throw Error('not a test chain');
    return ((chain === BASE ? this.#base : this.#ton).get(account) ?? 0n);
  }
  #credit(map, account, amount) {
    map.set(account, (map.get(account) ?? 0n) + amount);
  }
  #enqueue(from, to, recipient, amount) {
    const id = String(++this.#seq);
    const msg = {id, from, to, peer: peer[from], target: peer[to], asset, recipient, amount: amount.toString(), finalized: true};
    this.#events.set(key(from, id), {msg, finalized: false});
    return key(from, id);
  }
  lock(from, recipient, baseAmount) {
    address(from); address(recipient); positive(baseAmount);
    if (baseAmount % SCALE !== 0n) throw Error('nonrepresentable dust');
    if (this.balance(BASE, from) < baseAmount) throw Error('insufficient Base balance');
    this.#credit(this.#base, from, -baseAmount);
    this.#locked += baseAmount;
    const id = this.#enqueue(BASE, TON, recipient, baseAmount / SCALE);
    this.assertBacking();
    return id;
  }
  burn(from, recipient, tonAmount) {
    address(from); address(recipient); positive(tonAmount);
    if (this.balance(TON, from) < tonAmount) throw Error('insufficient TON balance');
    this.#credit(this.#ton, from, -tonAmount);
    const id = this.#enqueue(TON, BASE, recipient, tonAmount);
    this.assertBacking();
    return id;
  }
  finalize(id) {
    const event = this.#events.get(id);
    if (!event) throw Error('unknown event');
    event.finalized = true;
  }
  proof(id) {
    const event = this.#events.get(id);
    if (!event?.finalized) throw Error('source not finalized');
    return {message: {...event.msg}, signature: sign(null, encode(event.msg), this.#keys.privateKey).toString('hex')};
  }
  deliver({message: m, signature}) {
    if (!m || !((m.from === BASE && m.to === TON) || (m.from === TON && m.to === BASE)))
      throw Error('wrong route');
    if (m.peer !== peer[m.from] || m.target !== peer[m.to] || m.asset !== asset)
      throw Error('wrong peer or asset');
    if (m.finalized !== true) throw Error('source not finalized');
    if (!/^[a-f0-9]{128}$/.test(signature ?? '') ||
        !verify(null, encode(m), this.#keys.publicKey, Buffer.from(signature, 'hex')))
      throw Error('invalid proof');
    const id = key(m.from, m.id);
    if (this.#consumed.has(id)) return 'already_delivered';
    address(m.recipient);
    if (!/^[1-9][0-9]*$/.test(m.amount)) throw Error('invalid amount');
    const tonAmount = BigInt(m.amount);
    if (m.to === BASE) {
      const amount = tonAmount * SCALE;
      if (amount > this.#locked) throw Error('insufficient backing');
      this.#locked -= amount;
      this.#credit(this.#base, m.recipient, amount);
    } else this.#credit(this.#ton, m.recipient, tonAmount);
    this.#consumed.add(id);
    this.assertBacking();
    return 'delivered';
  }
  snapshot() {
    const sum = map => [...map.values()].reduce((a, b) => a + b, 0n);
    let pendingLocksBase = 0n;
    let pendingReturnsBase = 0n;
    for (const [id, {msg}] of this.#events) {
      if (this.#consumed.has(id)) continue;
      if (msg.from === BASE) pendingLocksBase += BigInt(msg.amount) * SCALE;
      else pendingReturnsBase += BigInt(msg.amount) * SCALE;
    }
    return {baseCirculating: sum(this.#base), baseLocked: this.#locked, tonOutstanding: sum(this.#ton),
      pendingLocksBase, pendingReturnsBase, mintedOnBase: this.#minted};
  }
  assertBacking() {
    const s = this.snapshot();
    if (s.baseCirculating + s.baseLocked !== s.mintedOnBase ||
        s.tonOutstanding * SCALE + s.pendingLocksBase + s.pendingReturnsBase !== s.baseLocked)
      throw Error('backing invariant failed');
  }
}
