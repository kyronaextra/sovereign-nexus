"""Read-only network identity checks. Never submits a message or transaction."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
import sys
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

NETWORKS = (
    ("Base Sepolia", "https://sepolia.base.org", 84532, "evm"),
    ("Ethereum Sepolia", "https://rpc.sepolia.org", 11155111, "evm"),
    ("TON Testnet", "https://testnet.toncenter.com/api/v3/masterchainInfo", -3, "ton"),
)


RPC_ENV = {"Base Sepolia": "JANA_BASE_SEPOLIA_RPC_URL", "Ethereum Sepolia": "JANA_ETH_SEPOLIA_RPC_URL",
           "TON Testnet": "JANA_TON_TESTNET_RPC_URL"}
TON_KEY_ENV = "JANA_TON_TESTNET_API_KEY"


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def check(network, opener=None, environ=None, require_private=False, probe_height=False):
    name, default, expected, kind = network
    env = os.environ if environ is None else environ
    chosen = env.get(RPC_ENV[name], "").strip()
    url = chosen or default
    ton_key = env.get(TON_KEY_ENV, "").strip() if kind == "ton" else ""
    if require_private and ((kind == "evm" and (not chosen or chosen == default)) or
                            (kind == "ton" and not ton_key)):
        return {"network": name, "expected": expected, "ok": False, "error": "private_config_missing"}
    try:
        parts = urlsplit(url)
        if parts.scheme != "https" or not parts.hostname or parts.username or parts.password or parts.fragment:
            raise ValueError("invalid https endpoint")
        if ton_key and parts.hostname != "testnet.toncenter.com":
            raise ValueError("TON Center key used with non-TON-Center endpoint")
    except ValueError:
        return {"network": name, "expected": expected, "ok": False, "error": "invalid_endpoint"}
    request = opener or build_opener(NoRedirect()).open
    body = (json.dumps({"jsonrpc": "2.0", "id": 1, "method": "eth_chainId", "params": []}).encode()
            if kind == "evm" else None)
    headers = {"Accept": "application/json", "Content-Type": "application/json"}
    if ton_key:
        headers["X-API-Key"] = ton_key
    try:
        req = Request(url, data=body, headers=headers)
        with request(req, timeout=7) as resp:
            result = json.loads(resp.read(1024 * 1024))
        if kind == "evm":
            if result.get("id") != 1 or result.get("jsonrpc") != "2.0" or "error" in result:
                raise ValueError("invalid chain-ID RPC response")
            observed = int(result["result"], 16)
        else:
            observed = result["last"]["global_id"]
            if type(observed) is not int:
                raise ValueError("invalid TON global ID")
        answer = {"network": name, "expected": expected, "observed": observed, "ok": observed == expected}
        if probe_height and answer["ok"]:
            if kind == "evm":
                query = json.dumps({"jsonrpc": "2.0", "id": 2, "method": "eth_blockNumber", "params": []}).encode()
                with request(Request(url, data=query, headers=headers), timeout=7) as resp:
                    height = json.loads(resp.read(1024 * 1024))
                if height.get("id") != 2 or height.get("jsonrpc") != "2.0" or "error" in height:
                    raise ValueError("invalid block-height RPC response")
                tip = int(height["result"], 16)
            else:
                tip = result["last"]["seqno"]
            if type(tip) is not int or tip < 0:
                raise ValueError("invalid network height")
            answer["height"] = tip
        return answer
    except HTTPError as error:
        return {"network": name, "expected": expected, "ok": False, "error": "HTTPError", "http_status": error.code,
                "edge_header_present": bool(error.headers and error.headers.get("CF-Ray"))}
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        return {"network": name, "expected": expected, "ok": False, "error": type(error).__name__}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-private", action="store_true", help="do not fall back to public RPCs")
    args = parser.parse_args()
    with ThreadPoolExecutor(max_workers=3) as pool:
        results = list(pool.map(lambda network: check(network, require_private=args.require_private, probe_height=True), NETWORKS))
    print(json.dumps({"mode": "read_only", "checked": "network_identity_and_height", "networks": results}, indent=2))
    return 0 if all(r["ok"] for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
