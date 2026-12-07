"""Read-only network identity checks. Never submits a message or transaction."""
from concurrent.futures import ThreadPoolExecutor
import json
import sys
from urllib.error import HTTPError
from urllib.request import Request, urlopen

NETWORKS = (
    ("Base Sepolia", "https://sepolia.base.org", 84532, "evm"),
    ("Ethereum Sepolia", "https://rpc.sepolia.org", 11155111, "evm"),
    ("TON Testnet", "https://testnet.toncenter.com/api/v3/masterchainInfo", -3, "ton"),
)


def check(network, opener=urlopen):
    name, url, expected, kind = network
    body = (json.dumps({"jsonrpc": "2.0", "id": 1, "method": "eth_chainId", "params": []}).encode()
            if kind == "evm" else None)
    req = Request(url, data=body, headers={"Accept": "application/json", "Content-Type": "application/json"})
    try:
        with opener(req, timeout=7) as resp:
            result = json.loads(resp.read(1024 * 1024))
        if kind == "evm":
            if result.get("id") != 1 or result.get("jsonrpc") != "2.0" or "error" in result:
                raise ValueError("invalid chain-ID RPC response")
            observed = int(result["result"], 16)
        else:
            observed = result["last"]["global_id"]
            if type(observed) is not int:
                raise ValueError("invalid TON global ID")
        return {"network": name, "expected": expected, "observed": observed, "ok": observed == expected}
    except HTTPError as error:
        return {"network": name, "expected": expected, "ok": False, "error": "HTTPError", "http_status": error.code}
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        return {"network": name, "expected": expected, "ok": False, "error": type(error).__name__}


def main():
    with ThreadPoolExecutor(max_workers=3) as pool:
        results = list(pool.map(check, NETWORKS))
    print(json.dumps({"mode": "read_only", "checked": "network_identity_only", "networks": results}, indent=2))
    return 0 if all(r["ok"] for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
