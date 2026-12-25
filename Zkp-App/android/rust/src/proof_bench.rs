// proof_bench.rs
//
// Plonky2 ZK Proof Benchmark Engine
//
// Contains two paths:
// 1. Legacy range-check bench (`run_benchmark` / `run_benchmark_median`):
//    times an `age - 18` range check (NOT the passport circuit).
//    - `constraint_count` is actually `degree_rows` (`circuit_data.common.degree()`).
//    - `witness_gen_us` times only `set_target` calls.
//    - `proof_size_bytes` is an estimated formula, NOT bincode serialization.
//    - `peak_memory_kb` is an after-minus-before heap delta, NOT true peak RSS.
//    Kept intact for existing `lib.rs` JNI bindings (`ProofBenchmarkResult`).
// 2. Real passport-circuit bench (`run_passport_benchmark`):
//    warm-up + N runs (default 10) of `passport_security::bench_passport_proof_once()`
//    (inner prove + recursive prove + recursive verify), reporting median/p95/max,
//    true serialized proof size, `degree_rows`, and honest `heap_delta_kb`.

use anyhow::Result;
use plonky2::{
    field::extension::Extendable,
    hash::hash_types::RichField,
    iop::{
        witness::{PartialWitness, WitnessWrite},
    },
    plonk::{
        circuit_builder::CircuitBuilder,
        circuit_data::{CircuitConfig, CircuitData},
        config::{GenericConfig, PoseidonGoldilocksConfig},
        proof::ProofWithPublicInputs,
    },
};
use plonky2::field::types::Field;
use std::time::Instant;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

// ── Config ────────────────────────────────────────────────────────────────────
type C = PoseidonGoldilocksConfig;
type F = <C as GenericConfig<2>>::F;
const D: usize = 2;

// ── Memory Tracking Allocator ─────────────────────────────────────────────────
static ALLOCATED: AtomicUsize = AtomicUsize::new(0);

struct TrackingAllocator;

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            ALLOCATED.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
        ALLOCATED.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static A: TrackingAllocator = TrackingAllocator;

fn current_heap_bytes() -> usize {
    ALLOCATED.load(Ordering::Relaxed)
}

// ── Result Struct ─────────────────────────────────────────────────────────────
#[derive(Debug, Clone)]
pub struct BenchmarkResult {
    pub circuit_setup_ms:   u64,
    pub witness_gen_us:     u64,
    pub proof_gen_ms:       u64,
    pub verify_ms:          u64,
    pub proof_size_bytes:   usize,
    pub constraint_count:   usize,
    pub is_valid:           bool,
    pub error_msg:          String,
    pub memory_kb:          usize,
    pub peak_memory_kb:     usize,
}

impl Default for BenchmarkResult {
    fn default() -> Self {
        BenchmarkResult {
            circuit_setup_ms: 0,
            witness_gen_us:   0,
            proof_gen_ms:     0,
            verify_ms:        0,
            proof_size_bytes: 0,
            constraint_count: 0,
            is_valid:         false,
            error_msg:        String::new(),
            memory_kb:        0,
            peak_memory_kb:   0,
        }
    }
}

// ── Public API ────────────────────────────────────────────────────────────────
pub fn run_benchmark() -> BenchmarkResult {
    match run_benchmark_inner() {
        Ok(r)  => r,
        Err(e) => BenchmarkResult {
            error_msg: e.to_string(),
            ..Default::default()
        },
    }
}

pub fn run_benchmark_median() -> BenchmarkResult {
    let mut runs: Vec<BenchmarkResult> = (0..3)
        .filter_map(|_| run_benchmark_inner().ok())
        .collect();

    if runs.is_empty() {
        return BenchmarkResult {
            error_msg: "All 3 runs failed".to_string(),
            ..Default::default()
        };
    }
    runs.sort_by_key(|r| r.proof_gen_ms);
    let mid = runs.len() / 2;
    runs.remove(mid)
}

// ── Core Benchmark (The Real Deal) ────────────────────────────────────────────
fn run_benchmark_inner() -> Result<BenchmarkResult> {
    let mut result = BenchmarkResult::default();

    // ── Step 1: Circuit Setup ─────────────────────────────────────────────────
    let setup_start  = Instant::now();
    let mem_start    = current_heap_bytes();

    let config  = CircuitConfig::standard_recursion_config();
    let mut builder = CircuitBuilder::<F, D>::new(config);

    // 🟢 REAL LOGIC: Age Range Check (Age >= Threshold)
    // 32-bit (ya 8-bit) binary decomposition hoti hai range check ke liye,
    // lekin basic check ke liye hum subtraction use karte hain aur check karte hain wo positive hai.
    // Hum 'age' ko secret rakhenge aur 'threshold' ko public.
    
    let age_target = builder.add_virtual_target();
    let threshold_target = builder.add_virtual_target();

    // 1. Secret Age (Input)
    // 2. Public Threshold (Verifier demands this e.g., 18)
    builder.register_public_input(threshold_target);

    // To prove Age >= Threshold without overflowing, we decompose (Age - Threshold) into bits
    // Note: Plonky2 has built-in range checks for efficiency.
    let diff = builder.sub(age_target, threshold_target);
    
    // Check that 'diff' fits in 8 bits (meaning 0 to 255). 
    // This proves diff >= 0 (Age >= Threshold) and diff <= 255.
    builder.range_check(diff, 8); 

    let circuit_data: CircuitData<F, C, D> = builder.build();

    result.circuit_setup_ms = setup_start.elapsed().as_millis() as u64;
    result.constraint_count = circuit_data.common.degree();

    // ── Step 2: Witness Generation ────────────────────────────────────────────
    let witness_start = Instant::now();
    let mut pw = PartialWitness::new();
    
    // 🟢 Asli Values Inject karein (Age: 22, Threshold: 18)
    let secret_age: u64 = 22;
    let threshold: u64 = 18;
    
    pw.set_target(age_target, F::from_canonical_u64(secret_age));
    pw.set_target(threshold_target, F::from_canonical_u64(threshold));

    result.witness_gen_us = witness_start.elapsed().as_micros() as u64;

    // ── Step 3: Proof Generation ──────────────────────────────────────────────
    let proof_start  = Instant::now();
    let mem_before   = current_heap_bytes();

    let proof: ProofWithPublicInputs<F, C, D> = circuit_data.prove(pw)?;

    result.proof_gen_ms  = proof_start.elapsed().as_millis() as u64;
    let mem_after        = current_heap_bytes();
    result.peak_memory_kb = mem_after.saturating_sub(mem_before) / 1024;

    // ── Step 4: Proof Size ────────────────────────────────────────────────────
    result.proof_size_bytes = actual_proof_size(&proof);

    // ── Step 5: Verification ──────────────────────────────────────────────────
    let verify_start = Instant::now();
    let verify_result = circuit_data.verify(proof);
    result.verify_ms  = verify_start.elapsed().as_millis() as u64;
    result.is_valid   = verify_result.is_ok();

    if let Err(e) = verify_result {
        result.error_msg = e.to_string();
    }

    let mem_end       = current_heap_bytes();
    result.memory_kb  = mem_end.saturating_sub(mem_start) / 1024;

    Ok(result)
}

// ── Actual Proof Size ─────────────────────────────────────────────────────────
fn actual_proof_size<F, C, const D: usize>(
    proof: &ProofWithPublicInputs<F, C, D>
) -> usize
where
    F: RichField + Extendable<D>,
    C: GenericConfig<D, F = F>,
{
    let field_size   = std::mem::size_of::<u64>();

    let wires        = proof.proof.wires_cap.0.len() * 4 * field_size;
    let openings     = (proof.proof.openings.constants.len()
                       + proof.proof.openings.plonk_sigmas.len()
                       + proof.proof.openings.wires.len()
                       + proof.proof.openings.plonk_zs.len()
                       + proof.proof.openings.plonk_zs_next.len()
                       + proof.proof.openings.partial_products.len()
                       + proof.proof.openings.quotient_polys.len())
                       * field_size;

    let public_in    = proof.public_inputs.len() * field_size;
    let fri_estimate = proof.proof.opening_proof.query_round_proofs.len() * 20 * 32;

    wires + openings + public_in + fri_estimate
}

// ── Real Passport-Circuit Benchmark (inner + recursive + verify) ──────────────
#[derive(Debug, Clone, Default)]
pub struct PassportBenchSummary {
    pub runs: usize,
    pub warmup_runs: usize,
    pub median_ms: u64,
    pub p95_ms: u64,
    pub max_ms: u64,
    pub serialized_proof_bytes: usize,
    pub inner_degree_rows: usize,
    pub outer_degree_rows: usize,
    pub heap_delta_kb: isize,
    pub error_msg: String,
}

fn summarize_timings_ms(samples: &[u64]) -> (u64, u64, u64) {
    if samples.is_empty() {
        return (0, 0, 0);
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let median = sorted[n / 2];
    // Nearest-rank p95 (1-indexed ceil(0.95 * n), clamped to valid range).
    let p95_idx = ((n * 95 + 99) / 100).saturating_sub(1).min(n - 1);
    let p95 = sorted[p95_idx];
    let max = sorted[n - 1];
    (median, p95, max)
}

/// Benchmarks `passport_security::generate_zk_proof` (inner + recursive + verify).
/// Performs 1 warm-up run (excluded from stats) so circuit setup is not counted.
pub fn run_passport_benchmark(runs: usize) -> PassportBenchSummary {
    let run_count = runs.max(1);
    let warmup_runs = 1usize;

    // Warm-up (also initializes OnceLock circuits)
    if let Err(e) = crate::passport_security::bench_passport_proof_once() {
        return PassportBenchSummary {
            runs: 0,
            warmup_runs,
            error_msg: format!("warmup failed: {e}"),
            ..Default::default()
        };
    }

    let mem_before = current_heap_bytes() as isize;
    let mut timings = Vec::with_capacity(run_count);
    let mut proof_bytes = 0usize;
    let mut inner_rows = 0usize;
    let mut outer_rows = 0usize;

    for i in 0..run_count {
        match crate::passport_security::bench_passport_proof_once() {
            Ok(sample) => {
                timings.push(sample.total_ms);
                proof_bytes = sample.serialized_proof_bytes;
                inner_rows = sample.inner_degree_rows;
                outer_rows = sample.outer_degree_rows;
            }
            Err(e) => {
                return PassportBenchSummary {
                    runs: i,
                    warmup_runs,
                    error_msg: format!("run {i} failed: {e}"),
                    ..Default::default()
                };
            }
        }
    }

    let mem_after = current_heap_bytes() as isize;
    let (median_ms, p95_ms, max_ms) = summarize_timings_ms(&timings);

    PassportBenchSummary {
        runs: run_count,
        warmup_runs,
        median_ms,
        p95_ms,
        max_ms,
        serialized_proof_bytes: proof_bytes,
        inner_degree_rows: inner_rows,
        outer_degree_rows: outer_rows,
        heap_delta_kb: (mem_after - mem_before) / 1024,
        error_msg: String::new(),
    }
}

pub fn format_passport_bench_table(s: &PassportBenchSummary) -> String {
    format!(
        "metric                         | value\n         -------------------------------|------------------\n         warmup_runs                    | {}\n         timed_runs                     | {}\n         total_ms_median                | {} ms\n         total_ms_p95                   | {} ms\n         total_ms_max                   | {} ms\n         serialized_proof_bytes         | {} B\n         inner_degree_rows              | {}\n         outer_degree_rows              | {}\n         heap_delta_kb (after - before) | {} KB (not true peak RSS)\n         error                          | {}\n",
        s.warmup_runs,
        s.runs,
        s.median_ms,
        s.p95_ms,
        s.max_ms,
        s.serialized_proof_bytes,
        s.inner_degree_rows,
        s.outer_degree_rows,
        s.heap_delta_kb,
        if s.error_msg.is_empty() { "none" } else { &s.error_msg }
    )
}

#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn percentile_math_and_table_labels() {
        let (med, p95, max) = summarize_timings_ms(&[50, 10, 40, 20, 30, 100, 60, 70, 80, 90]);
        assert_eq!(med, 60);
        assert_eq!(p95, 100);
        assert_eq!(max, 100);

        let table = format_passport_bench_table(&PassportBenchSummary {
            runs: 10,
            warmup_runs: 1,
            median_ms: med,
            p95_ms: p95,
            max_ms: max,
            serialized_proof_bytes: 0,
            inner_degree_rows: 0,
            outer_degree_rows: 0,
            heap_delta_kb: 0,
            error_msg: String::new(),
        });
        assert!(table.contains("inner_degree_rows"));
        assert!(table.contains("outer_degree_rows"));
        assert!(table.contains("serialized_proof_bytes"));
        assert!(table.contains("heap_delta_kb (after - before)"));
    }

    #[test]
    fn passport_circuit_benchmark_prints_table() {
        let summary = run_passport_benchmark(10);
        println!("\n{}", format_passport_bench_table(&summary));
        assert!(summary.error_msg.is_empty(), "{}", summary.error_msg);
        assert!(summary.serialized_proof_bytes > 0);
        assert!(summary.inner_degree_rows > 0 && summary.outer_degree_rows > 0);
    }
}