// Local subprocess transport only. No RPC, subprocess spawning, or real wallets.
import { createHash } from 'node:crypto';
import { createInterface } from 'node:readline';
import { BASE, ETH, TON } from './route-planner.mjs';
import { BASE_UNIT, TON_UNIT } from './bridge.mjs';
import { MultiHopProof } from './multi-hop.mjs';

const auth = new MultiHopProof();
const wallet = { [BASE]: 'wallet:alice', [TON]: 'wallet:bob' };
const routes = { [BASE]: [BASE, ETH, TON], [TON]: [TON, ETH, BASE] };
const origins = new Map(), commitments = new Map();
const hash = s => createHash('sha256').update(s).digest('hex');
function handle(cmd) {
  if (cmd.op === 'start') {
    const from = cmd.origin;
    if (!routes[from]) throw Error('invalid fixture route');
    const id = from === BASE ? auth.burnBase(wallet[BASE], wallet[TON], 100n * BASE_UNIT)
      : auth.burnTon(wallet[TON], wallet[BASE], 100n * TON_UNIT);
    origins.set(id, from);
    auth.finalize(id, from);
    const commitment = auth.envelope(id, 0).message.payloadHash;
    commitments.set(id, commitment);
    return receipt(id, 0);
  }
  if (cmd.op === 'supply') {
    return Object.fromEntries(Object.entries(auth.snapshot()).map(([k, v]) => [k, String(v)]));
  }
  if (cmd.op === 'balances') {
    return {
      baseJana: String(auth.balance(BASE, wallet[BASE]) / BASE_UNIT),
      tonJana: String(auth.balance(TON, wallet[TON]) / TON_UNIT),
      inFlightBaseUnits: String(auth.snapshot().inFlightBase),
    };
  }
  if (cmd.op !== 'deliver' || ![1, 2].includes(cmd.step)) throw Error('invalid fixture command');
  const id = cmd.id;
  const op = auth.envelope(id, cmd.step - 1);
  auth.deliver(id, op);
  if (cmd.step === 1 && !auth.status(id).relayFinalized) auth.finalize(id, ETH);
  return receipt(id, cmd.step);
}
function receipt(transfer, step) {
  const origin = origins.get(transfer);
  const commitment = commitments.get(transfer);
  const chain = routes[origin][step];
  return {transfer, step, chain, kind: ['source_burn','relay_delivery','destination_mint'][step],
    tx_hash: hash(JSON.stringify(['synthetic', transfer, chain, step, commitment])), event_index: 0,
    commitment, finalized: true, success: true, mode: 'local_simulation'};
}
const lines = createInterface({input: process.stdin, crlfDelay: Infinity});
for await (const line of lines) {
  try { console.log(JSON.stringify(handle(JSON.parse(line)))); }
  catch(e) { console.log(JSON.stringify({error: e.message})); }
}
