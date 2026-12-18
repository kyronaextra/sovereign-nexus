# jana-core

**JANA Core** — the engine shell of the JANA ecosystem: a hardened, local-first
HTTP service exposing **read-only** host inventory under versioned contracts.

Status: **developer preview v0.1.0**. Ported from the hardened CLOUD-SERVER
scaffold (7/7 tests passing at port time) and extended with a real inventory
route. Long-term, the build plan targets a Rust core with typed IPC; this Node
core is the proven shell and the contract source of truth that future layers
must honor. See `../jana-library/specs/naming-and-lineage.md`.

## Laws

1. **Read-only first.** No POST routes ship in v0.1.0; writes need explicit
   approval surfaces (JANA Authority) before they exist here.
2. **Real measurements only.** Unknown or unavailable values are explicit —
   `null` plus an entry in `unknown[]` with a reason. Never fabricated
   telemetry. `assertHonesty()` enforces it fail-closed.
3. **Versioned contracts.** Every response stamps `contract`. Producers
   validate before send; a self-violation is a 500, never a malformed
   response. See `contracts/README.md`.
4. **Keys never cross tiers.** This service holds no signing material and
   never executes arbitrary commands (inventory uses `node:os` only).
5. **Local by default.** Binds `127.0.0.1`, requires a 32+ character bearer
   token, and refuses to start without one.

## Routes

| Route | Auth | Contract |
|---|---|---|
| `GET /health` | public | `jana-core/health/v1` (implicit; `{status:"ok"}`) |
| `GET /api/status` | bearer | `jana-core/status/v1` |
| `GET /api/inventory` | bearer | `jana-core/inventory/v1` |

## Run, test, smoke

```bash
API_TOKEN=$(openssl rand -hex 24) npm start   # or set API_TOKEN in .env
npm test          # integration + unit; spawns a real server on an ephemeral port
npm run smoke     # end-to-end against real host data; cleans up to zero
```

Zero runtime dependencies. Node >= 20 (developed on Node 26).

Platform note (measured, not assumed): graceful drain on external `SIGTERM`
(exit 0 via `stop()`) is POSIX-verified. On Windows, Node maps external
signals to `TerminateProcess` — the process dies by signal without draining.
This is asserted per-platform in `scripts/smoke.mjs`.

## Repository layout

```
jana-core/
├── server.mjs        # hardened HTTP shell (ported CLOUD-SERVER)
├── routes.mjs        # read-only handlers, fail-closed contract checks
├── lib/
│   ├── inventory.mjs # node:os inventory + honesty verifier
│   └── validate.mjs  # documented-subset JSON-Schema validator
├── contracts/        # versioned response schemas + versioning law
├── test/             # integration (spawned server) + unit tests
├── scripts/smoke.mjs # real-data smoke run, cleanup to zero
└── SECURITY.md
```

## Lineage

- Shell: ported from the hardened CLOUD-SERVER scaffold — auth (timing-safe
  bearer), payload limits, no credential logging, graceful shutdown — with
  tests adapted to the new contract surface.
- Honesty verifier lineage: hash-chain-ledger laws (external honesty,
  versioned eras, verifier must report its own failures).
