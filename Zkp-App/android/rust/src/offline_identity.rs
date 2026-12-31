// ═══════════════════════════════════════════════════════════════════════════
// 🦀 RUST ZKP MOBILE MODULE (PRODUCTION GRADE + SECURITY)
// ═══════════════════════════════════════════════════════════════════════════

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use std::ffi::CString;
use std::panic;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::cmp::min;

// Logic & Serialization
use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose};
use crc32fast::Hasher as Crc32Hasher;

// Plonky2 Imports
use plonky2::field::types::Field;
use plonky2::plonk::circuit_builder::CircuitBuilder;
use plonky2::plonk::circuit_data::{CircuitConfig, CircuitData};
use plonky2::plonk::config::{GenericConfig, PoseidonGoldilocksConfig, Hasher};
use plonky2::plonk::proof::ProofWithPublicInputs;
use plonky2::hash::poseidon::PoseidonHash;
use plonky2::iop::witness::{PartialWitness, WitnessWrite};
use plonky2::iop::target::Target;
use plonky2::hash::hash_types::HashOutTarget;

// serde import proper use statement
use serde::{Serialize, Deserialize};
use serde_json::json;
use hex;

// Android Logging
#[cfg(target_os = "android")]
use android_logger::Config;
use log::info;
#[cfg(target_os = "android")]
use log::LevelFilter;

// Cryptography
use sha2::{Sha256, Digest};
use rand::{thread_rng, Rng};

// ═══════════════════════════════════════════════════════════════════════════
// ⚙️ CONSTANTS & CONFIGURATION
// ═══════════════════════════════════════════════════════════════════════════

const D: usize = 2;
type C = PoseidonGoldilocksConfig;
type F = <C as GenericConfig<D>>::F;

const MIN_REQUIRED_BALANCE: u64 = 10_000;
const USER_REAL_BALANCE: u64 = 50_000;
const QR_CHUNK_SIZE: usize = 1200;
const MIN_QR_CHUNK_SIZE: usize = 400;
const MAX_QR_CHUNK_SIZE: usize = 2000;
const MAX_CHUNKS: usize = 500;
const PROOF_VALIDITY_WINDOW_SECS: u64 = 300;
const MAX_TIMESTAMP_DRIFT_SECS: i64 = 30;
const MIN_NONCE_VALUE: u64 = 1_000_000_000;

fn init_logger() {
    #[cfg(target_os = "android")]
    let _ = android_logger::init_once(
        Config::default()
            .with_max_level(LevelFilter::Info)
            .with_tag("RustZKP"),
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// 🔐 SECURITY STRUCTURES
// ═══════════════════════════════════════════════════════════════════════════

#[derive(Serialize, Deserialize, Clone, Debug)]
struct ProofMetadata {
    timestamp: u64,
    nonce: u64,
    session_id: String,
    version: u8,
}

impl ProofMetadata {
    fn new(session_id: String) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut rng = thread_rng();
        let nonce: u64 = rng.gen_range(MIN_NONCE_VALUE..u64::MAX);
        Self { timestamp, nonce, session_id, version: 1 }
    }

    fn is_valid(&self, _provided_session_id: &str) -> Result<()> {
        let current_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let age = current_time.saturating_sub(self.timestamp);

        if age > PROOF_VALIDITY_WINDOW_SECS {
            bail!("Proof expired (age: {}s > {}s)", age, PROOF_VALIDITY_WINDOW_SECS);
        }

        let drift = self.timestamp as i64 - current_time as i64;
        if drift > MAX_TIMESTAMP_DRIFT_SECS {
            bail!("Proof timestamp in future (drift: {}s)", drift);
        }

        if self.nonce < MIN_NONCE_VALUE {
            bail!("Invalid nonce");
        }

        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct SecureChunk {
    index: usize,
    total: usize,
    payload: String,
    crc32: u32,
    // Unkeyed SHA-256 integrity checksum over index|total|payload|crc32 (not a signature).
    checksum: String,
}

impl SecureChunk {
    fn new(index: usize, total: usize, payload: String) -> Self {
        let mut hasher = Crc32Hasher::new();
        hasher.update(payload.as_bytes());
        let crc32 = hasher.finalize();

        let checksum = compute_chunk_checksum(index, total, &payload, crc32);
        Self { index, total, payload, crc32, checksum }
    }

    fn to_qr_format(&self) -> String {
        format!("{}/{}|{}|{}|{}", self.index, self.total, self.payload, self.crc32, self.checksum)
    }
}

fn compute_chunk_checksum(index: usize, total: usize, payload: &str, crc32: u32) -> String {
    let mut sha_hasher = Sha256::new();
    let index_i32 = index as i32;
    let total_i32 = total as i32;
    sha_hasher.update(index_i32.to_le_bytes());
    sha_hasher.update(total_i32.to_le_bytes());
    sha_hasher.update(payload.as_bytes());
    sha_hasher.update(crc32.to_le_bytes());
    hex::encode(sha_hasher.finalize())
}

/// Encodes raw proof bytes into QR chunks using a single Base64 layer
/// (`proof_bytes -> base64 -> SecureProof JSON -> chunks`, no outer Base64).
fn encode_proof_to_chunks_with(
    proof_bytes: &[u8],
    session_id: String,
    chunk_size: usize,
) -> Result<Vec<String>> {
    if chunk_size < MIN_QR_CHUNK_SIZE || chunk_size > MAX_QR_CHUNK_SIZE {
        bail!(
            "chunk_size {} outside allowed range [{}, {}]",
            chunk_size,
            MIN_QR_CHUNK_SIZE,
            MAX_QR_CHUNK_SIZE
        );
    }

    let proof_base64 = general_purpose::STANDARD.encode(proof_bytes);
    let secure_proof = SecureProof::new(proof_base64, session_id);
    let secure_proof_json = serde_json::to_string(&secure_proof)
        .context("Secure proof JSON serialization failed")?;

    let total_chunks = (secure_proof_json.len() + chunk_size - 1) / chunk_size;
    if total_chunks == 0 || total_chunks > MAX_CHUNKS {
        bail!("Proof requires {} chunks (max {})", total_chunks, MAX_CHUNKS);
    }

    let mut chunks = Vec::with_capacity(total_chunks);
    for i in 0..total_chunks {
        let start = i * chunk_size;
        let end = min(start + chunk_size, secure_proof_json.len());
        let payload = secure_proof_json[start..end].to_string();
        let secure_chunk = SecureChunk::new(i + 1, total_chunks, payload);
        chunks.push(secure_chunk.to_qr_format());
    }
    Ok(chunks)
}

fn encode_proof_to_chunks(proof_bytes: &[u8], session_id: String) -> Result<Vec<String>> {
    encode_proof_to_chunks_with(proof_bytes, session_id, QR_CHUNK_SIZE)
}

#[cfg(any(debug_assertions, test, feature = "debug-tools"))]
fn build_synthetic_test_chunks(payload_bytes: i32, chunk_size: i32) -> Result<Vec<String>> {
    if payload_bytes <= 0 || payload_bytes > 1_000_000 {
        bail!("payload_bytes {} outside allowed range [1, 1000000]", payload_bytes);
    }
    if chunk_size < 0 {
        bail!(
            "chunk_size {} outside allowed range [{}, {}]",
            chunk_size,
            MIN_QR_CHUNK_SIZE,
            MAX_QR_CHUNK_SIZE
        );
    }
    let payload: Vec<u8> = (0..(payload_bytes as usize)).map(|i| (i % 251) as u8).collect();
    let session_id = generate_session_id();
    encode_proof_to_chunks_with(&payload, session_id, chunk_size as usize)
}

#[derive(Serialize, Deserialize)]
struct SecureProof {
    metadata: ProofMetadata,
    proof_data: String,
    proof_hash: String,
}

impl SecureProof {
    fn new(proof_data: String, session_id: String) -> Self {
        let metadata = ProofMetadata::new(session_id);
        let mut hasher = Sha256::new();
        hasher.update(proof_data.as_bytes());
        let proof_hash = hex::encode(hasher.finalize());
        Self { metadata, proof_data, proof_hash }
    }

    fn verify_integrity(&self) -> Result<()> {
        let mut hasher = Sha256::new();
        hasher.update(self.proof_data.as_bytes());
        let calculated_hash = hex::encode(hasher.finalize());

        if calculated_hash != self.proof_hash {
            bail!("Proof integrity check failed");
        }
        Ok(())
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// 🧠 CIRCUIT LOGIC
// ═══════════════════════════════════════════════════════════════════════════

struct IdentityCircuit {
    data: CircuitData<F, C, D>,
    target_balance: Target,
    target_hash: HashOutTarget,
}

impl IdentityCircuit {
    fn build() -> Result<Self> {
        let config = CircuitConfig::standard_recursion_config();
        let mut builder = CircuitBuilder::<F, D>::new(config);

        let balance_target = builder.add_virtual_target();
        let expected_hash_target = builder.add_virtual_hash();

        let computed_hash = builder.hash_n_to_hash_no_pad::<PoseidonHash>(vec![balance_target]);
        builder.connect_hashes(computed_hash, expected_hash_target);
        builder.register_public_input(expected_hash_target.elements[0]);

        let min_required = builder.constant(F::from_canonical_u64(MIN_REQUIRED_BALANCE));
        let diff = builder.sub(balance_target, min_required);
        builder.range_check(diff, 32);

        let data = builder.build::<C>();
        Ok(Self {
            data,
            target_balance: balance_target,
            target_hash: expected_hash_target,
        })
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// 1️⃣ PROVER (JNI)
// ═══════════════════════════════════════════════════════════════════════════

#[no_mangle]
pub extern "C" fn Java_com_example_zkpapp_OfflineMenuActivity_stringFromRust(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    init_logger();
    info!("🚀 SECURE PROVER: Request Received");

    let result = panic::catch_unwind(|| -> Result<String> {
        let overall_start = Instant::now();
        let circuit = IdentityCircuit::build().context("Failed to build circuit")?;

        let my_real_balance = F::from_canonical_u64(USER_REAL_BALANCE);
        let my_balance_hash = PoseidonHash::hash_no_pad(&[my_real_balance]);

        let mut pw = PartialWitness::new();
        pw.set_target(circuit.target_balance, my_real_balance);
        pw.set_hash_target(circuit.target_hash, my_balance_hash);

        let proof = circuit.data.prove(pw).context("Proof generation failed")?;

        let proof_bytes = bincode::serialize(&proof).context("Serialization failed")?;
        let session_id = generate_session_id();
        let chunks = encode_proof_to_chunks(&proof_bytes, session_id)?;

        info!("🎉 TOTAL TIME: {:.2?}", overall_start.elapsed());
        serde_json::to_string(&chunks).context("JSON array serialization failed")
    });

    let output = match result {
        Ok(Ok(json)) => json,
        Ok(Err(e)) => json!([format!("Error: {}", e)]).to_string(),
        Err(_) => json!(["Error: Rust Critical Panic"]).to_string()
    };

    let c_str = CString::new(output).unwrap_or_else(|_| CString::new("[]").unwrap());
    env.new_string(c_str.to_str().unwrap_or("[]")).expect("JNI Failed").into_raw()
}

#[cfg(any(debug_assertions, feature = "debug-tools"))]
#[no_mangle]
pub extern "C" fn Java_com_example_zkpapp_OfflineMenuActivity_generateTestChunks(
    env: JNIEnv,
    _class: JClass,
    payload_bytes: jni::sys::jint,
    chunk_size: jni::sys::jint,
) -> jstring {
    init_logger();
    info!(
        "QRBENCH: generating synthetic test chunks (payload_bytes={}, chunk_size={})",
        payload_bytes, chunk_size
    );

    let result = panic::catch_unwind(|| -> Result<String> {
        let chunks = build_synthetic_test_chunks(payload_bytes, chunk_size)?;
        serde_json::to_string(&chunks).context("JSON array serialization failed")
    });

    let output = match result {
        Ok(Ok(json)) => json,
        Ok(Err(e)) => json!([format!("Error: {}", e)]).to_string(),
        Err(_) => json!(["Error: Rust Critical Panic"]).to_string(),
    };

    let c_str = CString::new(output).unwrap_or_else(|_| CString::new("[]").unwrap());
    env.new_string(c_str.to_str().unwrap_or("[]")).expect("JNI Failed").into_raw()
}

// ═══════════════════════════════════════════════════════════════════════════
// 2️⃣ VERIFIER (JNI)
// ═══════════════════════════════════════════════════════════════════════════

#[no_mangle]
pub extern "C" fn Java_com_example_zkpapp_VerifierActivity_verifyProofFromRust(
    mut env: JNIEnv,
    _class: JClass,
    proof_str: JString,
) -> jstring {
    init_logger();
    info!("🔍 SECURE VERIFIER: Request Received");

    let proof_input: String = match env.get_string(&proof_str) {
        Ok(s) => s.into(),
        Err(_) => return env.new_string("❌ Error: Invalid JNI String").unwrap().into_raw()
    };

    let result = panic::catch_unwind(|| -> String {
        let start_time = Instant::now();
        // Single Base64 layer: reassembled QR payload is SecureProof JSON directly.
        let secure_proof: SecureProof = match serde_json::from_str(&proof_input) {
            Ok(p) => p,
            Err(e) => return format!("❌ Error: Invalid JSON structure ({})", e),
        };

        if let Err(e) = secure_proof.verify_integrity() {
            return format!("❌ INTEGRITY FAILED: {}", e);
        }

        if let Err(e) = secure_proof.metadata.is_valid("any") {
            return format!("❌ SECURITY CHECK FAILED: {}", e);
        }

        let proof_bytes = match general_purpose::STANDARD.decode(&secure_proof.proof_data) {
            Ok(b) => b,
            Err(_) => return "❌ Error: Inner Proof Base64".to_string(),
        };

        let proof: ProofWithPublicInputs<F, C, D> = match bincode::deserialize(&proof_bytes) {
            Ok(p) => p,
            Err(_) => return "❌ Error: Corrupt Proof Data".to_string(),
        };

        let circuit = match IdentityCircuit::build() {
            Ok(c) => c,
            Err(_) => return "❌ Error: Circuit Build".to_string(),
        };

        match circuit.data.verify(proof) {
            Ok(_) => {
                let dur = start_time.elapsed();
                let age = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
                    .saturating_sub(secure_proof.metadata.timestamp);
                format!("✅ VERIFIED!\n⏱️ Time: {:.2?}\n📅 Age: {}s", dur, age)
            },
            Err(e) => format!("⛔ REJECTED: Invalid Proof\nReason: {:?}", e)
        }
    });

    let final_msg = match result {
        Ok(msg) => msg,
        Err(_) => "💥 Error: Verifier Panic".to_string()
    };

    let c_str = CString::new(final_msg).unwrap();
    env.new_string(c_str.to_str().unwrap()).expect("JNI Failed").into_raw()
}

fn generate_session_id() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut rng = thread_rng();
    format!("session_{}_{}", timestamp, rng.gen::<u32>())
}

#[cfg(test)]
mod transport_tests {
    use super::*;

    fn reassemble_and_verify_chunks(chunks: &[String]) -> Result<Vec<u8>> {
        if chunks.is_empty() || chunks.len() > MAX_CHUNKS {
            bail!("Invalid chunk count: {} (max {})", chunks.len(), MAX_CHUNKS);
        }
        let mut assembled = vec![String::new(); chunks.len()];
        let expected_total = chunks.len();
        for raw in chunks {
            let parts: Vec<&str> = raw.split('|').collect();
            if parts.len() != 4 {
                bail!("Expected 4 pipe-delimited fields, got {}", parts.len());
            }
            let header: Vec<&str> = parts[0].split('/').collect();
            if header.len() != 2 {
                bail!("Invalid chunk header");
            }
            let idx: usize = header[0].parse()?;
            let total: usize = header[1].parse()?;
            if total != expected_total || idx < 1 || idx > total {
                bail!("Chunk index/total out of range");
            }
            if total > MAX_CHUNKS {
                bail!("Too many chunks: {} > {}", total, MAX_CHUNKS);
            }
            let payload = parts[1];
            let crc32: u32 = parts[2].parse()?;
            let mut hasher = Crc32Hasher::new();
            hasher.update(payload.as_bytes());
            if hasher.finalize() != crc32 {
                bail!("CRC32 mismatch on chunk {}", idx);
            }
            let expected_checksum = compute_chunk_checksum(idx, total, payload, crc32);
            if parts[3] != expected_checksum {
                bail!("Checksum mismatch on chunk {}", idx);
            }
            assembled[idx - 1] = payload.to_string();
        }
        let joined = assembled.concat();
        let secure_proof: SecureProof = serde_json::from_str(&joined)?;
        secure_proof.verify_integrity()?;
        secure_proof.metadata.is_valid("any")?;
        let decoded = general_purpose::STANDARD.decode(&secure_proof.proof_data)?;
        Ok(decoded)
    }

    #[test]
    fn round_trip_single_base64_and_frame_reduction() {
        // Use a realistic 127,400-byte payload matching the measured recursive proof size.
        let sample_proof: Vec<u8> = (0..127_400).map(|i| (i % 251) as u8).collect();
        let session = "session_123_456".to_string();

        // Measure legacy double-Base64 frame count for comparison.
        let inner_b64 = general_purpose::STANDARD.encode(&sample_proof);
        let sp = SecureProof::new(inner_b64, session.clone());
        let sp_json = serde_json::to_string(&sp).unwrap();
        let double_b64 = general_purpose::STANDARD.encode(&sp_json);
        let frames_before = (double_b64.len() + QR_CHUNK_SIZE - 1) / QR_CHUNK_SIZE;

        // New single-Base64 path.
        let chunks = encode_proof_to_chunks(&sample_proof, session).unwrap();
        let frames_after = chunks.len();
        println!("QR frames (127,400 B proof): before={} after={}", frames_before, frames_after);
        assert!(frames_after < frames_before, "expected fewer frames after removing double Base64");
        assert!(frames_after <= MAX_CHUNKS);

        let recovered = reassemble_and_verify_chunks(&chunks).unwrap();
        assert_eq!(recovered, sample_proof);
    }

    #[test]
    fn rejects_payload_exceeding_max_chunks() {
        // 500 * 1200 = 600,000 JSON bytes max; 500,000 raw bytes -> ~667,000 B64 bytes -> >500 chunks.
        let oversized = vec![0xABu8; 500_000];
        let err = encode_proof_to_chunks(&oversized, "session_1_2".into()).unwrap_err();
        assert!(err.to_string().contains("max 500"), "unexpected error: {err}");
    }

    #[test]
    fn rejects_corrupted_chunk_checksum() {
        let sample = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut chunks = encode_proof_to_chunks(&sample, "session_1_2".into()).unwrap();
        chunks[0].push('0'); // corrupt trailing checksum hex char
        assert!(reassemble_and_verify_chunks(&chunks).is_err());
    }

    #[test]
    fn round_trip_custom_chunk_size_and_rejects_out_of_bounds() {
        let sample: Vec<u8> = (0..127_400).map(|i| (i % 251) as u8).collect();
        let chunks = encode_proof_to_chunks_with(&sample, "session_1_2".into(), 800).unwrap();
        assert!(chunks.len() <= MAX_CHUNKS);
        let recovered = reassemble_and_verify_chunks(&chunks).unwrap();
        assert_eq!(recovered, sample);

        assert!(encode_proof_to_chunks_with(&sample, "session_1_2".into(), 399).is_err());
        assert!(encode_proof_to_chunks_with(&sample, "session_1_2".into(), 0).is_err());
        assert!(encode_proof_to_chunks_with(&sample, "session_1_2".into(), 2001).is_err());
    }
}
