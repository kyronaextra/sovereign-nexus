"""Read-only Arbitrum Sepolia JSON-RPC (balances, receipts, Transfer logs). Cannot send or sign.

Only eth_chainId / eth_blockNumber / eth_getBalance / eth_call / eth_getLogs / eth_getTransactionReceipt
are ever issued; there is no code path to eth_sendRawTransaction in this module.
"""
from __future__ import annotations

import json
import urllib.request
from dataclasses import dataclass
from typing import Callable

TRANSFER_TOPIC = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef"
BALANCE_OF = "0x70a08231"
ALLOWED_METHODS = frozenset({"eth_chainId", "eth_blockNumber", "eth_getBalance", "eth_call", "eth_getLogs", "eth_getTransactionReceipt"})


class ChainError(RuntimeError):
    """RPC failure. The message never contains the RPC URL."""


Transport = Callable[[str, dict], dict]


def http_transport(url: str, payload: dict, timeout: float = 8.0) -> dict:
    req = urllib.request.Request(url, data=json.dumps(payload).encode(), headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:  # noqa: S310 (https RPC endpoint from env)
            return json.loads(r.read(1 << 20))
    except Exception as e:  # urllib errors can embed the URL: report the class only
        raise ChainError(f"rpc request failed ({e.__class__.__name__})") from None


@dataclass(frozen=True)
class TransferLog:
    tx_hash: str
    block: int
    value: int
    from_addr: str


def _pad(addr: str) -> str:
    return "0x" + addr.lower().removeprefix("0x").rjust(64, "0")


class ChainReader:
    def __init__(self, rpc_url: str, transport: Transport | None = None):
        self._url = rpc_url
        self._transport = transport or http_transport
        self._id = 0

    def _call(self, method: str, params: list):
        if method not in ALLOWED_METHODS:  # defence in depth: this reader is read-only by construction
            raise ChainError(f"method {method} is not allowed")
        self._id += 1
        resp = self._transport(self._url, {"jsonrpc": "2.0", "id": self._id, "method": method, "params": params})
        if not isinstance(resp, dict) or "result" not in resp or resp.get("error"):
            raise ChainError(f"rpc {method} returned an error")
        return resp["result"]

    def chain_id(self) -> int:
        return int(self._call("eth_chainId", []), 16)

    def block_number(self) -> int:
        return int(self._call("eth_blockNumber", []), 16)

    def eth_balance(self, addr: str) -> int:
        return int(self._call("eth_getBalance", [addr, "latest"]), 16)

    def token_balance(self, token: str, addr: str) -> int:
        data = BALANCE_OF + _pad(addr)[2:]
        return int(self._call("eth_call", [{"to": token, "data": data}, "latest"]), 16)

    def receipt(self, tx_hash: str) -> dict | None:
        return self._call("eth_getTransactionReceipt", [tx_hash])

    def transfers_to(self, token: str, to_addr: str, from_block: int) -> list[TransferLog]:
        logs = self._call("eth_getLogs", [{
            "address": token, "fromBlock": hex(max(from_block, 0)), "toBlock": "latest",
            "topics": [TRANSFER_TOPIC, None, _pad(to_addr)],
        }])
        want = to_addr.lower().removeprefix("0x")
        out = []
        for lg in logs or []:
            try:
                topics = lg["topics"]
                if topics[2].lower()[-40:] != want:
                    continue  # never credit a transfer that was not TO this address
                out.append(TransferLog(tx_hash=lg["transactionHash"], block=int(lg["blockNumber"], 16),
                                       value=int(lg["data"], 16), from_addr="0x" + lg["topics"][1][-40:]))
            except (KeyError, ValueError, IndexError):
                continue
        return out
