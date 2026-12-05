# herdrdev security and reuse review (Dec 5, 2026, read-only, static)
herdrdev is a third-party GitHub org ("open agent runtime", herdr.dev), not Kyleigh's. 5 public repos, none forks:
herdr (Rust, Apache-2.0, v0.9.5, 54k stars), herdr-app (Rust, Apache-2.0, v0.1.20), herdr-core (Rust, Apache-2.0, v0.1.23), herdr-layout-examples (JS, Apache-2.0), herdr-nix (Shell, MIT). Clones: /workspace/herdrdev-audit/.

## Secrets
Full-history gitleaks (redacted): no live secrets; all 18 hits were false positives.

## Findings
- HIGH 1: herdr-core/herdr-app are not a sandbox. The local socket or pipe and JS mods can run commands as the OS user (docs/security.md). Mitigation: run them under a separate OS user from keys and tokens, and install no third-party mods.
- HIGH 2: herdr-core stores Home CA/leaf private keys and scrollback in plaintext JSON (paths.rs write_secret; home/service/state.rs:658). The files are 0600 but unencrypted. Mitigation: never use it on a machine that holds vault keys.
- MED 3: herdr-app telemetry is on by default (telemetry.herdr.dev). Mitigation: turn it off before first use.
- MED 4: the update manifest is not independently signed, and the install docs use curl|sh. Mitigation: use brew or verify checksums yourself.
- MED 5: Home commit e7e842e shares private/tailnet addresses with enrolled peers. Mitigation: invite only trusted machines.
- MED 6: herdr pr-gate.yml uses pull_request_target plus a long-lived PAT. It doesn't check out PR code, but don't copy the pattern.
- MED 7: herdr-app deny.toml ignores RUSTSEC-2023-0071 (rsa prerelease) and RUSTSEC-2026-0192 (ttf-parser).
- LOW 8: private_dir doesn't tighten permissions on an existing directory (platform/unix.rs:173-177).
- LOW 9: Windows signing is optional.
- LOW 10: it's not a payments stack and meets none of the seven-layer standard.
- Good practices: actions pinned to SHAs, default contents: read, no write-all.

## Reuse (by benefit)
1. Run the herdr TUI as a local tool (brew) on the Alienware for Ollama/evie-lite and coding sessions. Don't vendor it. Keep it away from JANUS keys, or run it under a separate OS user.
2. Adopt the hygiene ideas in our own CI and gateway: pin Actions by SHA, default `permissions: contents: read`, cargo-deny / govulncheck in CI, loopback/Unix-socket defaults, 0700/0600 file creation, hashed invite tokens.
3. Use the herdr-app GUI only if she wants a window; it's lower priority.
4. Skip layout-examples and herdr-nix.
Skip entirely: merging any of it into Nexus, JANUS, the JANA checkout or the paper-trader. Their "hermes" asset is unrelated to IMPER/HERMES.

## Not checked
cargo-audit and govulncheck weren't installed. Private repos weren't visible. No repo code was executed.
