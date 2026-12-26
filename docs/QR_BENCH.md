# Animated QR Transport Benchmark (`QRBENCH`)

Debug-only measurement protocol for evaluating animated QR transfer speed and reliability across chunk sizes and frame delays using the single-Base64 wire format (`MAX_CHUNKS = 500`, default proof size `127,400 B`).

No measured results are included yet — fill in the table after running on two real phones.

## CSV Format

Each completed transfer in verifier **Test Mode** logs one line to logcat with tag `QRBENCH`:

```text
chunk_size,frame_delay_ms,K,payload_bytes,time_to_complete_ms,frames_decoded,unique,duplicates,rejected,sha8,obs_interframe_ms
```

Compare `sha8` (first 8 lowercase hex chars of SHA-256 of the reassembled JSON string) by eye between the prover and verifier screens.

## Measurement Protocol

- Two phones, same pair every run. Both on the **debug build**, screen brightness 100%, auto-rotate off, prover screen cleaned, case removed.
- Distance ~20–25 cm, steady (phone on a stand/books), indoor light, no direct glare. Same position for all runs.
- **Match `frame_delay_ms` (`D:..ms`) on both phones before each run.** Verifier also logs `obs_interframe_ms` (median interval between consecutive unique chunks) so mismatched labels are immediately visible.
- **10 runs per cell.** Start the verifier timer implicitly at the first accepted chunk, not at tap.
- Discard a run only if it exceeds **120 s**, and count it as a **timeout** in the table.
- Grid: `chunk_size` in `{400, 600, 800, 1200}` × `frame_delay_ms` in `{125, 200, 333}` ms.
- Payload: `127,400 B` (`K <= 500` must hold; `400` chars/frame gives ~426 frames).
- Report **median**, **p95**, **max** of `time_to_complete_ms`, **mean `duplicates`**, and **timeout count** per cell.

## Test Hardware

- **Prover phone / Android version:** _TBD_
- **Verifier phone / Android version:** _TBD_

## Results Table

| `chunk_size` | `frame_delay_ms` | `K` | Median `time_to_complete_ms` | p95 `time_to_complete_ms` | Max `time_to_complete_ms` | Mean `duplicates` | Timeouts (of 10) | Notes |
|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 400 | 125 | | | | | | | |
| 400 | 200 | | | | | | | |
| 400 | 333 | | | | | | | |
| 600 | 125 | | | | | | | |
| 600 | 200 | | | | | | | |
| 600 | 333 | | | | | | | |
| 800 | 125 | | | | | | | |
| 800 | 200 | | | | | | | |
| 800 | 333 | | | | | | | |
| 1200 | 125 | | | | | | | |
| 1200 | 200 | | | | | | | |
| 1200 | 333 | | | | | | | |
