// A local fixed message fixture. No blockchain clients, token state, signing
// wallet, mint endpoint, or amount field are present.
import { createHash, randomBytes } from 'node:crypto';
import { createInterface } from 'node:readline';
import { BASE, ETH, TON } from './route-planner.mjs';

const route = [BASE, ETH, TON];
const kinds = ['source_message', 'relay_message', 'destination_message'];
const payload = 'JANAX402-PING-V1';
const hash = data => createHash('sha256').update(JSON.stringify(data)).digest('hex');
const history = new Map();

function handle(cmd) {
  if (!cmd || Object.keys(cmd).some(k => !['op', 'id', 'step', 'target', 'previous_tx'].includes(k)))
    throw Error('message fixture has no token or amount fields');
  if (cmd.op === 'start') {
    const id = 'probe/' + randomBytes(12).toString('hex');
    const commitment = hash([id, route, payload]);
    const r = {id, commitment, steps: []};
    history.set(id, r);
    return record(r, 0);
  }
  if (cmd.op !== 'deliver' || ![1, 2].includes(cmd.step)) throw Error('invalid probe command');
  const r = history.get(cmd.id), prior = r?.steps[cmd.step - 1];
  if (!prior || cmd.target !== route[cmd.step] || cmd.previous_tx !== prior.tx_hash)
    throw Error('missing or mismatched previous-hop receipt');
  return r.steps[cmd.step] ?? record(r, cmd.step);
}
function record(r, step) {
  const event = {transfer: r.id, step, chain: route[step], kind: kinds[step],
    tx_hash: hash(['synthetic', r.id, r.commitment, route[step], step, r.steps.at(-1)?.tx_hash ?? null]),
    event_index: 0, commitment: r.commitment, finalized: true, success: true, mode: 'local_simulation'};
  r.steps[step] = event;
  return event;
}
for await (const line of createInterface({input: process.stdin, crlfDelay: Infinity})) {
  try { console.log(JSON.stringify(handle(JSON.parse(line)))); }
  catch(e) { console.log(JSON.stringify({error: e.message})); }
}
