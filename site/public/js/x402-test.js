// /x402-test/ page logic. Three modes:
//  - Test prototype (default): Arbitrum Sepolia x402JANA, signature only. Never sends a transaction.
//  - Real demo: Arbitrum Sepolia x402JANA. The user's own wallet submits transferWithAuthorization.
//  - Mainnet: Arbitrum One USDC ($0.01). The user's own wallet submits transferWithAuthorization.
// The page never asks for or holds a private key. Transactions are only ever requested from the
// user's own wallet, only in a settling mode, and only after the acknowledgement checkbox is ticked.
import { createPublicClient, http, formatUnits } from "/js/x402-viem.bundle.js";

const C = globalThis.X402Core;
const $ = (id) => document.getElementById(id);

let mode = "prototype";
let requirements = null;
let requirement = null;
let account = null;

const M = () => C.getMode(mode);
const endpoint = () => C.ENDPOINT + "?mode=" + mode;

function show(id, value) { $(id).textContent = typeof value === "string" ? value : JSON.stringify(value, null, 2); }
function status(id, text, kind) { const el = $(id); el.textContent = text; el.className = "x402-status" + (kind ? " " + kind : ""); }
function shortErr(e) {
  if (!e) return "unknown error";
  if (e.code === 4001) return "Request rejected in the wallet.";
  return e.shortMessage || e.message || String(e);
}
async function readJson(res) { const t = await res.text(); try { return JSON.parse(t); } catch { return { raw: t }; } }
const client = () => createPublicClient({ transport: http(M().rpc) });
const erc20BalanceAbi = [{ type: "function", name: "balanceOf", stateMutability: "view", inputs: [{ name: "a", type: "address" }], outputs: [{ type: "uint256" }] }];

function resetFlow() {
  requirements = null; requirement = null;
  status("req-status", "Not requested yet.");
  for (const id of ["req-status-code", "sum-amount", "sum-asset", "sum-payto", "sum-network", "sum-scheme", "retry-status-code"]) $(id).textContent = "—";
  for (const id of ["retry-body", "retry-response-header", "retry-curl"]) $(id).textContent = "—";
  $("tx-row").hidden = true;
  $("ack").checked = false;
  updateButtons();
}

function applyMode() {
  const mainnet = $("mainnet-switch").checked;
  mode = mainnet ? "mainnet" : (document.querySelector('input[name="testmode"]:checked') || {}).value || "prototype";
  const m = M();
  document.body.classList.toggle("mode-mainnet", mainnet);
  document.body.classList.toggle("mode-demo", mode === "demo");
  $("testmode-fieldset").disabled = mainnet;
  const banner = $("mode-banner");
  banner.textContent = mode === "prototype"
    ? "Test prototype: testnet signature only. Signature not verified, nothing settles, no tokens move."
    : mode === "demo"
      ? "Real demo: you send real testnet x402JANA on Arbitrum Sepolia from your own wallet. Payments are final — no refunds."
      : "MAINNET: Real USDC on Arbitrum One from your own wallet. Payments are final — no refunds.";
  $("mode-summary").textContent = m.label + " · " + m.chainName + " (chain " + m.chainId + ", " + m.network + ") · " +
    C.formatAmount(m.amount) + " " + m.symbol + (mode === "mainnet" ? " ($0.01)" : "") + " · asset " + m.asset;
  $("settle-panel").hidden = !m.settles;
  if (m.settles) {
    $("ack-text").textContent = mode === "mainnet"
      ? "Real USDC on Arbitrum One from your own wallet. Payments are final — no refunds."
      : "Real demo: you pay from your own wallet. Payments are final — no refunds.";
    $("pay-line").textContent = "You will send exactly " + C.formatAmount(m.amount) + " " + m.symbol +
      (mode === "mainnet" ? " ($0.01 real USDC)" : " (testnet)") + " to " + C.PAY_TO + " on " + m.chainName + ". You also pay gas in ETH on " + m.chainName + ".";
  }
  $("btn-sign").textContent = m.settles ? "Sign, send & retry" : "Sign & retry";
  $("endpoint-url").textContent = endpoint();
  $("hero-eyebrow").textContent = "HTTP 402 · x402 v2 · exact scheme · " + m.chainName + " · chain " + m.chainId;
  resetFlow();
  if (account) refreshBalances();
}

// (a) Request resource
async function requestResource() {
  status("req-status", "Requesting…");
  try {
    const res = await fetch(endpoint(), { method: "GET" });
    const body = await readJson(res);
    const hdr = res.headers.get("payment-required");
    const decoded = hdr ? C.decodeHeader(hdr) : body;
    show("req-status-code", "HTTP " + res.status + " " + res.statusText);
    show("req-header-raw", hdr || "(PAYMENT-REQUIRED header not readable; using the identical JSON body)");
    show("req-decoded", decoded);
    show("req-source", "Decoded from: " + (hdr ? "PAYMENT-REQUIRED header" : "body"));
    if (res.status !== 402) { requirements = null; status("req-status", "Expected 402, got " + res.status, "bad"); return; }
    requirement = C.pickRequirement(decoded, mode);
    requirements = decoded;
    const a = requirement;
    $("sum-amount").textContent = C.formatAmount(a.amount) + " " + M().symbol + " (" + a.amount + " atomic, 6 decimals)" + (mode === "mainnet" ? " = $0.01" : "");
    $("sum-asset").textContent = a.asset;
    $("sum-payto").textContent = a.payTo;
    $("sum-network").textContent = a.network;
    $("sum-scheme").textContent = a.scheme + " · valid " + a.maxTimeoutSeconds + " s · EIP-712 domain " + a.extra.name + " v" + a.extra.version;
    status("req-status", "402 Payment Required received and checked against the hard-coded " + M().label + " values.", "ok");
  } catch (e) {
    requirements = null; requirement = null;
    status("req-status", "Request failed: " + shortErr(e), "bad");
  }
  updateButtons();
}

// (b) Connect wallet
async function ensureChain(eth) {
  const want = M().chainIdHex;
  const current = await eth.request({ method: "eth_chainId" });
  if (String(current).toLowerCase() === want) return;
  const m = M();
  try {
    await eth.request({ method: "wallet_switchEthereumChain", params: [{ chainId: want }] });
  } catch (e) {
    if (e && (e.code === 4902 || (e.data && e.data.originalError && e.data.originalError.code === 4902))) {
      await eth.request({ method: "wallet_addEthereumChain", params: [{
        chainId: want, chainName: m.chainName,
        nativeCurrency: { name: "Ether", symbol: "ETH", decimals: 18 },
        rpcUrls: [m.rpc], blockExplorerUrls: [m.explorer],
      }] });
    } else throw e;
  }
  const after = await eth.request({ method: "eth_chainId" });
  if (String(after).toLowerCase() !== want) throw new Error("Wallet is not on " + m.chainName + " (" + want + "); refusing.");
}

async function refreshBalances() {
  const m = M();
  $("bal-label").textContent = m.symbol + " balance";
  try {
    const bal = await client().readContract({ address: m.asset, abi: erc20BalanceAbi, functionName: "balanceOf", args: [account] });
    $("wallet-balance").textContent = formatUnits(bal, 6) + " " + m.symbol + " (" + bal.toString() + " atomic)";
  } catch (e) { $("wallet-balance").textContent = "balance unavailable: " + shortErr(e); }
  try {
    const eth = await client().getBalance({ address: account });
    $("wallet-eth").textContent = formatUnits(eth, 18) + " ETH on " + m.chainName;
    $("faucet-note").hidden = !(m.settles && eth === 0n);
    $("faucet-note").textContent = m.mode === "mainnet"
      ? "This wallet has 0 ETH on Arbitrum One, so it cannot pay gas. You need a little ETH on Arbitrum One first."
      : "This wallet has 0 Sepolia ETH, so it cannot pay gas. Get Arbitrum Sepolia ETH from a public faucet (search “Arbitrum Sepolia faucet”), then reconnect.";
  } catch (e) { $("wallet-eth").textContent = "ETH balance unavailable: " + shortErr(e); }
  const chain = await window.ethereum.request({ method: "eth_chainId" }).catch(() => "?");
  $("wallet-chain").textContent = chain + (String(chain).toLowerCase() === m.chainIdHex ? " (" + m.chainName + ")" : " (not " + m.chainName + ")");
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
    await refreshBalances();
    status("wallet-status", "Wallet connected.", "ok");
  } catch (e) { status("wallet-status", "Connect failed: " + shortErr(e), "bad"); }
  updateButtons();
}

async function waitReceipt(hash) {
  const c = client();
  for (let i = 0; i < 90; i++) {
    const r = await c.getTransactionReceipt({ hash }).catch(() => null);
    if (r) return r;
    await new Promise((res) => setTimeout(res, 2000));
  }
  throw new Error("Timed out waiting for the receipt. Check the transaction on the explorer before retrying.");
}

// (c) Sign (& send) & retry
async function signAndRetry() {
  const eth = window.ethereum;
  const m = M();
  if (!requirements || !requirement) { status("sign-status", "Click “Request resource” first.", "bad"); return; }
  if (!account || !eth) { status("sign-status", "Connect a wallet first.", "bad"); return; }
  if (m.settles && !$("ack").checked) { status("sign-status", "Tick the acknowledgement checkbox first.", "bad"); return; }
  $("btn-sign").disabled = true;
  try {
    C.assertRequirement(requirement, m); // hard guard right before signing
    await ensureChain(eth);

    if (m.settles) {
      const tok = await client().readContract({ address: m.asset, abi: erc20BalanceAbi, functionName: "balanceOf", args: [account] });
      if (tok < BigInt(m.amount)) throw new Error("Your " + m.symbol + " balance (" + formatUnits(tok, 6) + ") is below " + C.formatAmount(m.amount) + ". Nothing was signed.");
      const gas = await client().getBalance({ address: account });
      if (gas === 0n) throw new Error("Your wallet has 0 ETH on " + m.chainName + " for gas. Nothing was signed.");
    }

    status("sign-status", "Waiting for your signature in the wallet…");
    const nonce = C.randomNonce();
    const { authorization, typedData } = C.buildTypedData(requirement, account, Math.floor(Date.now() / 1000), nonce, mode);
    show("typed-data", typedData);
    const signature = await eth.request({ method: "eth_signTypedData_v4", params: [account, JSON.stringify(typedData)] });

    let txHash = null;
    if (m.settles) {
      const data = C.encodeTransferWithAuthorization(authorization, signature);
      status("sign-status", "Signed. Confirm the transaction in your wallet: " + C.formatAmount(m.amount) + " " + m.symbol +
        (mode === "mainnet" ? " ($0.01)" : "") + " to " + C.PAY_TO + " on " + m.chainName + ".");
      // Re-check chain immediately before asking the wallet to send.
      const chainNow = await eth.request({ method: "eth_chainId" });
      if (String(chainNow).toLowerCase() !== m.chainIdHex) throw new Error("Wallet left " + m.chainName + "; refusing to send.");
      txHash = await eth.request({ method: "eth_sendTransaction", params: [{ from: account, to: m.asset, data, value: "0x0", chainId: m.chainIdHex }] });
      $("tx-row").hidden = false;
      $("tx-hash").textContent = txHash;
      $("tx-link").href = m.explorer + "/tx/" + txHash;
      $("tx-link").textContent = "View on " + (m.mode === "mainnet" ? "Arbiscan" : "Arbiscan Sepolia");
      status("sign-status", "Transaction sent. Waiting for confirmation…");
      const rcpt = await waitReceipt(txHash);
      if (rcpt.status !== "success") throw new Error("Transaction reverted on-chain: " + txHash);
    }

    const payload = C.buildPaymentPayload(requirements, requirement, authorization, signature, txHash);
    const header = C.encodeHeader(payload);
    show("payment-payload", payload);
    show("payment-signature", header);
    status("sign-status", "Retrying with PAYMENT-SIGNATURE…");
    const res = await fetch(endpoint(), { method: "GET", headers: { "PAYMENT-SIGNATURE": header } });
    const body = await readJson(res);
    show("retry-status-code", "HTTP " + res.status + " " + res.statusText);
    show("retry-body", body);
    const pr = res.headers.get("payment-response");
    show("retry-response-header", pr ? JSON.stringify(C.decodeHeader(pr), null, 2) : "(PAYMENT-RESPONSE header not readable by this browser)");
    show("retry-curl", "curl -i -H 'PAYMENT-SIGNATURE: " + header + "' '" + endpoint() + "'");

    if (!m.settles && res.status === 200 && body && body.testMode === true) {
      status("sign-status", "200 test mode: signature NOT verified, NOT settled, no tokens moved.", "ok");
    } else if (m.settles && res.status === 200 && body && body.settled === true && body.verified === true) {
      status("sign-status", "200: payment verified on-chain and settled. Tx " + body.txHash, "ok");
    } else if (m.settles && res.status === 402) {
      status("sign-status", "402: server did not verify the payment (" + (body && body.errorReason) + "). " + ((body && body.message) || ""), "bad");
    } else {
      status("sign-status", "Unexpected response " + res.status, "bad");
    }
  } catch (e) {
    status("sign-status", "Failed: " + shortErr(e), "bad");
  }
  updateButtons();
}

function updateButtons() {
  const ready = !!(requirements && requirement && account);
  $("btn-sign").disabled = !(ready && (!M().settles || $("ack").checked));
}

$("btn-request").addEventListener("click", requestResource);
$("btn-connect").addEventListener("click", connectWallet);
$("btn-sign").addEventListener("click", signAndRetry);
$("ack").addEventListener("change", updateButtons);
$("mainnet-switch").addEventListener("change", applyMode);
document.querySelectorAll('input[name="testmode"]').forEach((r) => r.addEventListener("change", applyMode));
document.querySelectorAll("[data-copy-target]").forEach((b) => b.addEventListener("click", () => { if (navigator.clipboard) navigator.clipboard.writeText($(b.getAttribute("data-copy-target")).textContent).catch(() => {}); }));
if (window.ethereum && window.ethereum.on) {
  window.ethereum.on("accountsChanged", () => { account = null; $("wallet-address").textContent = "—"; updateButtons(); status("wallet-status", "Account changed. Connect again."); });
  window.ethereum.on("chainChanged", () => { if (account) refreshBalances(); });
}
applyMode();
