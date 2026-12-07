const assert = require('node:assert/strict');
const fs = require('node:fs');

const abi = JSON.parse(fs.readFileSync('artifacts/contracts_JANA_sol_JANA.abi', 'utf8'));
const constructor = abi.find(entry => entry.type === 'constructor');
assert.deepEqual(constructor.inputs.map(input => input.type), ['address', 'uint256', 'address', 'address']);
const methods = abi.filter(entry => entry.type === 'function').map(entry => entry.name);
for (const name of ['mint', 'cap', 'SUPPLY_CAP_UNITS', 'MINTER_ROLE', 'hasRole', 'grantRole', 'revokeRole', 'transfer', 'totalSupply'])
  assert.ok(methods.includes(name), name + ' must be present');
for (const name of ['owner', 'pause', 'upgradeTo', 'upgradeToAndCall', 'setCap', 'burn'])
  assert.ok(!methods.includes(name), name + ' must not be present');
assert.ok(fs.statSync('artifacts/contracts_JANA_sol_JANA.bin').size > 100);
console.log('ERC-20 interface, cap, mint role, and constructor verified.');
