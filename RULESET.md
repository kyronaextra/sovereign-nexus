# 🏛️ SOVEREIGN NEXUS RULESET — v0.5

> The law above the code. Every file in this repository obeys this document.
> When code and ruleset disagree, **the ruleset wins** and the code is fixed.
> Amending a rule = one entry in `docs/DECISIONS.md`, never a silent edit.

## I. THE THREE TIERS (language law)

| Tier | Language | Role | Never allowed |
|---|---|---|---|
| **The Law** | Rust (`janus-vault/`) | verify everything independently, strict parsing | trusting the broker, optional fields on guarded data |
| **The Command** | Go (`imper-command/`) | negotiate, broker, network, host services | holding keys, deciding settlements |
| **The Will** | Python (`jana-brain/`, `kyx/`, `splc/`, `toolkit/`) | intent, wallet UX, policy, tooling | holding secrets beyond user keystores |

**Boundary law:** keys never cross tiers. Signing happens in exactly one place —
the user's own wallet (KyX → hardware). Rust verifies bytes. Go brokers bytes.
Python presents bytes. No layer asks another for a secret.

## II. SECRETS LAW

1. Keys live only in: user keystores (encrypted, `0600`) or `.sec/` (git-ignored).
2. **Never** in: git history, chat transcripts, env-committed files, logs, screenshots.
3. `.gitignore` must always exclude `*.key`, `.env`, `*.pem`, `deployer.*`.
4. Every key material must have **one off-PC encrypted backup** (Rule X).
5. A raw key file is a temporary state, not a residence — migrate to encrypted storage.

## III. DEPLOYMENT GATES

1. Settlement (broadcast of a real payment) is **OFF** until the triple gate:
   explicit user GO + code audit checklist green + custody decision (hardware).
2. Every deployed artifact is verified by reproducible build
   (`toolkit/verify-deployed.py`) before being trusted.
3. No deployment without its test tier green (see Matrix in docs/SPL-SPEC.md).
4. Destructive operations (broadcast, key deletion, whitelist mode flip)
   require **two-hands confirmation**: UI preview + explicit y/N, twice.

## IV. PROTOCOL LAW (SPL)

1. All cross-tier messages are authored in **SPL** (`sovereign.spl`) and
   compiled by `splc` → protobuf + canonical-JSON rules. Hand-edited generated
   files are forbidden (generated files carry provenance stamps).
2. **Canonical rule:** signed JSON is always splc-canonical (sorted keys,
   lowercase hex, no whitespace). Different implementations must produce
   byte-identical canonical forms.
3. **Strict parse rule:** unknown/duplicate/out-of-order fields are rejected at
   every tier boundary (JANUS law inherited from the legacy ledger).
4. **Event rule:** every balance movement or state change emits an event.
   No silent state. (The v1 lesson, made structural.)
5. **Field freeze rule:** schema changes that alter wire semantics bump the
   message version; splc diffs warn on incompatible edits before they ship.

## V. STRUCTURE LAW (where things live)

```text
sovereign-nexus/
├── RULESET.md            ← THIS document
├── docs/                 ← SPEC.md, ZK-ROADMAP.md, DECISIONS.md, SPL-SPEC.md
├── sovereign.spl         ← root schema, single entry point (v0.5)
├── splc/                 ← the compiler (python, stdlib only)
├── imper-command/        ← Go tier (x402d, zreg, negotiator, engine)
├── janus-vault/          ← Rust tier (vault, later zk guests)
├── jana-brain/           ← Python tier (telegram bot, intent)
├── kyx/                  ← the wallet (web UI, v3 keystores)
├── toolkit/              ← verify-deployed, deploy scripts, box-kit
└── shared-proto/         ← generated protobuf (output only — never hand-edit)
```

- Binaries are build outputs, never committed by hand: `bin-build/`, `box-kit/bin/` are artifacts.
- Tests live next to what they test. Deployment kits live in `toolkit/`.
- One Makefile: `make build` `make test` `make verify` `make kit`.

## VI. PRIVACY LAW

1. The privacy directive is protocol: tiers refuse identity asks
   (name/email/phone/kyc/private_key) at the wire boundary, echoing the line:
   *"I do not provide identity; I provide payment proofs."*
2. `sealed` SPL fields never traverse tiers unencrypted.
3. Analytics/telemetry default OFF. Contribute-conversation default OFF.

## VII. ANTI-FREEZE LAW (the ladder)

1. keys → user wallet; 2. settlement → L1 mainnet (no sequencer veto);
3. facilitator-optional payments (payer can broadcast themselves);
4. self-hosted broker; 5. discovery via signed listings (no gatekeeper);
6. verification independent of broker; 7. comms redundancy.
Every new feature must state which ladder rung it strengthens or weakens.

## VIII. AMENDMENTS

Amendments append to `docs/DECISIONS.md`: date, rule, reason, author.
Rules are removed only by supersession, never silently.
