"""Exercise the compiled contract in an in-memory EVM. No network or wallet."""
import json
from pathlib import Path

from eth_tester.exceptions import TransactionFailed
from web3 import EthereumTesterProvider, Web3

w = Web3(EthereumTesterProvider())
deployer, treasury, admin, minter, recipient = w.eth.accounts[:5]
base = Path("artifacts/contracts_JANA_sol_JANA")
abi = json.loads(base.with_suffix(".abi").read_text())
factory = w.eth.contract(abi=abi, bytecode=base.with_suffix(".bin").read_text().strip())
unit = 10**18
cap = 1_000_000 * unit
zero = "0x" + "0" * 40

def rejected(fn, who):
    try:
        fn.transact({"from": who})
    except TransactionFailed:
        return
    raise AssertionError("Transaction should have reverted")

for args in ((zero, 0, admin, minter), (treasury, 0, zero, minter), (treasury, 0, admin, zero),
             (treasury, cap + 1, admin, minter)):
    rejected(factory.constructor(*args), deployer)

tx = factory.constructor(treasury, 25 * unit, admin, minter).transact({"from": deployer})
receipt = w.eth.wait_for_transaction_receipt(tx)
assert receipt.status == 1
token = w.eth.contract(address=receipt.contractAddress, abi=abi)
f = token.functions
role = f.MINTER_ROLE().call()
assert f.decimals().call() == 18
assert f.cap().call() == f.SUPPLY_CAP_UNITS().call() == cap
assert f.totalSupply().call() == f.balanceOf(treasury).call() == 25 * unit
assert f.balanceOf(deployer).call() == 0
rejected(f.mint(recipient, unit), deployer)
rejected(f.mint(recipient, unit), admin)
rejected(f.grantRole(role, deployer), minter)
f.mint(recipient, unit).transact({"from": minter})
assert f.balanceOf(recipient).call() == unit
f.transfer(recipient, unit).transact({"from": treasury})
assert f.balanceOf(recipient).call() == 2 * unit
rejected(f.mint(recipient, cap - 26 * unit + 1), minter)
f.revokeRole(role, minter).transact({"from": admin})
rejected(f.mint(recipient, unit), minter)
f.grantRole(role, recipient).transact({"from": admin})
f.mint(recipient, cap - 26 * unit).transact({"from": recipient})
assert f.totalSupply().call() == cap
rejected(f.mint(recipient, 1), recipient)
tx = factory.constructor(treasury, 0, admin, minter).transact({"from": deployer})
no_initial = w.eth.contract(address=w.eth.wait_for_transaction_receipt(tx).contractAddress, abi=abi)
assert no_initial.functions.totalSupply().call() == 0
print("Local EVM passed: launch, cap boundary, role enforcement, revocation, and transfers.")
