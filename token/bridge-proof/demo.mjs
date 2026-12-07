import { BridgeProof, BASE, TON, BASE_UNIT, TON_UNIT } from './bridge.mjs';

const proof = new BridgeProof();
const baseWallet = 'wallet:alice', tonWallet = 'wallet:bob';
function step(name) {
  console.log(JSON.stringify({mode: 'local_simulation', step: name,
    baseWalletJana: String(proof.balance(BASE, baseWallet) / BASE_UNIT),
    baseEscrowJana: String(proof.snapshot().baseLocked / BASE_UNIT),
    tonWalletJana: String(proof.balance(TON, tonWallet) / TON_UNIT),
    tonOutstandingJana: String(proof.snapshot().tonOutstanding / TON_UNIT)}));
}
step('start');
const lock = proof.lock(baseWallet, tonWallet, 100n * BASE_UNIT);
step('locked_pending');
proof.finalize(lock);
const inbound = proof.proof(lock);
if (proof.deliver(inbound) !== 'delivered') throw Error('deposit not delivered');
if (proof.deliver(inbound) !== 'already_delivered') throw Error('duplicate deposit');
step('minted_on_ton');
const burn = proof.burn(tonWallet, baseWallet, 100n * TON_UNIT);
step('burned_pending');
proof.finalize(burn);
const outbound = proof.proof(burn);
if (proof.deliver(outbound) !== 'delivered') throw Error('return not delivered');
if (proof.deliver(outbound) !== 'already_delivered') throw Error('duplicate return');
step('released_on_base');
