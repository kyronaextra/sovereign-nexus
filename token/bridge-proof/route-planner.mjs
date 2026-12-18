export const BASE = 'eip155:84532';
export const ETH = 'eip155:11155111';
export const TON = 'tvm:-3';
const allowed = new Set([BASE, ETH, TON]);

export const fixtureLanes = Object.freeze([
  {from: BASE, to: ETH, adapter: 'fixture:hop-one', status: 'fixture', fee: 9n},
  {from: ETH, to: TON, adapter: 'fixture:hop-two', status: 'fixture', fee: 8n},
  {from: TON, to: ETH, adapter: 'fixture:hop-two', status: 'fixture', fee: 8n},
  {from: ETH, to: BASE, adapter: 'fixture:hop-one', status: 'fixture', fee: 9n},
].map(Object.freeze));

function routeId(hops) {
  return hops.map(h => [h.from, h.to, h.adapter].join(':')).join('|');
}

// Fees must already be normalized into the same unit. There are no live quotes
// or transaction builders here. In testnet mode only a verified lane is eligible;
// the local fixture is never eligible. Do not reuse this code as a trust verifier.
export function planRoute(lanes, from, to, {mode = 'testnet', maxHops = 3} = {}) {
  if (!allowed.has(from) || !allowed.has(to) || from === to ||
      !Number.isInteger(maxHops) || maxHops < 1 || maxHops > 4 ||
      !Array.isArray(lanes) || lanes.length > 64 ||
      !['testnet', 'local_simulation'].includes(mode)) throw Error('invalid route request');
  const status = mode === 'local_simulation' ? 'fixture' : 'verified_testnet';
  const candidates = lanes.filter(h =>
    h && h.status === status && allowed.has(h.from) && allowed.has(h.to) &&
    typeof h.adapter === 'string' && /^[-\w:]{1,80}$/.test(h.adapter) &&
    (mode === 'local_simulation' ? h.adapter.startsWith('fixture:') : !h.adapter.startsWith('fixture:')) &&
    typeof h.fee === 'bigint' && h.fee >= 0n);
  let best;
  const walk = (at, seen, hops, fee) => {
    if (at === to) {
      const id = routeId(hops);
      if (!best || fee < best.fee || (fee === best.fee && (hops.length < best.hops.length ||
          (hops.length === best.hops.length && id < best.id)))) {
        best = {id, hops: hops.map(h => ({from: h.from, to: h.to, adapter: h.adapter})), fee, mode};
      }
      return;
    }
    if (hops.length === maxHops || (best && fee > best.fee)) return;
    for (const h of candidates) if (h.from === at && !seen.has(h.to))
      walk(h.to, new Set([...seen, h.to]), [...hops, h], fee + h.fee);
  };
  walk(from, new Set([from]), [], 0n);
  return best ?? null;
}
