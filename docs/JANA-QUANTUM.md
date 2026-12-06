# JANA quantum knowledge

JANA now has an explicit offline reference mode alongside its existing purchase CLI.
It returns curated notes with primary-source links, using deterministic keyword matching.
It is a small knowledge base, not a trained conversational model or scientific claim verifier.

From the repository root:

```sh
python jana-brain/src/main.py --knowledge quantum "Explain entanglement"
python jana-brain/src/main.py --knowledge quantum "What is post-quantum cryptography?"
```

The standalone reference tool needs only Python's standard library:

```sh
python jana-brain/src/quantum_knowledge.py "Explain Grover search"
python jana-brain/src/quantum_knowledge.py --context "Explain superposition"
```

The second command prints a model instruction profile, matching reference notes, and the user question as messages for a future model adapter. It does not call Venice or any other provider. No API key is needed.

## Scope and limits

Topics cover qubits, amplitudes, measurement, entanglement, circuits, Grover search, post-quantum cryptography, and a checklist for quantum performance claims. Unsupported queries return an explicit status and available topics. Queries containing common freshness terms return `needs_current_sources`; this is a heuristic, not comprehensive freshness detection. All output is labeled offline and dated.

Reference mode returns before classification, decree compilation, or service submission. Even a request containing purchase language cannot spend through this mode. The ordinary payment CLI and JANUS policy remain unchanged.

The editable knowledge file and model profile live beside the Python source so existing source-directory packaging includes them. Refresh notes against their linked primary sources when expanding coverage. Do not use these notes to claim that Nexus implements quantum computing, quantum-resistant payments, or zero-knowledge proofs.

## Validation

Run the JANA suite:

```sh
cd jana-brain
python -m pytest
```

Tests cover topic retrieval, unsupported and time-sensitive questions, context structure, and preventing reference-mode requests from reaching payment operations.
