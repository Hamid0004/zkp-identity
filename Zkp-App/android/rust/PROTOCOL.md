# Protocol Specification — v7.0 (D-001 Stage A)

This document describes the prover–verifier protocol for `PROOF_VERSION = "7.0"`.

> **Honest scope statement:**
> - Plonky2 uses `standard_recursion_config()` (`zero_knowledge: false` in `plonky2 0.2.2`).
> - No uniqueness or Sybil-resistance guarantee is provided. `pseudonym` is stable per `(holder_secret, scope)` and is unlinkable across scopes, but is NOT unique per person.
> - Passport authenticity remains demo-grade until Stage C completes on-device verification and independent review.

---

## 1. Roles and Inputs

### Prover (Android app + Rust library)
Holds:
- Raw DG1 and SOD bytes (read via NFC or debug fixture).
- A private 28-byte random `holder_secret` (4 × 7-byte canonical Goldilocks limbs), generated once with `SecureRandom` and stored in Keystore-backed `EncryptedSharedPreferences`. It is never logged or transmitted outside the local Kotlin-to-Rust call.
- A verifier-issued `verifier_domain` (the scope) and `challenge_hex` (16..=32 random bytes).

### Verifier
Issues:
- `verifier_domain` (non-empty scope string).
- `challenge_hex` (fresh random 16..=32-byte nonce stored server-side with a TTL and single-use flag).

---

## 2. Wire Contract

### Kotlin → Rust request (`PassportData`, `deny_unknown_fields`, 9 fields)
1. `dg1_hex`
2. `sod_hex`
3. `claim_type` (`"is_adult"` | `"nationality"` | `"is_human"`)
4. `verifier_domain` (required)
5. `device_rng_hex`
6. `expected_nationality`
7. `device_pubkey_hex` (**reserved, unused** in v7.0 — `hw_binding` removed)
8. `challenge_hex` (required, 16..=32 bytes hex)
9. `holder_secret_hex` (required, exactly 28 bytes / 56 hex chars, non-zero)

### Rust → Kotlin response (`ZkProofOutput`)
`version`, `compressed_proof`, `root`, `claim`, `challenge`, `scope`, `pseudonym` (hex of 4 Goldilocks elements each).
Top-level `PassportProofResult.pseudonym` replaces `nullifier`.

---

## 3. Public-Input Binding & Pseudonym Derivation

The outer recursive proof exposes 21 Goldilocks public inputs (`mod pi`, `PI_COUNT = 21`):
- `0..4`: `root` (constrained by Merkle path check)
- `4`: `claim_type`
- `5..9`: `expected_nat`
- `9..13`: `challenge` = `Poseidon(bytes_to_field_elements(nonce_bytes))`
- `13..17`: `scope` = `Poseidon(bytes_to_field_elements(verifier_domain.as_bytes()))`
- `17..21`: `pseudonym` = `Poseidon(DOMAIN_TAG || holder_secret[0..4] || scope[0..4])` (constrained in-circuit, `DOMAIN_TAG = 0x5A4B_5053`)

Each proof is bound to one challenge. Generated proofs MUST NOT be cached and reused across sessions.

---

## 4. Freshness and Replay Protection

- Freshness is enforced by the verifier issuing a single-use random `challenge` with a server-side TTL and verifying that `pi[9..13]` matches the hash of that issued nonce.
- Self-issued challenges (used only in local demo flows without a verifier) provide **no freshness guarantee**.
- The demo relay (`backend/server.js`) keeps only a time-windowed throttle keyed by `(domain, pseudonym)` because `pseudonym` is a stable per-scope ID, not a one-time token.

---

## 5. Trust Levels — Semantics

| `trust_level` | Meaning | Verifier guidance |
|---|---|---|
| `VERIFIED_ONLY` | DS signature cryptographically valid (CMS). **The DS certificate is NOT validated to a CSCA/PKD trust anchor** — this checks only that the embedded key signed this SOD, NOT that the key belongs to an authorized passport issuer. | Diagnostic/demo-grade only. Do not treat as equivalent to CSCA-validated passport verification. |
| `SIMULATED` | Debug fixture — **never** emitted with `success: true` in release builds. | MUST reject in production. |
| `NONE` | Verification failed. | Reject. |

`MAXIMUM` is **never emitted** by the Rust prover — CSCA/PKD chain validation is not implemented.

---

## 6. Known Limitations (v7.0)

1. **No CSCA chain validation** — trust level is `VERIFIED_ONLY` at best (see §5).
2. **ECDSA signatures rejected** — fail-closed; RSA-only supported.
3. **No PACE** — only BAC is supported for NFC passport reading.
4. **No chip / active authentication** — no cryptographic proof that the chip itself is genuine or unclonable.
5. **Authenticity is demo-grade** — until Stage C passes on-device verification and independent review.
6. **Prover-controlled witness** — the prover supplies DG1/SOD and `holder_secret` outside an in-circuit credential commitment (Stages B/C).
7. **Recursive wrapper exposes all inner public inputs** — `build_recursive_circuit` re-registers all inner PIs; the wrapper does not hide any inner PI.
8. **`plonky2` config has `zero_knowledge = false`** — `standard_recursion_config()` in `plonky2 0.2.2` does not enable witness blinding.
9. **SignerIdentifier ↔ cert matching** — first-cert heuristic.
10. **No uniqueness / Sybil resistance** — `pseudonym` is derived from a holder-chosen random secret, not bound in-circuit to a government credential.
