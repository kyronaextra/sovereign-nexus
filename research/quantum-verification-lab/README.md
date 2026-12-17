# JANA/JANUS quantum verification research lab

Three mathematical proofs supplied as screenshots are audited in AUDIT.md. This is a standalone classical computational experiment, not a quantum computer, production verifier, or repository patch.

## Run from project root
- Python: `python -m pip install -r python/requirements.txt`, then `python python/run.py`.
- Go (Go 1.20+): `cd go && go run .`.
- Rust (stable Cargo): `cd rust && cargo run --release`.

Python uses NumPy for spectra, matrix exponentials via eigendecomposition, and singular values. Exact CSS test vectors use integers and fractions. Go and Rust implement shared exact CSS identities plus the analytic star/regular graph and product witness cases; they do not implement arbitrary graph spectral decomposition or general quantum-state SVD.

## Files
- AUDIT.md: proof assessment, corrections, architecture implications, experiment specification.
- fixtures/css.csv: shared, exact, small-code conformance vectors; P,Q are homogeneous polynomial evaluations, not reduced fraction components.
- fixtures/continuous.csv: analytic graph magnitudes and witness values; graph bounds are valid inequalities; for product witness, the final field is the physical concurrence (zero), not a transition bound.
- python/run.py: full research runner and deterministic fault-model demonstration.
- rust/src/main.rs and rust/Cargo.toml: dependency-free bounded-integer and analytic runner.
- go/main.go and go/go.mod: dependency-free arbitrary-precision CSS and analytic runner.
- RESULTS.txt: observed Python execution output only.

## Verification scope
Python was executed successfully. The environment does not have the Rust/Cargo or Go programming-language toolchains (the executable named go is not a usable Go compiler). Their source is supplied but uncompiled and untested here. The continuous fixtures intentionally use floating-point tolerances: they are not suitable for financial consensus or authoritative ledger execution. Rust uses i128 for explicitly bounded fixture inputs; Go uses big.Int. NumPy linear algebra is numerical evidence, not a proof. The CSS enumerator implementations are exponential and only appropriate for small codes. No changes have been made to JANA, HERMES, or JANUS repositories.
