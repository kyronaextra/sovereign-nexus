// Read-only host inventory from node:os — no external commands, no network.
// Honesty law: every unmeasured value is null AND listed in unknown[] with a
// reason. assertHonesty() is the verifier; the route refuses to send a
// response that fails it (fail-closed 500).
import os from "node:os";

const DEFAULT_REASON = "not measured on this host";
const REASON_OVERRIDES = {
  "cpu.speed_mhz": "cpu clock rate not reported by the platform via node:os"
};

function collectUnknownEntries(node) {
  const entries = [];
  (function scan(value, path, parent) {
    if (value === null || value === undefined) {
      entries.push({
        path,
        reason: (parent && parent.reason) || REASON_OVERRIDES[path] || DEFAULT_REASON
      });
      return;
    }
    if (Array.isArray(value)) {
      value.forEach((item, i) => scan(item, `${path}[${i}]`, value));
      return;
    }
    if (typeof value === "object") {
      for (const [key, child] of Object.entries(value)) {
        scan(child, path ? `${path}.${key}` : key, value);
      }
    }
  })(node, "", null);
  return entries;
}

export function assertHonesty(inventory) {
  const errors = [];
  const unmeasured = new Set(collectUnknownEntries(inventory).map(e => e.path));
  const declared = new Set((inventory.unknown ?? []).map(e => e && e.path).filter(Boolean));
  for (const path of unmeasured) {
    if (!declared.has(path)) errors.push(`unlisted unmeasured value: ${path}`);
  }
  for (const path of declared) {
    if (!unmeasured.has(path)) errors.push(`unknown entry without unmeasured value: ${path}`);
  }
  return errors;
}

function loadAverage() {
  if (process.platform === "win32") {
    return { value: null, measured: false, reason: "load average is not reported on win32" };
  }
  return { value: os.loadavg(), measured: true };
}

function aggregateCpuTimes(cpus) {
  const totals = { user: 0, nice: 0, sys: 0, idle: 0, irq: 0 };
  for (const cpu of cpus) {
    for (const key of Object.keys(totals)) {
      totals[key] += Number(cpu.times?.[key]) || 0;
    }
  }
  return { user: Math.round(totals.user), nice: Math.round(totals.nice), sys: Math.round(totals.sys), idle: Math.round(totals.idle), irq: Math.round(totals.irq) };
}

export function readInventory({ version }) {
  const cpus = os.cpus();
  const first = cpus[0] ?? null;
  const speed = first && Number.isFinite(first.speed) && first.speed > 0 ? Math.round(first.speed) : null;

  const inventory = {
    contract: "jana-core/inventory/v1",
    generated_at: new Date().toISOString(),
    service_version: version,
    host: {
      hostname: os.hostname(),
      platform: os.platform(),
      arch: os.arch(),
      release: os.release(),
      uptime_seconds: Math.floor(os.uptime())
    },
    cpu: {
      logical_count: cpus.length > 0 ? cpus.length : null,
      model: first ? first.model.trim() : null,
      speed_mhz: speed,
      times_totals_ms: aggregateCpuTimes(cpus)
    },
    memory: {
      total_bytes: os.totalmem(),
      available_bytes: os.freemem(),
      available_semantics: process.platform === "win32"
        ? "available physical memory (os.freemem on win32)"
        : "available memory as reported by the platform (os.freemem)"
    },
    load_average: loadAverage(),
    node_runtime: {
      version: process.version,
      source: "node:os + process (no external commands)"
    }
  };
  inventory.unknown = collectUnknownEntries(inventory);
  return inventory;
}
