# Verifier Specification — v7.0 (D-001 Stage A)

This specification defines the public-input layout, request/response contract, and verifier checks for proof version **7.0**.
It supersedes the v6.0 26-element layout.

> **Important scope notes:**
> - Plonky2 uses `standard_recursion_config()` (`zero_knowledge: false` in `plonky2 0.2.2`). Do not treat proofs from this stage as hiding witnesses against a verifier inspecting proof internals.
> - This protocol makes **no uniqueness or Sybil-resistance claim**. Global uniqueness requires in-circuit credential binding (Stages B and C) plus a registry.
> - Authenticity remains demo-grade until Stage C completes on-device verification and independent review.

---

## 1. Verifying Key Pinning (MUST)

- `PROOF_VERSION`: `"7.0"`
- `PINNED_OUTER_VK_DIGEST`: `0bb0ed67289c83188f11a8bc4e49e8da353000ef44508d12391609502d9186d9`
- `DOMAIN_TAG_U64`: `0x5A4B_5053` (ASCII `"ZKPS"`, Goldilocks canonical field element)
- `PI_COUNT`: `21` Goldilocks field elements

Any circuit change invalidates `PINNED_OUTER_VK_DIGEST`, fails the `vk_pin` test (no empty-guard bypass), and requires bumping `PROOF_VERSION` with a new migration entry.

---

## 2. Public-Input Layout (21 Goldilocks Field Elements)

Defined in `mod pi` in `Zkp-App/android/rust/src/passport_security.rs`. Both registration order and decoding use these exact ranges.

| Index | Field | Elements | Source / Constraint |
|---|---|---|---|
| `0..4` | `root` | 4 | Merkle root, constrained by the existing path check |
| `4` | `claim_type` | 1 | `0` = `is_adult`, `1` = `nationality`, `2` = `is_human` |
| `5..9` | `expected_nat` | 4 | Expected nationality hash (gated by nationality indicator) |
| `9..13` | `challenge` | 4 | `Poseidon(bytes_to_field_elements(nonce_bytes))`; host-computed, bound by proof transcript |
| `13..17` | `scope` | 4 | `Poseidon(bytes_to_field_elements(verifier_domain.as_bytes()))` |
| `17..21` | `pseudonym` | 4 | **In-circuit constraint:** `Poseidon(DOMAIN_TAG \|\| holder_secret[0..4] \|\| scope[0..4])` |

**Removed in v7.0:** `nullifier`, `dg1_anchor`, `valid_until`, `hw_binding`, `revocation_id`.

---

## 3. Verifier Checks (MUST, in order)

### 3.1 Version gate and VK pin
1. Reject any proof whose `version` is not `"7.0"`.
2. Verify the outer recursive proof against the pinned `outer.data.verifier_only.circuit_digest` matching `PINNED_OUTER_VK_DIGEST`.
3. Assert `public_inputs.len() == 21`.

### 3.2 Claim and Merkle root
- Decode `claim_type` (`pi[4]`) and `expected_nat` (`pi[5..9]`).
- For `nationality` claims (`claim_type == 1`), require `pi[5..9] == Poseidon(bytes_to_field_elements(my_expected_nat))`.
- Confirm `root` (`pi[0..4]`) matches the reported `root` hex field.

### 3.3 Challenge and scope binding
- Verifier computes `expected_challenge = Poseidon(bytes_to_field_elements(issued_nonce_bytes))` and rejects if `pi[9..13] != expected_challenge`.
- Verifier computes `expected_scope = Poseidon(bytes_to_field_elements(my_verifier_domain.as_bytes()))` and rejects if `pi[13..17] != expected_scope`.
- Self-issued challenges (e.g., local demo flows without a verifier) provide **no freshness guarantee** and must be labelled as such.

### 3.4 Challenge single-use and TTL (replaces nullifier replay store)
- Verifier issues a fresh random nonce of `16..=32` bytes per session, stores it server-side with a short TTL, and marks it consumed upon the first valid verification.
- Re-submitting a proof with an already-consumed or expired challenge MUST be rejected.
- `pseudonym` is **stable per `(holder_secret, scope)`** and is NOT a one-time token. It may be used for rate limiting within a time window only.

### 3.5 No `valid_until`
- `valid_until` has been removed from both the circuit public inputs and the response JSON. Freshness is defined solely by the verifier-issued single-use `challenge` and its server-side TTL.

### 3.6 No device binding
- `hw_binding` has been removed. This stage makes no hardware-possession or transfer-resistance claim. `device_pubkey_hex` on the Kotlin-to-Rust request is **reserved, unused**.

---

## 4. Response-Field Contract (holder-side result)

| Field | Verifier use |
|---|---|
| `trusted` | MUST be `true` for any authorization path; `false` ⇒ ignore `zk_output` entirely |
| `zk_output` | Present ONLY when `trusted == true` |
| `signature_check` | `VERIFIED` = CMS math valid — **not** issuer trust (no CSCA chain check) |
| `trust_level` | `VERIFIED_ONLY` = diagnostic-only; `SIMULATED`/`NONE` ⇒ reject |
| `integrity_check` | DG1↔SOD hash match — advisory input to policy |
| `pseudonym` | Stable per `(holder_secret, scope)` — demo throttle only, NOT unique per person |

---

## 5. Minimal Accepting Verifier (pseudocode, v7.0 21-PI layout)

```text
assert version == "7.0"
assert vk_digest == PINNED_OUTER_VK_DIGEST
assert len(public_inputs) == 21
assert plonky2.verify(PINNED_OUTER_VK, public_inputs, proof)

assert pi.claim_type in policy.allowed_claims
if pi.claim_type == 1 (nationality):
    assert pi.expected_nat == Poseidon(bytes_to_field_elements(my_expected_nat))

session = lookup_issued_challenge(request.challenge_bytes)
assert session exists and not session.consumed and now <= session.expires_at
assert pi.challenge == Poseidon(bytes_to_field_elements(session.nonce_bytes))
assert pi.scope     == Poseidon(bytes_to_field_elements(my_domain.as_bytes()))
mark_consumed(session)

# Optional demo rate throttle only — pseudonym is NOT a one-time token:
# throttle_check(key = (my_domain, pi.pseudonym), window = THROTTLE_WINDOW)

accept
```

Anything beyond this (CSCA chain validation, in-circuit credential binding, witness hiding, device authentication) is future work — accepting proofs without those is demo-grade by definition.

---

## 6. Bridge Schema Contract (`BRIDGE_SCHEMA_DIGEST`)

### 6.1 Canonical form
Sorted keys · UTF-8 · unit-separator (`0x1F`) join · SHA-256 hex.

### 6.2 v7.0 field list (13 keys — sorted)
`bridge_schema_digest`, `error_msg`, `input_mode`, `integrity_check`, `merkle_root`, `pseudonym`, `signature_check`, `success`, `trust_level`, `trusted`, `zk_output`, `zk_proof_ms`, `zk_proof_status`

### 6.3 Published digests
- Previous v6.0 `EXPECTED_SCHEMA_DIGEST`: `e04f05fb2a29949481825e02c044bad2a49a0b390205cc28b58484983213f2b3`
- New v7.0 `EXPECTED_SCHEMA_DIGEST`: `b8c84a42310653fa61c2e9e770405a0b9c54d3b33654c1f10c5f3c14016700a1`
