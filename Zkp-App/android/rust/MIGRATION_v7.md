# Migration Guide: v6.0 → v7.0 (D-001 Stage A)

This migration replaces the v6.0 26-element public-input layout with the Stage A 21-element layout (`PROOF_VERSION = "7.0"`).

## Breaking Changes

1. **Public-input layout (`PI_COUNT: 26 → 21`)**
   - Kept: `root` (`0..4`), `claim_type` (`4`), `expected_nat` (`5..9`).
   - Added: `challenge` (`9..13`), `scope` (`13..17`), in-circuit `pseudonym` (`17..21`).
   - Removed: `nullifier`, `dg1_anchor`, `valid_until`, `hw_binding`, `revocation_id`.
2. **Kotlin → Rust request (`7 → 9` fields)**
   - Added required `challenge_hex` (16..=32 bytes hex).
   - Added required `holder_secret_hex` (28 bytes / 56 hex chars, non-zero).
   - `verifier_domain` is now required (no silent default).
   - `device_pubkey_hex` is retained as **reserved, unused** in v7.0 (`hw_binding` removed).
3. **Response schema**
   - `ZkProofOutput` contains only `version`, `compressed_proof`, `root`, `claim`, `challenge`, `scope`, `pseudonym`.
   - `PassportProofResult.nullifier` renamed to `pseudonym`.
   - `PROOF_VERSION` bumped `"6.0" → "7.0"`.
4. **Proof caching removed**
   - Proofs are bound to a single verifier challenge and cannot be cached/reused.
   - `IdentityStorage.getCachedProof` and `IdentityStorage.cacheProofResult` removed.
5. **Demo relay (`backend/server.js`)**
   - Field renamed `nullifier` → `pseudonym`.
   - Global one-time set replaced with a time-windowed demo throttle.

## Digest & VK Pin Updates

| Constant | v6.0 | v7.0 |
|---|---|---|
| `PROOF_VERSION` | `"6.0"` | `"7.0"` |
| `EXPECTED_SCHEMA_DIGEST` | `e04f05fb2a29949481825e02c044bad2a49a0b390205cc28b58484983213f2b3` | `b8c84a42310653fa61c2e9e770405a0b9c54d3b33654c1f10c5f3c14016700a1` |
| `PINNED_OUTER_VK_DIGEST` | (unpinned) | ``0bb0ed67289c83188f11a8bc4e49e8da353000ef44508d12391609502d9186d9`` |

## Checklist After Applying Patch

- [ ] Run `cargo test --release --lib d001_stage_a_tests -- --nocapture`
- [ ] Confirm printed `NEW BRIDGE_SCHEMA_DIGEST (v7.0)` equals `b8c84a42310653fa61c2e9e770405a0b9c54d3b33654c1f10c5f3c14016700a1`
- [ ] Pin `PINNED_OUTER_VK_DIGEST (v7.0)` into `passport_security.rs` and `VERIFIER_SPEC.md` §1 (`vk_pin` fails while empty)
- [ ] Re-run `cargo test --release --lib` — all tests green
- [ ] Rebuild Android debug `.so` (`--features debug-tools`) and confirm Simulate flow produces a result card without error
