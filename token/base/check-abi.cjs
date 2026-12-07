const assert = require('node:assert/strict');
const fs = require('node:fs');

const abi = JSON.parse(fs.readFileSync('artifacts/contracts_JANA_sol_JANA.abi', 'utf8'));
const constructor = abi.find(entry => entry.type === 'constructor');
assert.deepEqual(constructor.inputs.map(input => input.type), ['address', 'uint256']);
assert.deepEqual(abi.filter(entry => entry.type === 'function').map(entry => entry.name).sort(),
  ['allowance', 'approve', 'balanceOf', 'decimals', 'name', 'symbol', 'totalSupply', 'transfer', 'transferFrom']);
assert.ok(fs.statSync('artifacts/contracts_JANA_sol_JANA.bin').size > 100);
console.log('ERC-20 ABI and constructor verified; no external mint or admin methods.');
