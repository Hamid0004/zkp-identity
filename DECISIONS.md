# Architecture & Security Decisions

### D-001 — v1 proof statement and public-input layout (v2 of the decision)  — Status: Accepted, 2026-12-27
**Context.** Public outputs `dg1_anchor`, `revocation_id`, `hw_binding` are derived only from the DG1 hash (and device key), are domain-independent
(cross-verifier linkable, testable by anyone holding the MRZ) and are not constrained by the circuit. The nullifier is derived from the DG1 hash and domain,
is likewise unconstrained, and is guessable. The system is offline and registry-free, so global uniqueness cannot be enforced by any circuit.
**Decision.**
1. Public outputs are limited to values that are constrained in-circuit or bound by a verifier-supplied value: `root`, `claim_type`, `expected_nat`, `challenge`, `scope`, `pseudonym`.
2. `dg1_anchor`, `revocation_id`, `hw_binding`, `valid_until` and the DG1-derived `nullifier` are removed.
3. `pseudonym = Poseidon(DOMAIN_TAG || holder_secret || scope)`, derived in-circuit from a private random holder secret. It is stable per (holder secret, scope), unlinkable across scopes, and NOT unique per person.
4. No uniqueness / Sybil-resistance claim is made. It requires in-circuit credential binding (Stages B and C) and a registry, and is out of scope for the FYP.
5. Freshness is defined by a verifier-issued, single-use `challenge` bound as a public input, not by a prover-chosen timestamp.
6. Authenticity remains demo-grade until Stage C passes its on-device kill test and independent review. Every stage changes the circuit, so every stage bumps `PROOF_VERSION` and re-pins the VK digest with a migration entry.
**Consequences.** Cache of generated proofs is removed (a proof is bound to one challenge). Demo relay no longer treats the pseudonym as a one-time token.
**Revisit when:** Stage C benchmark/review outcome is known, or a deployment requires registry-backed uniqueness.
