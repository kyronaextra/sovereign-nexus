#!/usr/bin/env python3
"""KyX — Sovereign Nexus software wallet (web UI edition).

Run:   python kyx.py [port]     → opens a dashboard on 127.0.0.1:<port> (default 5757)
Keys:  encrypted v3 keystores in ~/.sovereign-wallet/ (geth/MetaMask-compatible)
Rule:  keys never leave this machine; only confirmed transactions broadcast.
"""
import base64, json, os, secrets, sys, time, uuid, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from eth_account import Account
from eth_utils import keccak, to_checksum_address

KEYDIR = os.path.join(os.path.expanduser("~"), ".sovereign-wallet")
os.makedirs(KEYDIR, exist_ok=True)
DEFAULT_RPC = os.environ.get("CHAIN_RPC", "https://arb1.arbitrum.io/rpc")
PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 5757

# ---------------------------------------------------------------- helpers
def ks_list():
    return sorted(f for f in os.listdir(KEYDIR) if f.endswith(".json"))

def ks_meta(fname):
    d = json.load(open(os.path.join(KEYDIR, fname)))
    return {"file": fname, "address": ("0x" + d.get("address")) if d.get("address") else "?"}

def rpc(method, params, rpc=None):
    body = json.dumps({"jsonrpc": "2.0", "method": method, "params": params, "id": 1}).encode()
    req = urllib.request.Request(rpc or DEFAULT_RPC, data=body,
        headers={"Content-Type": "application/json", "User-Agent": "curl/8.9"})
    return json.load(urllib.request.urlopen(req, timeout=45))

def save_ks(key, passphrase):
    acct = Account.from_key(key)
    enc = Account.encrypt(key, passphrase)
    enc["id"] = str(uuid.uuid4())
    path = os.path.join(KEYDIR, f"UTC--{time.strftime('%Y-%m-%dT%H-%M-%S')}--{acct.address.lower()[2:10]}.json")
    with open(path, "w") as f: json.dump(enc, f)
    os.chmod(path, 0o600)
    return acct.address, path

# ---------------------------------------------------------------- x402 signing (EIP-3009)
def x402_header(a, key):
    acct = Account.from_key(key)
    tt = keccak(b"TransferWithAuthorization(address from,address to,uint256 value,uint256 validAfter,uint256 validBefore,bytes32 nonce)")
    dt = keccak(b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)")
    domain = (dt + keccak(a["name"].encode()) + keccak(a["version"].encode())
              + int(a["chainId"]).to_bytes(32, "big") + bytes.fromhex(a["usdc"][2:]))
    struct = (tt + bytes.fromhex(a["from"][2:]) + bytes.fromhex(a["to"][2:])
              + int(a["value"]).to_bytes(32, "big") + int(a["validAfter"]).to_bytes(32, "big")
              + int(a["validBefore"]).to_bytes(32, "big") + bytes.fromhex(a["nonce"][2:]))
    digest = keccak(b"\x19\x01" + domain + keccak(struct))
    signed = acct.unsafe_sign_hash(digest)
    sig = signed.r.to_bytes(32, "big") + signed.s.to_bytes(32, "big") + bytes([signed.v])
    payload = {"x402Version": 1, "scheme": "exact", "network": a.get("network", "arbitrum"),
               "payload": {"signature": "0x" + sig.hex(), "authorization": a}}
    return base64.b64encode(json.dumps(payload).encode()).decode()

# ---------------------------------------------------------------- page
PAGE = """<!doctype html><html><head><meta charset=utf-8><title>KyX · Sovereign Wallet</title>
<style>
:root{--bg:#1a1b26;--panel:#24283b;--ink:#a9b1d6;--acc:#7aa2f7;--ok:#9ece6a;--warn:#f7768e;--dim:#565f89;}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:15px/1.5 'Segoe UI',system-ui}
h1{font-size:26px;color:#c0caf5;margin:0}h1 b{color:var(--acc)}
.wrap{display:grid;grid-template-columns:1fr 340px;gap:14px;padding:18px;max-width:1100px;margin:auto}
.card{background:var(--panel);border:1px solid #2f334d;border-radius:12px;padding:14px 16px;margin-bottom:14px}
.card h2{font-size:13px;text-transform:uppercase;letter-spacing:.08em;color:var(--dim);margin:0 0 10px}
button{background:var(--acc);border:0;border-radius:8px;color:#1a1b26;font-weight:600;padding:8px 14px;cursor:pointer}
button.ghost{background:#2f334d;color:var(--ink)}
input,textarea{width:100%;background:#16161e;border:1px solid #2f334d;color:var(--ink);border-radius:8px;padding:8px;margin:4px 0;font:inherit}
textarea{min-height:110px;font-family:Consolas,monospace;font-size:13px}
.addr{font-family:Consolas,monospace;color:#e0af68;word-break:break-all}
.ok{color:var(--ok)}.warn{color:var(--warn)}.stat{font-family:Consolas,monospace;font-size:12.5px;white-space:pre-wrap;color:#89ddff}
.mono{font-family:Consolas,monospace}small{color:var(--dim)}
.tag{display:inline-block;background:#2f334d;border-radius:6px;padding:2px 8px;margin:2px;font-size:12px}
</style></head><body>
<div style="padding:16px 18px 0;max-width:1100px;margin:auto">
<h1><b>KyX</b> · sovereign wallet <small>— keys stay on this machine</small></h1>
</div><div class="wrap">
<div>
  <div class="card"><h2>Keyring</h2><div id="accs">…</div>
    <button onclick="load()">refresh</button> <button class=ghost onclick="create()">+ create random</button></div>
  <div class="card"><h2>Import a key</h2>
    <textarea id="ikey" placeholder="paste raw private key (0x…) — never leaves this machine"></textarea>
    <input id="ipass" type="password" placeholder="new passphrase (encrypts it)">
    <button onclick="importKey()">import</button><div id="iout" class="stat"></div></div>
  <div class="card"><h2>Send ETH <small>(dry-run preview by default)</small></h2>
    <select id="sks"></select>
    <input id="spass" type="password" placeholder="keystore passphrase">
    <input id="sto" placeholder="recipient 0x…">
    <input id="samt" placeholder="amount (e.g. 0.001)">
    <label><input type="checkbox" id="sdry" checked style="width:auto"> dry-run (preview only)</label>
    <button onclick="send()">sign & go</button><div id="sout" class="stat"></div></div>
  <div class="card"><h2>x402 signer <small>(EIP-3009 · feeds the Sovereign facilitator)</small></h2>
    <select id="xks"></select>
    <input id="xpass" type="password" placeholder="keystore passphrase">
    <textarea id="xauth">{"from":"","to":"","value":"25000","validAfter":"0","validBefore":"0","nonce":"","chainId":42161,"usdc":"0xaf88d065e77c8cC2239327C5EDb3A432268e5831","name":"USD Coin","version":"2","network":"arbitrum"}</textarea>
    <button onclick="sign402()">sign x402 →</button><div id="xout" class="stat"></div></div>
</div><div class="card"><h2>Balance check</h2>
  <input id="baddr" placeholder="any address 0x…">
  <small>rpc: <span id="brpc" class="mono"></span></small><br>
  <button onclick="bal()">check on-chain</button><div id="bout" class="stat"></div>
  <hr style="border-color:#2f334d"><small>Keystores: ~/.sovereign-wallet/ · v3 format ·
  exportable to MetaMask · passphrase never stored · settlement requires you.</small></div>
</div></div>
<script>
const $=id=>document.getElementById(id);
async function api(ep,body){const r=await fetch(ep,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body||{})});const j=await r.json();if(j.error)throw j.error;return j;}
function load(){fetch('/api/accounts').then(r=>r.json()).then(j=>{
  $('accs').innerHTML=j.accounts.length?j.accounts.map(a=>`<div><span class="addr">${a.address}</span><br><span class="mono">${a.address}</span></div><hr style="border-color:#2f334d">`).join(''):'<small>empty — import or create</small>';
  const opts='<option value="">— pick keystore —</option>'+j.accounts.map(a=>`<option>${a.file}</option>`).join('');
  $('sks').innerHTML=opts;$('xks').innerHTML=opts;
  $('brpc').textContent=j.rpc;
});}
function create(){api('/api/create',{passphrase:prompt('new passphrase for the new account:')||''}).then(j=>{alert(j.address);load()}).catch(e=>alert('KyX: '+e));}
function importKey(){api('/api/import',{key:$('ikey').value,passphrase:$('ipass').value}).then(j=>{$('iout').textContent='imported ✓ '+j.address;$('ikey').value='';$('ipass').value='';load()}).catch(e=>$('iout').textContent='KyX: '+e);}
function bal(){fetch('/api/balance?addr='+encodeURIComponent($('baddr').value)).then(r=>r.json()).then(j=>{$('bout').textContent=(j.eth!==undefined?j.eth+' ETH':'error: '+j.error)}).catch(e=>$('bout').textContent='KyX: '+e);}
function send(){api('/api/send',{ks:$('sks').value,passphrase:$('spass').value,to:$('sto').value,amount:$('samt').value,dry:$('sdry').checked}).then(j=>{
  $('sout').textContent=JSON.stringify(j,null,1)}).catch(e=>$('sout').textContent='KyX: '+e);}
function sign402(){let a={'to':'0x'+'1a'.repeat(20)};try{a=JSON.parse($('xauth').value)}catch(e){}
  api('/api/x402',{ks:$('xks').value,passphrase:$('xpass').value,auth:a}).then(j=>{
  $('xout').textContent=j.xpayment;$('out');}).catch(e=>$('xout').textContent='KyX: '+e);}
load();
</script></body></html>"""

# ---------------------------------------------------------------- server
class H(BaseHTTPRequestHandler):
    def _json(self, obj, code=200):
        b = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)
    def log_message(self, *a): pass
    def _body(self):
        n = int(self.headers.get("Content-Length", 0) or 0)
        return json.loads(self.rfile.read(n) or b"{}")

    def do_GET(self):
        if self.path == "/":
            b = PAGE.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(b)))
            self.end_headers()
            self.wfile.write(b)
        elif self.path == "/api/accounts":
            self._json({"accounts": [ks_meta(f) for f in ks_list()], "rpc": DEFAULT_RPC})
        elif self.path.startswith("/api/balance"):
            q = dict(p.split("=", 1) for p in self.path.split("?", 1)[1].split("&"))
            addr = to_checksum_address(q["addr"])
            try:
                wei = int(rpc("eth_getBalance", [addr, "latest"])["result"], 16)
                self._json({"eth": f"{wei/1e18:.9f}", "address": addr})
            except Exception as e:
                self._json({"error": str(e)}, 502)
        else:
            self.send_error(404)

    def do_POST(self):
        try:
            b = self._body()
            ep = self.path
            if ep == "/api/create":
                import secrets as _s
                key = "0x" + _s.token_hex(32)
                addr, path = save_ks(key, b["passphrase"])
                self._json({"address": addr, "ok": True})
            elif ep == "/api/import":
                key = b["key"].strip()
                key = key if key.startswith("0x") else "0x" + key
                addr, path = save_ks(key, b["passphrase"])
                self._json({"address": addr, "ok": True})
            elif ep == "/api/send":
                key = Account.decrypt(json.load(open(os.path.join(KEYDIR, b["ks"]))), b["passphrase"])
                acct = Account.from_key(key)
                to = to_checksum_address(b["to"])
                wei = int(float(b["amount"]) * 1e18)
                chain = int(rpc("eth_chainId", [])["result"], 16)
                nonce = int(rpc("eth_getTransactionCount", [acct.address, "pending"])["result"], 16)
                gp = int(rpc("eth_gasPrice", [])["result"], 16)
                est = int(rpc("eth_estimateGas", [{"from": acct.address, "to": to, "value": wei}])["result"], 16)
                gas = int(est * 1.2)
                tx = {"type": 0, "chainId": chain, "nonce": nonce, "gas": gas,
                      "gasPrice": gp, "to": to, "value": wei}
                if b.get("dry", True):
                    self._json({"dry_run": True, "tx": tx,
                                "max_cost_eth": (gas * gp + wei) / 1e18,
                                "note": "preview only — uncheck dry-run to broadcast"})
                    return
                signed = acct.sign_transaction(tx)
                r = rpc("eth_sendRawTransaction", ["0x" + signed.raw_transaction.hex()])
                if "error" in r:
                    self._json({"error": r["error"]}, 400)
                    return
                self._json({"broadcast": r["result"]})
            elif ep == "/api/x402":
                key = Account.decrypt(json.load(open(os.path.join(KEYDIR, b["ks"]))), b["passphrase"])
                acct = Account.from_key(key)
                a = dict(b["auth"]); a["from"] = acct.address
                self._json({"xpayment": x402_header(a, key)})
            else:
                self.send_error(404)
        except Exception as e:
            self._json({"error": f"{type(e).__name__}: {e}"}, 400)

if __name__ == "__main__":
    url = f"http://127.0.0.1:{PORT}"
    print(f"KyX sovereign wallet → {url}  (Ctrl+C to stop)")
    ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
