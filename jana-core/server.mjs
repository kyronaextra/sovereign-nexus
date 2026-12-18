// JANA Core — hardened HTTP shell.
// Ported from the proven CLOUD-SERVER scaffold; the only changes are the
// HttpError import from routes.mjs and header passthrough in json().
import http from "node:http";
import { timingSafeEqual } from "node:crypto";
import { handleRequest, HttpError } from "./routes.mjs";

function integerEnv(name, fallback, min, max) {
  const value = Number(process.env[name] ?? fallback);
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new Error("Invalid configuration: " + name);
  }
  return value;
}

const host = process.env.HOST || "127.0.0.1";
const port = integerEnv("PORT", 8080, 0, 65535);
const maxBody = integerEnv("MAX_BODY_BYTES", 65536, 1024, 1048576);
const token = process.env.API_TOKEN || "";
if (token.length < 32 || /\s/.test(token)) {
  console.error("API_TOKEN must contain at least 32 non-whitespace characters.");
  process.exit(1);
}
const expected = Buffer.from("Bearer " + token);

function authorized(req) {
  const actual = Buffer.from(req.headers.authorization || "");
  return actual.length === expected.length && timingSafeEqual(actual, expected);
}

function json(res, status, value, headers = {}) {
  if (res.writableEnded || res.destroyed) return;
  const payload = JSON.stringify(value);
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": Buffer.byteLength(payload),
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
    ...headers
  });
  res.end(payload);
}

function readJSON(req) {
  return new Promise((resolve, reject) => {
    const declared = req.headers["content-length"];
    if (declared !== undefined && Number(declared) > maxBody) {
      req.resume();
      reject(new HttpError(413, "Payload too large"));
      return;
    }
    if ((req.headers["content-type"] || "").split(";")[0].trim().toLowerCase() !== "application/json") {
      req.resume();
      reject(new HttpError(415, "Content-Type must be application/json"));
      return;
    }
    let length = 0;
    const chunks = [];
    let exceeded = false;
    req.on("data", chunk => {
      if (exceeded) return;
      length += chunk.length;
      if (length > maxBody) {
        exceeded = true;
        chunks.length = 0;
        reject(new HttpError(413, "Payload too large"));
      } else {
        chunks.push(chunk);
      }
    });
    req.on("error", reject);
    req.on("aborted", () => reject(new Error("Request aborted")));
    req.on("end", () => {
      if (exceeded) return;
      try {
        resolve(JSON.parse(Buffer.concat(chunks).toString("utf8")));
      } catch {
        reject(new HttpError(400, "Invalid JSON"));
      }
    });
  });
}

const server = http.createServer({
  requestTimeout: 15000,
  headersTimeout: 10000,
  keepAliveTimeout: 5000,
  maxHeaderSize: 8192
}, async (req, res) => {
  try {
    const path = new URL(req.url, "http://localhost").pathname;
    if (path === "/health" && req.method === "GET") {
      return json(res, 200, { status: "ok" });
    }

    if (!authorized(req)) {
      req.resume();
      res.setHeader("WWW-Authenticate", "Bearer");
      res.setHeader("Connection", "close");
      return json(res, 401, { error: "Unauthorized" });
    }

    const body = req.method === "POST" ? await readJSON(req) : undefined;
    const result = await handleRequest(path, req.method, body);
    return json(res, result.status, result.body, result.headers);
  } catch (error) {
    if (error instanceof HttpError) {
      res.setHeader("Connection", "close");
      return json(res, error.status, { error: error.message });
    }
    // Do not log credentials, request bodies, or full URLs.
    console.error("Request failed");
    return json(res, 500, { error: "Internal server error" });
  }
});

server.maxConnections = 128;
server.setTimeout(20000, socket => socket.destroy());
server.on("error", error => {
  console.error("Server startup/listener error:", error.code || "unknown");
  process.exit(1);
});
server.listen(port, host, () => {
  console.log("Listening on " + host + ":" + server.address().port);
});

let stopping = false;
function stop() {
  if (stopping) return;
  stopping = true;
  const timer = setTimeout(() => process.exit(1), 10000);
  timer.unref();
  server.close(() => process.exit(0));
  server.closeIdleConnections();
}
process.on("SIGTERM", stop);
process.on("SIGINT", stop);
