# Quantum-inspired verification of delegated financial authority

**Research proposal / RFC — 17 December 2026**

> Verification before payment. The ability to request expenditure must not confer the authority to execute it.

**Status:** This document preserves mathematical context supplied by the project owner, an AI-assisted audit, the resulting classical computational experiments, and a proposed engineering translation. Nothing here establishes a quantum-security guarantee or changes the existing settlement boundary.

## 1. Research context supplied by the project owner

The owner supplied three screenshots of mathematical problem-and-solution writeups and requested (1) a rigorous audit, (2) computational experiments in Python, Rust and Go, and (3) a research connection to JANA/JANUS and other projects. The following is a restatement of the mathematical content; the original image authorship and publication status were not established. No ownership or originality is claimed for those supplied problems, and the screenshots themselves are not reproduced here.

### Problem A: CSS quantum error correction via rational maps

Let $C$ be an $[[n,1,d]]$ CSS quantum code with phase-$+1$ X/Z stabilizer groups $\langle S_X\rangle,\langle S_Z\rangle$ and all-qubit logical operators $X^{\otimes n},Z^{\otimes n}$. For a Pauli subset $A$, define the Hamming weight enumerator

$$
W_A(x,y)=\sum_{g\in A}x^{n-w(g)}y^{w(g)}.
$$

The meromorphic decoder on the Riemann sphere is

$$
f(z)=\frac{W_{\langle S_X\rangle}(z,1)}{W_{\langle S_X\rangle}(1,z)}.
$$

The supplied problem asks to prove that $0,\infty,1,-1$ are fixed points and coherent perturbations about each are suppressed as $O(\varepsilon^d)$, equivalently that the local-coordinate derivative vanishes to order at least $d-1$.

**Audit and interpretation:** The argument is sound for the stated code and perturbation model. Let $C_X,C_Z\subseteq\mathbb F_2^n$ denote support spaces. Then $n$ is odd, $\dim C_X+\dim C_Z=n-1$, and

$$
C_Z^\perp=C_X\sqcup(\mathbf1+C_X),\qquad
C_X^\perp=C_Z\sqcup(\mathbf1+C_Z).
$$

The stabilizer words have even weight; the all-ones cosets are odd. If $d_X,d_Z$ are the minimum coset weights and $A_{d_X},B_{d_Z}$ count the minimum-weight words, then $d=\min(d_X,d_Z)$. At zero,

$$
f(\varepsilon)=A_{d_X}\varepsilon^{d_X}+O(\varepsilon^{d_X+2}).
$$

Reciprocity $f(1/z)=1/f(z)$ handles infinity in inverse coordinates. Write $P(z)=W_{C_X}(z,1)$, $Q(z)=W_{C_X}(1,z)$. The binary MacWilliams transform yields

$$
|C_Z|(P(z)-Q(z))=W_{\mathbf1+C_Z}(z+1,z-1).
$$

Since $|C_X||C_Z|=2^{n-1}$, the leading local term at $1$ is $B_{d_Z}2^{1-d_Z}\varepsilon^{d_Z}$; oddness gives the matching expansion at $-1$. This is error suppression for the specified coherent map, not arbitrary physical noise or a proof of payment-system robustness. For distance one, strict local contraction is not guaranteed.

The motivating idea for JANA is redundancy of independently checked constraints, not deployment of a quantum decoder.

### Problem B: exact saturation of a quantum-walk transition bound

For a simple graph $X$ on $n$ vertices, adjacency $A$, complement $X^c$, and walk $U_X(t)=e^{itA}$, let $P$ project onto the main subspace. The supplied problem asks to characterize all $X,u,v,t$ for which

$$
\left|U_{X^c}(t)_{uv}-e^{-it}U_X(-t)_{uv}\right|
=2\sqrt{P_{uu}P_{vv}}.
$$

**Audit and interpretation:** The main subspace must be defined as the cyclic space

$$
\mathcal M=\operatorname{span}\{\mathbf1,A\mathbf1,\dots,A^{n-1}\mathbf1\}
=\operatorname{span}\{E_\lambda\mathbf1:E_\lambda\mathbf1\ne0\}.
$$

The screenshot's literal span of all eigenvectors nonorthogonal to $\mathbf1$ can be too large for repeated eigenvalues. An empty graph illustrates the distinction. On $\mathcal M^\perp$, $A(X^c)=J-I-A$ reduces to $-I-A$. Therefore the walk difference is supported on $\mathcal M$. Unit-vector phase alignment gives equality iff there is a real $\theta$ such that, with $\widehat p_w=Pe_w/\|Pe_w\|$,

$$
U_{X^c}(t)\widehat p_v=e^{i\theta}\widehat p_u,
\qquad e^{-it}U_X(-t)\widehat p_v=-e^{i\theta}\widehat p_u.
$$

The subsequent classification uses scaled main strong cospectrality for both matrices, signed combined spectral support $T=S_X(u)\cup\{-1-\lambda:\lambda\in S_{X^c}(u)\}$, and the phase conditions $e^{it(\alpha-\beta)}=s(\alpha)s(\beta)$. With a consistent sign assignment and two nonempty sign classes, the support is integral or lies in a common quadratic field; differences take the form $c_{\alpha\beta}\sqrt\Delta$ with integer $c_{\alpha\beta}$. The cross-sign differences must share a 2-adic valuation, with within-sign differences having strictly greater valuation. Setting $g=\gcd\{|c_{\alpha\beta}|\}$ yields the equality times $(2r+1)\pi/(g\sqrt\Delta)$ under those hypotheses. Use $v_2(0)=\infty$. Numerical experiments cannot certify the complete algebraic classification.

For the corrected definition the phase-alignment argument is sound. The example $K_{1,4}$ attains the leaf bound $1/2$ at $\pi/2$, and the center bound $2$ at $\pi$. In the disjoint union $K_5\cup K_8\cup K_{12}$, equality at $\pi$ holds within $K_5$ but not within either other clique; the original illustration did not specify vertices.

The motivating idea for JANA is a dependency graph and collective/common-mode failures, not a quantum walk for authorization.

### Problem C: order of entanglement bounds from conical 2-designs

Let $E=\{E_k\}$ be positive operators on $\mathbb C^d$, $d\ge2$, and satisfy

$$
\sum_k E_k\otimes E_k=\alpha_E I+\beta_E F,
\qquad \alpha_E\ge\beta_E>0,
$$

where $F$ is the swap operator. For a bipartite state $\rho$, the correlation matrix has entries $\mathcal P_E(\rho)_{kl}=\operatorname{tr}[\rho(E_k\otimes E_l)]$. The supplied problem asks whether the concurrence lower-bound functions

$$
B_E(\rho)=\frac1{\beta_E}\sqrt{\frac{2}{d(d-1)}}
(\|\mathcal P_E(\rho)\|_1-\alpha_E-\beta_E)
$$

are totally ordered pointwise and whether a maximum exists.

**Audit and interpretation:** The frame/polar factorization reduces comparison to one scalar $\kappa=\alpha_E/\beta_E$. With $|\psi\rangle=d^{-1/2}\sum_i|ii\rangle$, define

$$
D(\kappa)=I+(\sqrt{1+d\kappa}-1)|\psi\rangle\langle\psi|.
$$

Using realignment $R(\rho)$, the reduced function is

$$
f_\rho(\kappa)=\|D(\kappa)R(\rho)FD(\kappa)\|_1-\kappa-1.
$$

The trace-norm inequality $\|HYH\|_1\ge\|Y\|_1+\operatorname{Re}\operatorname{tr}[(H^2-I)Y]$ for Hermitian $H\ge I$ establishes monotonicity. The product-state witness $\rho_0=|0\rangle\langle0|\otimes I_d/d$ gives $f_{\rho_0}(\kappa)=\sqrt{(\kappa+1)(\kappa+1/d)}-\kappa-1$, strictly increasing at finite $\kappa$. This proves a total order on the raw bound functions. A literal set may already contain $I_d$, so append a distinct $cI_d$, $c>0$, instead; this increases $\alpha$ by $c^2$, leaves $\beta$ fixed, and proves no maximum. Strictness for clipped nonnegative bounds is not established by this negative-valued product-state witness. The state itself does not acquire entanglement.

Related mathematical background: Graydon & Appleby, *Entanglement and Designs*, J. Phys. A 49 (2016) 33LT02, [DOI](https://doi.org/10.1088/1751-8113/49/33/33LT02).

The motivating idea for JANA is monotonic accumulation of eligible evidence under a fixed context, not the physical concurrence bound.

## 2. Computational results and reproducibility

The standalone [research lab](../research/quantum-verification-lab/README.md) contains Python, Rust and Go with common exact CSS fixtures and analytic continuous fixtures. The [detailed audit](../research/quantum-verification-lab/AUDIT.md) preserves the longer derivation and engineering interpretation. The [observed execution output](../research/quantum-verification-lab/RESULTS.txt) is from the Python runner, not the production engine.

Python verified exact MacWilliams identities, asymmetric codes, numerical walk projectors and bounds, direct and factored trace norms for 26 states over five parameters, and local error slopes. For the seven-qubit Steane decoder $f(z)=(z^7+7z^3)/(1+7z^4)$, orders were 3.000000 (zero), 3.000000 (infinity), 2.994153 (+1), and 3.005879 (-1) at the sampled finite perturbations. Expected order: three. The Bell-state bound was one; the raw product-state witness rose toward -1/4. These checks corroborate examples, not general proofs.

Rust and Go source implement shared integer/analytic fixtures; neither had an available programming-language compiler in the original execution environment. Their source is not a claim of passing tests. Continuous values have explicit tolerances and must not enter consensus decisions.

## 3. Mapping the research onto this repository

Repository baseline: [main at bc177e1e](https://github.com/kyronaextra/sovereign-nexus/commit/bc177e1e9374b80906cf4fd457c4e66e0e248836). Consult the existing [implementation guide](IMPLEMENTATION_GUIDE.md), [protocol spec](SPEC.md), and [nexus.proto](../shared-proto/nexus.proto). Based on those sources, the current project is an experimental three-tier system; settlement is off by default. Documented gaps include registration authentication, durable ledger state, and optional reported chain state. The current protocol uses integer USDC base units, strict parsing, typed rejection reasons and the private construction of a VerifiedDecree before settlement. Do not bypass these boundaries.

### A. Fault suppression: independent evidence, not an invented quantum guarantee

For three *independent* identical validator false-accept probabilities $p$, an all-three rule has false-accept probability $p^3$; a two-of-three rule has $3p^2(1-p)+p^3$. A shared event causing all three to falsely accept with probability $q$ produces $q+(1-q)p^3$ under the simple conditional independence model. At $p=.01,q=.001$, the outputs are 0.000001, 0.000298 and 0.001000999 respectively. These hypothetical probabilities are model inputs, not measured security guarantees; they do not select a quorum and cannot model all malicious adaptive behavior. Unanimity also increases denial-of-service risk.

JANA/HERMES/JANUS are not three interchangeable independent validators: they have different roles, privileges, and failure modes. Explicitly model observations, independent roots of trust, and mandatory predicates. Never authorize on a statistical probability.

### B. Dependency graph: map actual rather than presumed independence

Build an offline directed graph whose vertices include services, evidence producers, RPC providers, administrative keys, hosts, software versions, databases, identity roots, and external APIs. An edge means a defined trust/dependency relation; record ownership, provenance, failure-domain identifiers and graph version. Inspect common ancestors, cut sets, correlated failures, and shared control planes. An optional spectral diagnostic can expose collective modes but is not a proof of security. Use synthetic or redacted data in research; never disclose keys, private endpoints or operator credentials.

### C. Monotonic evidence with explicit exceptions

Fix the canonical decree bytes/hash, proposal, policy version, chain snapshot, finality policy, and trust root. Let eligible evidence bundles be ordered by inclusion of authenticated, nonconflicting facts within that context. Define eligibility as a conjunction of mandatory predicates (and explicit policy thresholds where appropriate). Adding valid eligible evidence cannot revoke a passed gate *in this restricted model*. Revocation, conflicts, chain reorganization, expiry, policy changes and invalidation are outside the monotone domain; they must stop or quarantine the gate. No scalar confidence score overrides a failed mandatory predicate.

### D. Proposed flow

```mermaid
flowchart TD
    J["JANA: intent and bounded decree"] -->|"Authenticated registration"| V["JANUS: strict parser and verification"]
    J --> H["HERMES: negotiation"]
    H -->|"Proposal + reported state"| V
    R["Independent chain observations"] --> V
    P["Versioned policy + provenance constraints"] --> V
    V --> G{"Deterministic mandatory predicates"}
    G -->|"Missing, invalid, stale or conflicting"| X["Typed rejection or quarantine"]
    G -->|"Pass"| L["Storage-native atomic authorization and reservation"]
    L --> T["Typed verified capability / result"]
    T --> S["Existing settlement boundary (disabled by default)"]
    A["Offline Python / Rust / Go research"] -.-> P
```

The diagram is a target architecture. The offline lab must never import a signer, send transactions, set settlement flags, claim authoritative ledger rights, or inject a research score into the gate. Research can suggest policy for human-reviewed versioning, not automatically modify it.

## 4. Staged implementation plan (proposed changes, not implemented by this RFC)

**Phase 0 — research isolation and conformance**

- Keep experiments in `research/quantum-verification-lab/`; no imports into `jana-brain/`, `imper-command/` or `janus-vault/`.
- Run Python, Go and Rust fixture runners in a separate nondeploying CI job with pinned tool/runtime and dependency versions; report commit SHA, fixture hash, runtime and dependency versions. Capture dataset and estimator versions for any later research outputs. Fail research CI on mismatched fixture values; do not unlock settlement based on research CI.
- Add an independently reviewed exact algebraic/spectral test path if general classification is studied. Current eigendecomposition is numerical only.

**Phase 1 — deterministic contracts before mutation**

- Review `shared-proto/nexus.proto`, canonical parsing in `janus-vault/src/parser.rs` and generated language bindings. Propose a versioned evidence envelope and rejection codes through normal schema migration and compatibility review; strict old codecs must reject unknown versions rather than silently ignoring evidence.
- Bind authentication to canonical raw bytes via a domain-separated digest/signature or reviewed authenticated channel plus identity; include replay context, expiry and authorized key identity. Do not rely on protobuf deterministic serialization alone as a universally canonical cross-language security encoding. Define exact field order/encoding and golden bytes/digests in fixtures matching strict parser rules.
- Specify schema_version, policy_version, decree/proposal digests, actor/key IDs, proposal nonce, chain ID, asset and payer identities, observed block hash/height, finality policy, timestamp/expiry semantics, source/failure-domain ID, authentication method, observation digest and typed validation result. Distinguish evidence, policy, and mutable status.
- Every financial quantity uses unsigned integer smallest units with a declared decimal scale, overflow limits and exact rounding/rejection rules; reject precision loss at ingress. USDC on current testnet uses 6 decimal places (0.10 -> 100000); do not silently generalize to other assets. Use versioned fixed-point contracts for any new numeric quantities.
- Cross-language fixtures must include malformed encodings, boundaries, duplicate fields, mismatched versions/units, digest/domain confusion and explicit expected outcomes.

**Phase 2 — secure registration and chain-state evidence**

- Review JANA's registration path and JANUS gRPC service (`janus-vault/src/grpc.rs`); authenticate and authorize the registering identity using reviewed mTLS and/or signed capability design. Transport protection alone does not define user spending consent.
- In HERMES (`imper-command/`), collect a specified chain observation and provenance; return/transport evidence rather than asserting final authority. For the new version require reported chain state on every proposal.
- In JANUS (`janus-vault/src/chain.rs`, `symmetry.rs`), obtain its independent, fresh observation, bind both observations to a comparable snapshot, validate configured source and chain policy, reject mismatch/staleness/unavailability. Distinct endpoints can share infrastructure; do not claim independence without evidence. Preserve typed failures and no skip option.
- Exact mandatory gate runs inside Rust verification; the negotiator and advisory Python research cannot construct or override a VerifiedDecree.

**Phase 3 — native durable ledger and idempotent authorization**

- Review `janus-vault/src/ledger.rs` and `settlement.rs`; replace process-local accounting with a reviewed SQLite native transaction path (or another explicitly selected storage-native engine). Keep canonical migrations outside adapters. Browser/WASM schemas may differ but shared vocabulary must remain compatible.
- Define durable canonical decrees, unique nonce and idempotency keys, reservations, evidence observation, authorization status and append-only transition observations. Bind a duplicate idempotency key to the original canonical request digest; conflicting reuse is rejected.
- Atomically commit reservation, limits, nonce consumption and verification state using database constraints and checked integer arithmetic. Persist and return the same result on legitimate retry. Only storage-native authority commits authoritative executions/observations; Go returns results, not duplicate authoritative persistence rules.
- Do not treat a database commit and a remote-chain broadcast as one atomic action. If settlement is ever enabled independently, use a separately reviewed durable submission/reconciliation state machine with crash recovery, uncertainty handling and chain confirmation. Do not release reservations blindly when a broadcast outcome is unknown.
- Verify no double reservation/spend under concurrent/replayed requests; crash/restart between every transition; failed reservation release exactly once; stale or revoked evidence; configuration/policy version changes; conservation and per-decree/daily caps. Maintain 'not_sent' by default.

**Phase 4 — threat graph and fault injection**

- Use Python to enumerate independent and shared failure scenarios. Include a versioned graph and explicit assumptions; exercise structural (common ancestor/cut set) and optional spectral analyses. Rust enforces deterministic allowed trust-source policy only after review.
- Extend `test-suite/symmetry-tests/` and `scripts/run_all_tests.sh` only in a later implementation PR: retain existing malformed-message, lying-gateway, ghost-balance and disabled-settler cases; add unauthorized registration, missing reported state, incompatible snapshot, duplicate nonce, invalid signature, wrong policy/version, unavailable RPC, correlated provider failure, revocation/reorganization and restart races.
- Require recorded commit-specific tests on all languages, independent adversarial review and documented unresolved risks. Failure, absent evidence, or unknown outcome is not approval. Add a controlled seller workflow only after these prerequisites; any real testnet broadcast requires separate deliberate approval. No mainnet work is in scope.

## 5. Related research applications

- Sovereign Prediction Engine: estimator and dataset-versioned forecasts, independent data checks, explicit correlation assumptions, out-of-sample validation, and exact cross-language test vectors. No promise of profitable predictions.
- Local agents and projective memory: provenance-aware retrieval, conflicting evidence quarantine, least-privilege tool permissions and shared-dependency maps for model providers, storage, and execution.
- Sovereign local cloud: failure-domain diversity, independently tested recovery paths and deterministic reconciliation.
- AFTERDARK: fail-closed media/portfolio permission predicates, auditable identity/storage dependencies and access revocation.

## 6. Acceptance criteria and boundaries

- [ ] Research fixtures pass in Python, Go and Rust in reproducible, isolated CI.
- [ ] Wire contracts, canonicalization and precision vectors reviewed.
- [ ] Registration authorization and independent snapshot verification enforced without bypass.
- [ ] Native durable execution invariants tested under concurrency, replay and crashes.
- [ ] Failure-domain independence claims evidenced, with explicit common-mode and liveness limitations.
- [ ] No production imports from research; no floating-point or spectral score authorizes money.
- [ ] Settlement stays disabled until separate security and operational release gates are met.

This is a research proposal and reference implementation of mathematical experiments only, not a production feature, a security audit of the full repository, a new consensus protocol or a quantum computer. Results from the research lab are not evidence of successful settlement.
