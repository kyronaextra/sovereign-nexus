# Design note (proposal, not implemented): load the JANUS signer key from a file, not an environment variable
Status: proposed from the 2026-12-03 baseline audit (finding M2). No code change yet.

## Problem
`janus-vault/src/settlement.rs` reads the signer key with `std::env::var(signer_key_env)`. Anything running as the same OS
user can read `/proc/<pid>/environ`, and child processes inherit the variable. On a shared box that is a wide audience.

## Proposal
1. New config field `signer_key_file = "/home/box/secrets/<name>.key"` (path only; never the key). Keep `signer_key_env`
   as a fallback for tests and for docker secrets.
2. At startup: open the file, `fstat` it, and refuse unless it is a regular file owned by the current user with mode
   `0400` or `0600` and no group/other bits (same spirit as `env_file_mode_ok` in `telegram_bot/config.py`). Read once,
   trim, parse into `PrivateKeySigner`, drop the buffer (use `zeroize` on the `String`/`Vec<u8>`), and never log the path
   contents. Error messages name the path and the reason only.
3. Never `export` the key in start scripts: `start-janus.sh` should pass `JANUS_SIGNER_KEY_FILE=<path>` instead of
   `JANUS_SIGNER_PRIVATE_KEY="$(tr ...)"`.
4. Compose / Render: mount the key as a Docker secret (`/run/secrets/janus_signer`) or a Render Secret File and point
   `signer_key_file` at it. Only the `janus` service gets it (already enforced by `scripts/check_compose_secrets.sh`).
5. Stronger isolation: run JANUS under its own OS user (key file owned by that user, 0400) so the bot, IMPER and other
   agents on the box cannot read it at all.

## Tests to add (Rust, tempdir)
- file with mode 0644 / group-readable -> refuse to start (fail closed), message has no key material;
- symlink or non-regular file -> refuse; empty file -> refuse; valid 0400 file -> signer address matches expected;
- `Debug`/error output never contains the key (extend `signer_errors_and_debug_never_contain_key`);
- when both file and env are set, the file wins and a warning is logged once.

## Not solved by this
Key in process memory while running, and a root user. For mainnet-sized value use a hardware/remote signer (KMS, HSM) and
make JANUS call it, with per-tx caps enforced on both sides.
