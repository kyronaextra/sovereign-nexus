"use strict";

const fs = require("fs");
const vm = require("vm");
const assert = require("assert");

function load(file) {
  const sandbox = {
    URL,
    URLSearchParams,
    Intl,
    console,
    fetch,
    AbortSignal,
  };
  vm.createContext(sandbox);
  vm.runInContext(fs.readFileSync(file, "utf8"), sandbox, { filename: file });
  return sandbox;
}

const feeds = load("public/js/feeds.js").JanaFeeds;
const tracker = load("public/js/tracker.js").JanaTracker;

assert.strictEqual(feeds.esc(`<script>"'`), "&lt;script&gt;&quot;&#39;");
assert.strictEqual(feeds.safeBase("javascript:alert(1)"), "");
assert.strictEqual(feeds.safeBase("http://example.com/prices"), "");
assert.strictEqual(feeds.safeBase("https://hermes.example/prices"), "https://hermes.example/prices");
assert.strictEqual(feeds.safeBase("http://127.0.0.1:8080/prices/"), "http://127.0.0.1:8080/prices");
assert.strictEqual(JSON.stringify(feeds.parsePairs("btc-usd, ETH-USD, nope", ["BTC-USD"])), JSON.stringify(["BTC-USD", "ETH-USD"]));
assert.strictEqual(feeds.formatProb(0.62), "62.0%");
assert.strictEqual(feeds.formatUsd(59234), "$59,234");

const event = feeds.summarizeEvent({
  title: "Fed Decision in December?",
  slug: "fed-decision-in-december",
  volume24hr: 1000,
  markets: [{
    groupItemTitle: "No change",
    question: "No change?",
    outcomes: "[\"Yes\", \"No\"]",
    outcomePrices: "[\"0.94\", \"0.06\"]",
  }],
});
assert.strictEqual(event.leader.label, "No change");
assert.strictEqual(event.leader.price, 0.94);
assert.strictEqual(feeds.polyHref(event.slug), "https://polymarket.com/event/fed-decision-in-december");
assert.strictEqual(feeds.polyHref("javascript:alert(1)"), "https://polymarket.com");

const stats = feeds.candleStats([
  [1700000000, 10, 14, 11, 13, 1],
  [1700003600, 12, 15, 13, 12, 1],
]);
assert.strictEqual(stats.rows.length, 2);
assert.strictEqual(stats.high, 15);
assert.strictEqual(stats.low, 10);

const A = "0x4fe146d8c583d6bfa2f872c775665935451294a0";
const B = "0xd5963d5b13ff6b5165c725015dd96a273cf0869d";
const C = "0x725efead9694cd0cad820a8ba9a32567c851242b";
const transfers = [
  { from: tracker.ZERO, to: A, value: 1000000000000000n, block: 1, tx: "0xmint", logIndex: 0 },
  { from: A, to: A, value: 1000000n, block: 2, tx: "0xself", logIndex: 0 },
  { from: A, to: B, value: 1000000000n, block: 3, tx: "0xab", logIndex: 0 },
  { from: B, to: C, value: 2500000n, block: 4, tx: "0xbc1", logIndex: 0 },
  { from: B, to: C, value: 22500000n, block: 4, tx: "0xbc2", logIndex: 1 },
];
const applied = tracker.applyTransfers(transfers);
assert.strictEqual(applied.sum, 1000000000000000n);
assert.strictEqual(applied.holders.length, 3);
assert.strictEqual(applied.holders[0].address, A);
assert.strictEqual(applied.holders[0].balance, 999999000000000n);
assert.strictEqual(applied.holders[1].balance, 975000000n);
assert.strictEqual(applied.holders[2].balance, 25000000n);
assert.strictEqual(tracker.formatUnits(applied.sum, 6), "1,000,000,000");
assert.strictEqual(tracker.formatUnits(25000000n, 6), "25");
assert.strictEqual(tracker.formatPercent(applied.holders[2].balance, applied.sum), "0.0000025%");
assert.ok(tracker.formatPercent(applied.holders[0].balance, applied.sum).startsWith("99.9999"));

const graph = tracker.buildGraph(transfers, 8, 6);
assert.strictEqual(graph.selfCount, 1);
assert.strictEqual(graph.links.length, 3);
const layout = tracker.layoutGraph(graph.links);
assert.ok(layout.left.length >= 1);
assert.ok(layout.right.length >= 1);
assert.strictEqual(tracker.shortAddr(A), "0x4fe1…94a0");
assert.strictEqual(tracker.endpointLabel(tracker.ZERO, "from"), "Mint");
assert.strictEqual(tracker.endpointLabel(tracker.ZERO, "to"), "Burn");

const traced = tracker.traceWallet(transfers, B);
assert.strictEqual(traced.incoming, 1000000000n);
assert.strictEqual(traced.outgoing, 25000000n);
assert.strictEqual(traced.rows.length, 3);

const decoded = tracker.decodeLog({
  topics: [
    "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef",
    "0x" + "0".repeat(24) + A.slice(2),
    "0x" + "0".repeat(24) + B.slice(2),
  ],
  data: "0x3b9aca00",
  blockNumber: "0x10",
  transactionHash: "0xabc",
  logIndex: "0x1",
});
assert.strictEqual(decoded.from, A);
assert.strictEqual(decoded.to, B);
assert.strictEqual(decoded.value, 1000000000n);
assert.strictEqual(decoded.block, 16);
assert.strictEqual(tracker.classifyRpcError(new Error("block range extends beyond current head")), "head");
assert.strictEqual(tracker.classifyRpcError(new Error("query returned more than 10000 results")), "wide");

const config = fs.readFileSync("public/js/config.js", "utf8");
assert.ok(config.includes('etherscanApiKey: ""'));
assert.ok(!/etherscanApiKey:\s*"[A-Za-z0-9]{8,}"/.test(config));
assert.ok(config.includes("0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc"));

const {attrition}=require("../public/js/research.js");
function verify(model){const near=(a,b)=>{if(Math.abs(a-b)>1e-8)throw Error("numeric mismatch")};near(model(100,10,2).remaining,81);near(model(100,0,20).remaining,100);near(model(100,10,0).remaining,100);near(model(100,100,1).remaining,0);near(model(100,10,2).cost,19);for(const args of [[-1,1,1],[1,-1,1],[1,101,1],[1,1,1.5],[Infinity,1,1]]){let rejected=false;try{model(...args)}catch(e){rejected=true}if(!rejected)throw Error("invalid input accepted")}}
verify(attrition);
const {distribution}=require("../public/js/distribution.js");
function verifyDistribution(model){const near=(x,y)=>{if(!Number.isFinite(x)||Math.abs(x-y)>1e-10)throw Error("distribution mismatch")};near(model(50,0,100,10).share,.5);near(model(50,100,0,1).share,.1);near(model(50,100,100,1).share,1);near(model(50,10,0,1).share,.46);near(model(50,10,100,1).share,.55);near(model(50,10,100,0).share,.5);for(const allocation of [0,25,50,100]){const r=model(50,20,allocation,100);near(r.share+9*r.other,1);if(r.other<0||r.share<0||r.share>1)throw Error("invalid balance");}for(const args of [[9,1,1,1],[101,1,1,1],[50,-1,1,1],[50,1,101,1],[50,1,1,1.5],[NaN,1,1,1],[50,1,1,101]]){let bad=false;try{model(...args)}catch(e){bad=true}if(!bad)throw Error("accepted invalid input")}}
verifyDistribution(distribution);
function physicsTests(m){
 const near=(a,b)=>{if(!Number.isFinite(a)||Math.abs(a-b)>1e-9)throw Error(`Expected ${b}, got ${a}`)};
 near(m.clock(0,10),10);near(m.clock(.6,10),8);near(m.clock(.8,0),0);
 near(m.fringe(0,1),1);near(m.fringe(Math.PI,1),0);near(m.fringe(.7,0),.5);
 for(let i=0;i<=20;i++){const t=i/2;const a=m.heat(90,10,.25,t);near(a[0]+a[1],100);if(a[0]<a[1]||a[0]>90)throw Error("Heat ordering");}
 near(m.heat(90,10,0,10)[0],90);near(m.heat(90,10,.5,0)[1],10);
 near(m.stock(.5,.6,0,0),.5);near(m.stock(.5,.6,.6,10),.125);near(m.stock(.5,0,.2,10),.5*Math.exp(-2));near(m.stock(0,.6,.2,10),0);
 for(const h of [0,.3,.6,.9]){let x=m.stock(.5,.6,h,20);if(x<0||x>1)throw Error("Stock bounds");}
 for(const [fn,args] of [["clock",[1,1]],["clock",[-.1,1]],["fringe",[0,1.1]],["heat",[90,10,-1,2]],["stock",[1.1,.6,.1,2]],["stock",[.5,.6,.1,-1]]]){let bad=false;try{m[fn](...args)}catch(e){bad=true}if(!bad)throw Error("Invalid input accepted: "+fn)}
}
physicsTests(require("../public/js/mythos-physics.js"));
console.log("logic checks ok");
