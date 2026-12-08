#!/usr/bin/env python3
"""verify-deployed.py — Sovereign reproducible-build verifier.

Proves that the bytecode living on-chain at a given address IS the result of
compiling our local source — with zero third-party services.

Method:
  1. recompile JANA402v2.sol locally with the pinned compiler + settings
  2. fetch the deployed runtime bytecode via eth_getCode
  3. byte-compare (deployed runtime == compiled bin-runtime)

Usage:  python verify-deployed.py <contract-address> [rpc] [source] [bin]
Exit 0 = verified, 1 = mismatch, 2 = setup error.
"""
import sys, os, json, urllib.request

ADDRESS = sys.argv[1] if len(sys.argv) > 1 else "0x2bb1788a19194932feda336520b6fe94a202b852"
RPC     = sys.argv[2] if len(sys.argv) > 2 else "https://ethereum-rpc.publicnode.com"
SOURCE  = sys.argv[3] if len(sys.argv) > 3 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "JANA402v2.sol")
PINNED  = sys.argv[4] if len(sys.argv) > 4 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "JANA402v2.bin")
SOLC    = "0.8.28"

def get_code():
    body = json.dumps({"jsonrpc": "2.0", "method": "eth_getCode",
                       "params": [ADDRESS, "latest"], "id": 1}).encode()
    req = urllib.request.Request(RPC, data=body,
        headers={"Content-Type": "application/json", "User-Agent": "curl/8.9"})
    return json.load(urllib.request.urlopen(req, timeout=45))["result"][2:]

def compile_runtime():
    import solcx
    solcx.install_solc(SOLC)
    out = solcx.compile_files([SOURCE], output_values=["bin-runtime"],
                              solc_version=SOLC, optimize=True, optimize_runs=200)
    key = [k for k in out if "JANA402v2" in k][0]
    return out[key]["bin-runtime"]

def main():
    if not os.path.exists(SOURCE):
        print(f"source missing: {SOURCE}"); return 2
    print(f"recompiling pinned {SOLC} optimized(200) …")
    try:
        runtime = compile_runtime()
    except Exception as e:
        print(f"solver error: {e}"); return 2
    print(f"fetching on-chain code for {ADDRESS} …")
    chain = get_code()
    local = runtime.lower()
    chain_l = chain.lower()
    print(f"local runtime : {len(local)//2} bytes")
    print(f"chain runtime : {len(chain_l)//2} bytes")
    if local == chain_l:
        print("\n✅ VERIFIED — on-chain bytecode byte-identical to local source build.")
        print("   This deployment is our code, provably, with no third party.")
        return 0
    if chain_l.startswith(local[:200]) and len(chain_l) == len(local):
        print("\n⚠ same length, divergent bytes — investigate metadata hash section.")
        for i,(a,b) in enumerate(zip(local, chain_l)):
            if a != b:
                print(f"first diff at byte {i//2}: local={local[max(0,i-8):i+8]} chain={chain_l[max(0,i-8):i+8]}")
                break
    else:
        print("\n❌ MISMATCH — the on-chain code is NOT this source build.")
    return 1

if __name__ == "__main__":
    sys.exit(main())
