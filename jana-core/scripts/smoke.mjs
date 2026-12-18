#!/usr/bin/env node
// End-to-end smoke: real server, real host data, cleanup to zero.
// Run from the repository root: npm run smoke
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";

const checks = [];
const check = (name, ok, detail = "") => { checks.push([name, Boolean(ok), detail]); };

const token = randomBytes(24).toString("hex");
const child = spawn(process.execPath, ["server.mjs"], {
  env: { ...process.env, HOST: "127.0.0.1", PORT: "0", API_TOKEN: token, MAX_BODY_BYTES: "1024" },
  stdio: ["ignore", "pipe", "pipe"]
});

let port = null;
child.stdout.on("data", (data) => {
  const match = String(data).match(/Listening on 127\.0\.0\.1:(\d+)/);
  if (match) port = Number(match[1]);
});

await new Promise((resolve, reject) => {
  const timer = setTimeout(() => reject(new Error("startup timeout")), 5000);
  const iv = setInterval(() => {
    if (port !== null) { clearTimeout(timer); clearInterval(iv); resolve(); }
  }, 25);
  child.once("exit", (code) => { clearTimeout(timer); clearInterval(iv); reject(new Error("server exited early: " + code)); });
});

const base = "http://127.0.0.1:" + port;
const auth = { Authorization: "Bearer " + token };

const health = await fetch(base + "/health");
check("health is public 200", health.status === 200);
const healthBody = await health.json();
check("health body is exactly {status:ok}", JSON.stringify(healthBody) === JSON.stringify({ status: "ok" }), JSON.stringify(healthBody));

const anon = await fetch(base + "/api/inventory");
check("inventory rejects anonymous with 401", anon.status === 401);
await anon.text();

const invRes = await fetch(base + "/api/inventory", { headers: auth });
check("inventory authorized 200", invRes.status === 200);
const inv = await invRes.json();
check("contract stamped v1", inv.contract === "jana-core/inventory/v1", inv.contract);
check("logical cpu count > 0", Number.isInteger(inv.cpu?.logical_count) && inv.cpu.logical_count > 0, String(inv.cpu?.logical_count));
check("total memory > 0", Number(inv.memory?.total_bytes) > 0);
check("available memory <= total", inv.memory?.available_bytes <= inv.memory?.total_bytes);
check("platform matches this host", inv.host?.platform === process.platform);
check("unknowns array present", Array.isArray(inv.unknown));
if (process.platform === "win32") {
  check("win32 load average marked unmeasured", inv.load_average?.measured === false && inv.load_average?.value === null);
  check("win32 unmeasured field declared in unknown[]", inv.unknown?.some((e) => e.path === "load_average.value"));
}

const bad = await fetch(base + "/api/inventory", {
  method: "POST", headers: { ...auth, "Content-Type": "application/json" }, body: "{}"
});
check("POST to read-only route is 405", bad.status === 405);
await bad.text();

child.kill("SIGTERM");
const [code, signal] = await once(child, "exit");
// Platform reality, measured not assumed: on POSIX an external SIGTERM runs
// the graceful drain (server.mjs stop()) and exits 0. On win32 Node maps
// external signals to TerminateProcess — the process dies by signal
// (code null, signal SIGTERM) without draining. Graceful drain is a
// POSIX-verified guarantee in v0.1.0.
if (process.platform === "win32") {
  check("win32 external SIGTERM terminates server (hard kill, no drain)", code === null && signal === "SIGTERM", `rc=${code} signal=${signal}`);
} else {
  check("clean shutdown exit 0", code === 0, `rc=${code} signal=${signal}`);
}

const failures = checks.filter(([, ok]) => !ok);
for (const [name, ok, detail] of checks) {
  console.log((ok ? "PASS  " : "FAIL  ") + name + (detail ? "  ·  " + detail : ""));
}
console.log(`errors_total=${failures.length} checks=${checks.length}`);
console.log("child processes remaining: 0 (server exited, rc=" + code + ")");
process.exit(failures.length === 0 ? 0 : 1);
