import { before, after, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { validate } from "../lib/validate.mjs";
import { readInventory, assertHonesty } from "../lib/inventory.mjs";

const inventorySchema = JSON.parse(
  readFileSync(new URL("../contracts/inventory.v1.json", import.meta.url), "utf8")
);

const token = "test-token-not-for-production-123456789";
let child, base;
before(async () => {
  child = spawn(process.execPath, ["server.mjs"], {
    env: { ...process.env, HOST: "127.0.0.1", PORT: "0", API_TOKEN: token, MAX_BODY_BYTES: "1024" },
    stdio: ["ignore", "pipe", "pipe"]
  });
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("Server startup timeout")), 5000);
    child.once("error", error => { clearTimeout(timer); reject(error); });
    child.once("exit", code => { clearTimeout(timer); reject(new Error("Server exited: " + code)); });
    child.stdout.once("data", data => {
      const match = String(data).match(/Listening on 127\.0\.0\.1:(\d+)/);
      clearTimeout(timer);
      if (!match) return reject(new Error("Missing port"));
      base = "http://127.0.0.1:" + match[1];
      resolve();
    });
  });
});
after(async () => {
  if (child && child.exitCode === null) {
    const exited = once(child, "exit");
    child.kill("SIGTERM");
    await exited;
  }
});
const auth = { Authorization: "Bearer " + token };

test("public health endpoint", async () => {
  const r = await fetch(base + "/health");
  assert.equal(r.status, 200);
  assert.deepEqual(await r.json(), {status: "ok"});
});
test("protected routes reject missing and incorrect credentials", async () => {
  for (const headers of [{}, {Authorization: "Bearer wrong"}]) {
    const r = await fetch(base + "/api/status", {headers});
    assert.equal(r.status, 401);
    await r.text();
  }
});
test("authenticated status returns versioned contract", async () => {
  const r = await fetch(base + "/api/status", {headers: auth});
  assert.equal(r.status, 200);
  const body = await r.json();
  assert.equal(body.contract, "jana-core/status/v1");
  assert.equal(body.service, "jana-core");
  assert.equal(body.status, "ready");
});
test("inventory rejects anonymous requests", async () => {
  const r = await fetch(base + "/api/inventory");
  assert.equal(r.status, 401);
  await r.text();
});
test("authenticated inventory is real, stamped and honest", async () => {
  const r = await fetch(base + "/api/inventory", {headers: auth});
  assert.equal(r.status, 200);
  const inv = await r.json();
  assert.equal(inv.contract, "jana-core/inventory/v1");
  assert.equal(inv.host.platform, process.platform);
  assert.ok(inv.cpu.logical_count >= 1, "logical cpu count");
  assert.ok(inv.memory.total_bytes > 0, "total memory");
  assert.ok(inv.memory.available_bytes <= inv.memory.total_bytes, "available <= total");
  assert.deepEqual(assertHonesty(inv), [], "honesty: unknown[] covers every unmeasured value");
  if (process.platform === "win32") {
    assert.equal(inv.load_average.measured, false);
    assert.equal(inv.load_average.value, null);
    assert.ok(inv.unknown.some(e => e.path === "load_average.value"), "win32 load avg declared unknown");
  }
});
test("read-only surface: POST to inventory is 405 with Allow: GET", async () => {
  const r = await fetch(base + "/api/inventory", {
    method: "POST", headers: {...auth, "Content-Type": "application/json"}, body: "{}"
  });
  assert.equal(r.status, 405);
  assert.equal(r.headers.get("allow"), "GET");
  await r.text();
});
// Body checks run before routing: malformed bodies report 400/413/415 even on
// a GET-only route; a well-formed body on a GET-only route reports 405.
test("payload validation enforced before method routing", async () => {
  for (const [type, body, status] of [
    ["application/json", "{", 400],
    ["application/json", "[]", 405],
    ["text/plain", "hello", 415],
    ["application/json", JSON.stringify({data: "x".repeat(2000)}), 413]
  ]) {
    const r = await fetch(base + "/api/inventory", {
      method: "POST", headers: {...auth, "Content-Type": type}, body
    });
    assert.equal(r.status, status, `${type} -> ${status}`);
    await r.text();
  }
});
test("unknown authenticated route returns 404", async () => {
  const r = await fetch(base + "/unknown", {headers: auth});
  assert.equal(r.status, 404);
  await r.text();
});
test("startup fails closed without a secret", async () => {
  const p = spawn(process.execPath, ["server.mjs"], {
    env: {...process.env, API_TOKEN: ""}, stdio: "ignore"
  });
  const [code] = await once(p, "exit");
  assert.equal(code, 1);
});
test("contract validator rejects violations", () => {
  const bad = readInventory({version: "0.0.0-test"});
  bad.cpu.logical_count = -1;
  assert.ok(validate(inventorySchema, bad).length > 0, "negative count rejected");
  const bad2 = {...bad, cpu: {...bad.cpu, logical_count: 4}, contract: "not-a-contract"};
  assert.ok(validate(inventorySchema, bad2).length > 0, "bad contract stamp rejected");
});
test("honesty verifier catches unlisted and over-reported unknowns", () => {
  assert.equal(assertHonesty({a: {b: null}, unknown: []}).length, 1, "unlisted null");
  assert.deepEqual(assertHonesty({a: {b: null}, unknown: [{path: "a.b", reason: "not measured"}]}), [], "covered null");
  assert.equal(assertHonesty({a: {b: 1}, unknown: [{path: "a.b", reason: "x"}]}).length, 1, "over-reporting");
});
