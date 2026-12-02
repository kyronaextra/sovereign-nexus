# Lumina: the glyph lexicon

Seal: ☿♊♋ (Kyleigh's code: Mercury, Gemini, Cancer). The seal is an owner/operator **marker only**. It is
not a secret, not a key and **not a credential**; no check, signature or permission anywhere reads it.

Lumina replaces the earlier placeholder "decree lifecycle state machine". The lexicon below is Kyleigh's;
every meaning that is not hers is marked **proposed** in the Source column and needs her approval.

Testnet only. Settlement stays off unless an operator turns it on. A glyph trace is a display and audit aid:
it is derived from facts JANUS already decided and it never gates, signs, sends or releases anything.

## Reading a trace

Every trace starts with `S` (Sovereignty: every tx starts with the will). It then walks the three anchors
(`S` JANA, `◇` IMPER/HERMES, `⊛` JANUS) joined by vectors (`↑` `↓` `↔`).

```
S ↑ ◇ ↔ ⊛ ↑          Perfect Trade
                     Will, Confirmed, Ghost-Routed, Symmetry Verified, Vault Locked, Settled
S ↑ ◇ ↓↔ ×           Lying Gateway
                     symmetry broken, terminated before any money moves
S ↑ ◇ ↓↔ × ❽ ⚠☠      the same, and the failure was an attack: ❽ detected, ⚠☠ defense deployed
```

Kyleigh writes the same paths with arrows: `S →↑→ ◇ →↔→ ⊛ →↑` and `S →↑→ ◇ →↓↔→ ×`. JANUS emits the compact
form (spaces, no arrows) on the wire and in reports; the arrow form is in the `check` output as
`glyph_trace_long`. Both parse back to the same glyphs. Adjacent vectors form one compound (`↓↔`: symmetry
failed). `☓` is accepted for `×`, and `✦` / `✧` for `★` / `☆`; they are never emitted.

## The lexicon

| Glyph | Name | Category | Meaning | Source |
|---|---|---|---|---|
| ↑ | Ascent | Vector | valid, funds present, intent clear | Kyleigh |
| ↓ | Descent | Vector | invalid / rejection | Kyleigh |
| ↔ | Symmetry | Vector | gateway claim matches chain: the Seal of Truth; nothing moves without it | Kyleigh |
| S | Sovereignty | Anchor | JANA, the will; every tx starts with S | Kyleigh |
| ◇ | Ghost | Anchor | IMPER / HERMES: routing, privacy | Kyleigh |
| ⊛ | Vault | Anchor | JANUS: law and finality | Kyleigh |
| × | Terminated | Void | terminated; nothing moves after this (Kyleigh also writes ☓) | Kyleigh |
| ∅ | Not sent | Void | absence: verified or reserved, but no transaction went out | proposed |
| ⊘ | Expired | Void | absence: the decree's window passed | proposed |
| ☆ | Star, unfilled | Star | a boolean check is false (alias ✧) | Kyleigh |
| ★ | Star, filled | Star | a boolean check is true (alias ✦) | Kyleigh |
| ❽ | Attack | Signal | an attack was detected | Kyleigh |
| ♲ | Return | Signal | return path: the spend is released back, nothing moved | Kyleigh |
| ⚠☠ | Warning, defense deploying | Signal | a defense engaged against a detected attack | Kyleigh |
| ☿♊♋ | Owner seal | Signal | Kyleigh's code (Mercury, Gemini, Cancer): owner/operator marker. NOT a credential | Kyleigh |
| ⚬ | Partial | Intent | partial: some parts settled, others not | Kyleigh symbol, proposed assignment |
| ⚭ | Joined | Intent | joined, good intent: the claim and the chain agree | Kyleigh symbol, proposed assignment |
| ⚮ | Separated | Intent | separated / not symmetric, but no hostility shown | Kyleigh symbol, proposed assignment |
| ⚯ | Bad intent | Intent | bad intent: the failure is an attack | Kyleigh symbol, proposed assignment |
| ⟳ | Re-broadcast | Event | the stored, already-signed tx was re-broadcast (never re-signed) | proposed |
| ⛁ | Ledger | Event | recorded in the durable ledger, waiting for confirmation depth | proposed |
| ☾ | Reorg window | Event | a confirmed part was re-checked inside the reorg window and went back to waiting | proposed |
| ₿ | Token | Event | token allowlist check (drawn in front of its star) | proposed |
| ⚠ | Warning | Signal | warning alone: needs the operator's eyes, no attack shown | proposed |

Notes:

- **Kyleigh** rows are hers, word for word. The marker `☿♊♋` is her personal code; `⚠☠` is one glyph.
- **⚬ ⚭ ⚮ ⚯**: Kyleigh sent these four with the meanings "partial, separate, not symmetric, bad intent / good
  intent". Build Bot proposed the one-to-one assignment above (partial, joined/good, separated/not
  symmetric, bad intent). If she meant a different pairing, change it in `LEXICON` and this table together.
- **The Void** is a category Kyleigh did not send. `×` is hers; `∅` (not sent) and `⊘` (expired) are Build Bot's
  proposal for the terminal and absence states.
- **Stars** are the boolean checks. `check` prints one star per symmetry check in order, `★` passed and `☆`
  failed, with the token allowlist star drawn as `₿★` / `₿☆` (`glyph_stars`). The default allowlist is Circle USDC, x402JANA, and official WETH on Arbitrum Sepolia; a passed allowlist check on any of them draws `₿★`.
- **Not used on purpose**: the hammer-and-sickle glyph (political), and the rest of her palette that no real Nexus behaviour needs yet
  (`☯ ☽ ✰ ♡ ▶ ◀ ♚ ♛ ⛂ ⛃ ⛀ ♦ ♢ ♠ ♤` and the arrows). Candidates for later: `☯` quorum agreement, `☽` reorg window
  closed. A glyph that no code emits is not given a meaning.

## How each glyph is used by JANUS

| Where | Trace |
|---|---|
| Decree registered | `S ↑` |
| Decree refused (invalid) | `S ↓ ×` |
| Decree expired | `S ↓ ⊘` |
| Decree replaced with different content, or a proposal for a decree JANA never registered | `S ↓ × ❽ ⚠☠` |
| Proposal fails the Mush parser | `S ↑ ◇ ↓ ×` (`❽ ⚠☠` added for unknown field, non-canonical, unknown enum, too large) |
| Symmetry fails (offline or on-chain), no lie shown | `S ↑ ◇ ↓↔ ×` |
| Symmetry fails and a failed check is a lie (below) | `S ↑ ◇ ↓↔ × ❽ ⚠☠` |
| Verified, settlement off or no tx sent | `S ↑ ◇ ↔ ⊛ ∅` |
| Verified, tx submitted, waiting for depth | `S ↑ ◇ ↔ ⊛ ⛁` |
| Confirmed at depth | `S ↑ ◇ ↔ ⊛ ↑` (Perfect Trade) |
| Some parts confirmed, others not | `S ↑ ◇ ↔ ⊛ ⚬` |
| Mined and reverted (nothing moved) | `S ↑ ◇ ↔ ⊛ ↓ ♲` |
| Verified, then the vault could not finish (ledger down, state drifted) | `S ↑ ◇ ↔ ⊛ ↓ ×` |
| Reconciler re-broadcast the stored signed tx (log line) | `S ↑ ◇ ↔ ⊛ ⟳` |
| Reconciler: a confirmed part fell out in the reorg window (log line) | `S ↑ ◇ ↔ ⊛ ☾ ⛁` |
| Reconciler: provably dropped, spend released (log line) | `S ↑ ◇ ↔ ⊛ ↓ ♲` |
| `ledger-report` open part: reserved / submitted / needs an operator | `S ↑ ◇ ↔ ⊛ ∅` / `S ↑ ◇ ↔ ⊛ ⛁` / `... ⚠` |

The intent glyph appears as `glyph_intent` in the `check` output: `⚭` the claim and the chain agree, `⚯` the
failure is an attack, `⚮` not symmetric but nothing hostile shown (a limit, an outage, a deadline), `⚬` partial.

### What counts as an attack (❽ ⚠☠)

An attack is a claim that contradicts the decree, the chain or the parser's rules, or a hostile input.
Limits, outages and the operator's own configuration are failures, not attacks. Every rejection reason is
classified in `lumina::classify` (it is an exhaustive `match`, so a new reason cannot be added without
deciding). If any failed symmetry check is an attack, the whole trace carries the marker.

- Attack: parse unknown field / non-canonical / unknown enum / too large (Mush injection); decree not
  registered or replaced; amount over the decree's max price; merchant invalid, denylisted, mismatched or a
  contract; chain or token mismatch; nonce replay; part-split lie; on-chain chain-id mismatch; ghost balance;
  reported chain or nonce mismatch.
- Not an attack: malformed / bad version / bad length / missing field; decree expired; amount zero; chain or
  token not allowed (JANUS config); deadline; per-tx and daily limits; part, proof or payer invalid; RPC
  unavailable; token has no code or wrong decimals; insufficient token or gas; balance read failed; ledger
  unavailable; state changed at settlement.

## Where the trace shows up

- `Receipt.glyph_trace` (nexus.proto field 12): the compact trace of every receipt JANUS returns.
- `janus-vault check` output: `glyph_trace` (per decree and per receipt), `glyph_trace_long`, `glyph_stars`,
  `glyph_intent`, `register.glyph_trace`, and `seal`.
- `janus-vault ledger-report`: `glyph_trace` on every open part, and `seal`.
- IMPER (Go) and JANA (Python) only pass the trace through: `Receipt.glyph_trace` is JANUS's trace of the last part
  reached, and `jana submit`'s summary shows it as `glyph_trace`. Neither computes glyphs.
- Reconciler log lines carry a `glyph` field.
- `test-suite/symmetry-tests`: every case in the lying-gateway suite asserts its trace; the report tables show it.

`shared-proto/lumina.proto` holds the `Glyph` enum and the structured `GlyphTrace` message; the symbol,
meaning and source of each glyph are in `janus-vault/src/lumina.rs` (`LEXICON`). A test checks that this file's
table and `LEXICON` match row for row.
