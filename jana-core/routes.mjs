// JANA Core route handlers — read-only surface only.
// Never execute arbitrary commands or trust data merely because it came from
// an authenticated client. v0.1.0 ships GET routes exclusively.
import { readFileSync } from "node:fs";
import { readInventory, assertHonesty } from "./lib/inventory.mjs";
import { validate } from "./lib/validate.mjs";

export class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

const pkg = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8"));
const SCHEMAS = {
  "jana-core/status/v1": JSON.parse(readFileSync(new URL("./contracts/status.v1.json", import.meta.url), "utf8")),
  "jana-core/inventory/v1": JSON.parse(readFileSync(new URL("./contracts/inventory.v1.json", import.meta.url), "utf8"))
};

function checkedResponse(contract, value) {
  const errors = validate(SCHEMAS[contract], value);
  if (errors.length > 0) {
    console.error(`Contract violation errors_total=${errors.length} sample=${JSON.stringify(errors.slice(0, 3))}`);
    throw new HttpError(500, "Contract violation");
  }
  return value;
}

function notAllowed() {
  return { status: 405, body: { error: "Method not allowed" }, headers: { Allow: "GET" } };
}

export async function handleRequest(path, method /*, body */) {
  if (path === "/api/status") {
    if (method !== "GET") return notAllowed();
    return {
      status: 200,
      body: checkedResponse("jana-core/status/v1", {
        contract: "jana-core/status/v1",
        service: "jana-core",
        version: pkg.version,
        status: "ready"
      })
    };
  }
  if (path === "/api/inventory") {
    if (method !== "GET") return notAllowed();
    const inventory = readInventory({ version: pkg.version });
    const honesty = assertHonesty(inventory);
    if (honesty.length > 0) {
      console.error(`Honesty violation errors_total=${honesty.length} sample=${JSON.stringify(honesty.slice(0, 3))}`);
      throw new HttpError(500, "Honesty violation");
    }
    return { status: 200, body: checkedResponse("jana-core/inventory/v1", inventory) };
  }
  return { status: 404, body: { error: "Not found" } };
}
