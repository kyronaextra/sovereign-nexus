# Security Policy — jana-core

## Supported versions

| Version | Status |
|---|---|
| 0.1.x | Developer preview — security fixes land in patch releases |

## Reporting a vulnerability

Preferred: open a **private GitHub security advisory** on this repository.
Do not open public issues for suspected vulnerabilities.

Include: affected version, reproduction steps, and impact assessment.
You will receive an acknowledgment; coordinated disclosure applies, with
credit unless you prefer otherwise.

## Scope

**In scope**
- The HTTP surface (`server.mjs`, `routes.mjs`, `lib/`): authentication,
  payload limits, contract enforcement, information disclosure via `/api/*`.
- The inventory handler's data sources (`node:os`) and output.

**Out of scope**
- Host OS hardening and network perimeter configuration.
- Docker base-image CVEs beyond timely rebuilds.
- Client-side tooling consuming the API.

## Design guarantees (test-backed)

- Refuses to start without a 32+ character, whitespace-free bearer token.
- Timing-safe token comparison.
- Body-size and content-type limits on POST; no POST routes exist in v0.1.0
  (GET-only surface, `405` otherwise).
- Binds `127.0.0.1` by default; no telemetry; no credential or body logging.
- **No arbitrary command execution**: inventory reads come from `node:os`
  only; nothing shells out.
- Fail-closed contract enforcement: a response that violates its declared
  contract or the honesty law is never sent (HTTP 500 instead).

## Boundary law

Keys never cross tiers (see RULESET in the sovereign-nexus lineage). This
service holds no signing material, makes no financial decisions, and performs
no settlement. Financial authority lives in JANA Authority, not here.
