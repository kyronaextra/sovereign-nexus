# JANA Core contracts

Every response body stamps its contract (`contract` field). Producers validate
before send and fail closed (HTTP 500) on self-violation — a malformed
response must never leave the process.

## Versioning law

1. **Era stamping** (lineage: hash-chain-ledger law L3). Every payload carries
   its format era in `contract`, e.g. `jana-core/inventory/v1`.
2. **Additive within a version.** New optional fields may appear under the
   same version. Consumers must ignore unknown properties (robustness
   principle).
3. **Breaking changes get a new version** (`/v2`), served alongside during a
   transition window. Never mutate the meaning of a v1 field.
4. **Unknown extensions are not errors** in this surface. (The x402 intent
   envelope is stricter — G1 rejects unknown fields there. Different trust
   surfaces, different rules.)

## Honesty law (inventory)

- Real measurements only. No fabricated telemetry, ever.
- Any value that cannot be measured is `null` **and** must appear in
  `unknown[]` with a `reason` (e.g. load average on win32).
- `assertHonesty()` (lib/inventory.mjs) verifies both directions:
  unlisted-null and over-reported-unknown are both violations.

## Validator subset

lib/validate.mjs supports only: `type` (string or array), `properties`,
`required`, `items`, `minimum` (numbers), `enum`. Other JSON-Schema keywords
are ignored by design — do not rely on unsupported keywords in these files.
