// /x402-test/ page logic. Testnet only. Signs an off-chain EIP-3009 authorization only.
// Never calls eth_sendTransaction or any transaction method.
import { createPublicClient, http, formatUnits } from "/js/x402-viem.bundle.js";

const C = globalThis.X402Core;
const CHAIN_HEX = "0x66eee";
const RPC = "https://sepolia-rollup.arbitrum.io/rpc";
const $ = (id) => document.getElementById(id);

let requirements = null; // decoded PaymentRequired
let requirement = null;  // chosen accepts[] entry
let account = null;

function show(id, value) {
  $(id).textContent = typeof value === "string" ? value : JSON.stringify(value, null, 2);
}
function status(id, text, kind) {
  const el = $(id);
  el.textContent = text;
  el.className = "x402-status" + (kind ? " " + kind : "");
}
function shortErr(e) {
  if (!e) return "unknown error";
  if (e.code === 4001) return "Request rejected in the wallet.";
  return e.shortMessage || e.message || String(e);
}

async function readJson(res) {
  const text = await res.text();
  try { return JSON.parse(text); } catch { return { raw: text }; }
}

// (a) Request resource
async function requestResource() {
  status("req-status", "Requesting…");
  try {
    const res = await fetch(C.ENDPOINT, { method: "GET" });
    const body = await readJson(res);
    const hdr = res.headers.get("payment-required");
    let decoded = null, source = "body";
    if (hdr) { decoded = C.decodeHeader(hdr); source = "PAYMENT-REQUIRED header"; }
    else decoded = body;
    show("req-status-code", "HTTP " + res.status + " " + res.statusText);
    show("req-header-raw", hdr || "(PAYMENT-REQUIRED header not readable by this browser; using the identical JSON body)");
    show("req-decoded", decoded);
    show("req-source", "Decoded from: " + source + (hdr ? "" : " (header not exposed)"));
    if (res.status !== 402) { requirements = null; status("req-status", "Expected 402, got " + res.status, "bad"); return; }
    requirements = decoded;
    requirement = C.pickRequirement(decoded);
    const a = requirement;
    $("sum-amount").textContent = C.formatAmount(a.amount) + " x402JANA (" + a.amount + " atomic, 6 decimals)";
    $("sum-asset").textContent = a.asset;
    $("sum-payto").textContent = a.payTo;
    $("sum-network").textContent = a.network;
    $("sum-scheme").textContent = a.scheme + " · valid " + a.maxTimeoutSeconds + " s · EIP-712 domain " + (a.extra && a.extra.name) + " v" + (a.extra && a.extra.version);
    status("req-status", "402 Payment Required received and decoded.", "ok");
    updateButtons();
  } catch (e) {
    status("req-status", "Request failed: " + shortErr(e), "bad");
  }
}

// (b) Connect wallet
async function ensureChain(eth) {
  const current = await eth.request({ method: "eth_chainId" });
  if (String(current).toLowerCase() === CHAIN_HEX) return;
  try {
    await eth.request({ method: "wallet_switchEthereumChain", params: [{ chainId: CHAIN_HEX }] });
  } catch (e) {
    if (e && (e.code === 4902 || (e.data && e.data.originalError && e.data.originalError.code === 4902))) {
      await eth.request({
        method: "wallet_addEthereumChain",
        params: [{
          chainId: CHAIN_HEX,
          chainName: "Arbitrum Sepolia",
          nativeCurrency: { name: "Ether", symbol: "ETH", decimals: 18 },
          rpcUrls: [RPC],
          blockExplorerUrls: ["https://sepolia.arbiscan.io"],
        }],
      });
    } else throw e;
  }
}

async function showBalance(addr) {
  try {
    const client = createPublicClient({ transport: http(RPC) });
    const bal = await client.readContract({
      address: C.TOKEN,
      abi: [{ type: "function", name: "balanceOf", stateMutability: "view", inputs: [{ name: "a", type: "address" }], outputs: [{ type: "uint256" }] }],
      functionName: "balanceOf",
      args: [addr],
    });
    $("wallet-balance").textContent = formatUnits(bal, 6) + " x402JANA (" + bal.toString() + " atomic)";
  } catch (e) {
    $("wallet-balance").textContent = "balance unavailable: " + shortErr(e);
  }
}

async function connectWallet() {
  const eth = window.ethereum;
  if (!eth) { status("wallet-status", "No injected wallet found. Open this page in a browser with MetaMask or Coinbase Wallet.", "bad"); return; }
  status("wallet-status", "Connecting…");
  try {
    const accounts = await eth.request({ method: "eth_requestAccounts" });
    await ensureChain(eth);
    account = accounts[0];
    $("wallet-address").textContent = account;
    const chain = await eth.request({ method: "eth_chainId" });
    $("wallet-chain").textContent = chain + (String(chain).toLowerCase() === CHAIN_HEX ? " (Arbitrum Sepolia)" : " (not Arbitrum Sepolia)");
    await showBalance(account);
    status("wallet-status", "Wallet connected.", "ok");
    updateButtons();
  } catch (e) {
    status("wallet-status", "Connect failed: " + shortErr(e), "bad");
  }
}

// (c) Sign & retry
async function signAndRetry() {
  const eth = window.ethereum;
  if (!requirements || !requirement) { status("sign-status", "Click “Request resource” first.", "bad"); return; }
  if (!account || !eth) { status("sign-status", "Connect a wallet first.", "bad"); return; }
  status("sign-status", "Waiting for your signature in the wallet…");
  try {
    await ensureChain(eth);
    const now = Math.floor(Date.now() / 1000);
    const nonce = C.randomNonce();
    const { authorization, typedData } = C.buildTypedData(requirement, account, now, nonce);
    show("typed-data", typedData);
    const signature = await eth.request({ method: "eth_signTypedData_v4", params: [account, JSON.stringify(typedData)] });
    const payload = C.buildPaymentPayload(requirements, requirement, authorization, signature);
    const header = C.encodeHeader(payload);
    show("payment-payload", payload);
    show("payment-signature", header);

    status("sign-status", "Signed. Retrying with PAYMENT-SIGNATURE…");
    const res = await fetch(C.ENDPOINT, { method: "GET", headers: { "PAYMENT-SIGNATURE": header } });
    const body = await readJson(res);
    show("retry-status-code", "HTTP " + res.status + " " + res.statusText);
    show("retry-body", body);
    const pr = res.headers.get("payment-response");
    show("retry-response-header", pr ? JSON.stringify(C.decodeHeader(pr), null, 2) : "(PAYMENT-RESPONSE header not readable by this browser)");
    const curl = "curl -i -H 'PAYMENT-SIGNATURE: " + header + "' '" + C.ENDPOINT + "'";
    show("retry-curl", curl);
    if (res.status === 200 && body && body.testMode === true) {
      status("sign-status", "200 test mode: signature NOT verified, NOT settled, no tokens moved.", "ok");
    } else {
      status("sign-status", "Unexpected response " + res.status, "bad");
    }
  } catch (e) {
    status("sign-status", "Sign & retry failed: " + shortErr(e), "bad");
  }
}

function updateButtons() {
  $("btn-sign").disabled = !(requirements && requirement && account);
}

function copyFrom(id) {
  const t = $(id).textContent;
  if (navigator.clipboard) navigator.clipboard.writeText(t).catch(() => {});
}

$("btn-request").addEventListener("click", requestResource);
$("btn-connect").addEventListener("click", connectWallet);
$("btn-sign").addEventListener("click", signAndRetry);
document.querySelectorAll("[data-copy-target]").forEach((b) => b.addEventListener("click", () => copyFrom(b.getAttribute("data-copy-target"))));
if (window.ethereum && window.ethereum.on) {
  window.ethereum.on("accountsChanged", () => { account = null; $("wallet-address").textContent = "—"; updateButtons(); status("wallet-status", "Account changed. Connect again."); });
  window.ethereum.on("chainChanged", () => { if (account) connectWallet(); });
}
updateButtons();
