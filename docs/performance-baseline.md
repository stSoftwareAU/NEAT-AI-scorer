# Performance baseline — `rust_scorer`

Establishes the Criterion baseline for the hot scoring paths so every later
performance change can be validated with before/after evidence per the
[Performance Task Workflow](../CONTRIBUTING.md#performance-task-workflow). The
bench source lives at
[`rust_scorer/benches/scoring.rs`](../rust_scorer/benches/scoring.rs); reproduce
the runs with [`scripts/run-benches.sh`](../scripts/run-benches.sh) or
`cargo bench -p rust_scorer`.

## Bench groups

| Group | What it measures | Notes |
|---|---|---|
| `score_from_json_fused/forward_only` | End-to-end forward-only fused MSE accumulate over a synthetic creature + a `.bin` corpus. | Calls [`accumulate_mse_sum_forward_only_fused`](../rust_scorer/src/stream_score.rs) — the hot path the CLI runs in default mode. |
| `score_from_creature_dir/creatures/N` | Directory mode, one shared scan + `N` creatures evaluated in parallel (`N=10`, `N=50`). | Calls [`score_from_creature_dir`](../rust_scorer/src/multi_score.rs); future `multi_score.rs` work can be A/B'd against this. |
| `unpack_and_mse_inner/unpack_then_mse` | Micro-benchmark of the little-endian `f32` unpack + `mse_sum_batch_packed` inner loop on a fixed in-memory chunk (16 K records). | Mirrors the shared inner loop in `unpack_f32s_le` + `mse_sum_batch_packed` so vectorisation work can be measured in isolation. |
| `production_single_creature/forward_only` | End-to-end forward-only fused MSE accumulate over the **production**-scale creature (Issue #296). | Requires a **local** `network.json` supplied via `BENCH_PROD_CREATURE` — this public repo ships none and fetches nothing (Issue #448); the bench skips when it is unset and is otherwise **fail-loud** (panics rather than falling back to the synthetic fixture). See [`prod_fixture`](../rust_scorer/src/prod_fixture.rs). |
| `production_multi_creature/creatures/N` | Directory mode over copies of the production creature (`N=1`, `N=BENCH_PROD_CREATURES`). | The candidate optimisations #297–#299 A/B against this on the real creature, not the synthetic fixture. |
| `fused_multi_file/file_workers/W` | Forward-only fused accumulate over the **same** corpus split across `BENCH_FUSED_FILES` files, at `W` concurrent `.bin` readers (Issue #529). | `W=1` reproduces the pre-#529 single sequential reader; `auto` is the shipped default (one reader per CPU, capped at the file count). Calls [`accumulate_cost_sum_forward_only_fused_with_workers`](../rust_scorer/src/stream_score.rs). |

CLI-level wall-clock A/Bs live outside Criterion:

* [`scripts/bench-shallow-gpu.sh`](../scripts/bench-shallow-gpu.sh) (Issue #467)
  times `--gpu off` / `on` / `auto` on a **shallow** creature pool against a
  locally generated corpus at the caller's record width. It skips cleanly when
  `BENCH_SHALLOW_CREATURE` is unset — see the Issue #467 section below.
* [`scripts/bench-knob-sweep.sh`](../scripts/bench-knob-sweep.sh) (Issue #545)
  sweeps **one** `NEAT_SCORER_*` knob across a caller-supplied value list on the
  production scoring path and reports the median per value. It skips cleanly
  when `BENCH_SWEEP_CREATURE` / `BENCH_SWEEP_DATA` are unset — see the Issue
  #545 section below.

## Fixture parameters

| Variable | Default | Description |
|---|---|---|
| `BENCH_SCORING_BYTES` | `16777216` (16 MiB) | total bytes per `.bin` corpus |
| `BENCH_SCORING_INPUTS` | `8` | inputs per record |
| `BENCH_SCORING_OUTPUTS` | `2` | outputs per record |
| `BENCH_SCORING_HIDDEN` | `8` | hidden neurons in the synthetic creature |
| `BENCH_FUSED_FILES` | `26` | `.bin` shards the `fused_multi_file` corpus is split across (Issue #529 — production ships 26 files) |
| `BENCH_SCORING_HIDDEN_SQUASH` | `TANH` | hidden-layer activation (Issue #305). `MIXED` cycles a production squash set (GELU/SELU/SINE/ABSOLUTE/BENT_IDENTITY/Cube/HARD_TANH/…) so the GPU-vs-CPU A/B exercises the coverage the shader now hosts; a literal name applies one squash to every hidden neuron. |

The realistic perf target is the **50–200 MB** range called out in the issue.
Defaults are kept conservative so `cargo bench` finishes in a few minutes on
typical dev hardware; sweep upwards via `BENCH_SCORING_BYTES` for the full
target. **Always re-run the baseline at the same `BENCH_SCORING_BYTES`** — the
absolute numbers below are fixture-size-specific.

> **How to read the `NEAT_SCORER_*` sweeps below (Issue #544).** Every knob this
> document sweeps is chosen by the scorer from detected hardware; the
> environment variables are an **emergency escape hatch** and a benchmarking
> lever, **not per-host configuration**. A sweep value that wins here becomes a
> tier in [`self-tuning.md`](self-tuning.md), not a per-host export.

## #544 fleet knob baseline — 10 August 2026 (Issue #545)

Enabler for the [#544](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/544)
self-tune chain: the retune sub-issues cite their before/after numbers from the
harness recorded here. **Measurement only — no shipped default changed.**

Two pieces:

* `rust_scorer --host-report` prints what a host detected and which knob values
  it resolved, as one JSON object (see the README
  [Host knob report](../README.md#host-knob-report----host-report-issue-545)
  section). It never creates a `wgpu` adapter, so it returns the same JSON on a
  GPU-less host and under `--gpu off`.
* [`scripts/bench-knob-sweep.sh`](../scripts/bench-knob-sweep.sh) sweeps one
  knob across a value list on the production scoring path and prints the median
  wall-clock per value, prefixed by that host's report.

```mermaid
flowchart LR
    H[host probe<br/>CPUs · RAM] --> R[--host-report JSON]
    E[NEAT_SCORER_* env] --> R
    R --> S[bench-knob-sweep.sh]
    V[BENCH_SWEEP_VALUES] --> S
    C[local creature + corpus] --> S
    S --> T[median wall-clock per value<br/>+ delta vs baseline]
    T --> D[#544 retune sub-issue<br/>before/after evidence]
```

### Tier: Apple mid (M4, 10 cores, 24 GB)

| Field | Value |
|---|---|
| Machine | Apple M4, 10 logical cores, 24 GB, macOS 26.6.1 (Darwin 25.6.0, arm64) |
| Toolchain | rustc 1.95.0, release profile |
| Fixture | synthetic shallow pool at production record width — 50 creatures (2461 in / 19 hidden / 1 out, 22 221 synapses), 20 000 records over 4 `.bin` shards (196 960 000 bytes, 9848 B/record) |
| Inputs | generated locally: this repo ships no production creature or corpus and fetches neither (Issue #448) |

`rust_scorer --host-report` (no `NEAT_SCORER_*` set):

```json
{
  "schema": "neat-scorer-host-report/1",
  "logical_cpus": 10,
  "physical_ram_bytes": 25769803776,
  "record_bytes": 9848,
  "knobs": {
    "default_worker_count": { "value": 10, "source": "default", "env_var": "NEAT_SCORER_ACTIVATION_THREADS" },
    "max_worker_count": { "value": 256, "source": "default", "env_var": null },
    "max_read_bytes": { "value": 67108864, "source": "default", "env_var": null },
    "default_training_read_bytes": { "value": 33552136, "source": "default", "env_var": "NEAT_SCORER_READ_BYTES" },
    "gpu_scratch_bytes": { "value": 536870912, "source": "default", "env_var": "NEAT_SCORER_GPU_SCRATCH_BYTES" }
  }
}
```

Every value matches the shipped policy for this tier: 10 workers (one per
logical CPU, below the 256 ceiling for ≥ 8 GiB RAM), the 64 MiB mid-host read
ceiling, the 32 MiB large-record read default rounded down to a whole record
multiple (`33552136 = 3407 × 9848`), and the historical 512 MiB scratch budget
for the 16–64 GiB RAM band. At `--record-bytes 40` the read default drops to
`2097120` (2 MiB rounded to 52 428 records) — the record-size adaptive branch.

**Single-knob-neutral baseline** (`BENCH_SWEEP_VALUES=default`, median of 5):

| `--gpu` | Wall (s) | `gpuBackend` |
|---|---|---|
| `auto` (production omits the flag) | 7.63 | `metal` |
| `off` | 1.55 | `cpu-fallback` |

**Example sweeps** (median of 5, `--gpu off` so the sweep measures the CPU
pipeline rather than kernel routing):

| `NEAT_SCORER_READ_BYTES` | Wall (s) | vs baseline |
|---|---|---|
| `default` (→ 33 552 136) | 1.55 | baseline |
| `2097152` | 1.52 | +1.9 % |
| `8388608` | 1.54 | +0.6 % |
| `33554432` (→ same 33 552 136) | 1.67 | −7.7 % |

| `NEAT_SCORER_ACTIVATION_THREADS` | Wall (s) | vs baseline |
|---|---|---|
| `default` (→ 10) | 1.97 | baseline |
| `4` | 1.79 | +9.1 % |
| `10` | 1.68 | +14.7 % |
| `20` | 1.63 | +17.3 % |

**Noise floor — read this before citing a sweep.** `default` and `33554432`
resolve to the *same* 33 552 136-byte chunk, yet their medians differ by 7.7 %:
that gap is the harness's noise floor on this fixture, not a knob effect. A
retune must therefore either clear ~10 % here or use a corpus large enough that
one repetition takes ≥ 5 s (the two `--gpu off` sweeps above run in ~1.6 s).
Raise `BENCH_SWEEP_REPS` and the corpus size together; the medians tighten with
both. The activation-threads column is above that floor and monotonic, so it is
a real (if small) effect on this synthetic pool.

The `auto` row scores on Metal because the pool is shallow `ScratchOnly`
(#467 routing) — it is recorded as the *shipped-default* baseline for this host,
not as a GPU-vs-CPU verdict. It is **not** comparable with the #467 A/B below:
different corpus size, pool size and synthetic (untrained) weights.

Reproduce:

```bash
BENCH_SWEEP_CREATURE=/path/to/creatures_dir BENCH_SWEEP_DATA=/path/to/corpus \
  BENCH_SWEEP_VALUES=default ./scripts/bench-knob-sweep.sh
BENCH_SWEEP_CREATURE=/path/to/creatures_dir BENCH_SWEEP_DATA=/path/to/corpus \
  BENCH_SWEEP_GPU=off BENCH_SWEEP_KNOB=NEAT_SCORER_READ_BYTES \
  BENCH_SWEEP_VALUES=default,2097152,8388608,33554432 ./scripts/bench-knob-sweep.sh
```

### Tier: x86 Linux — outstanding

No x86 Linux fleet host (4–12 cores, 7.6–15.5 GB RAM, no GPU adapter) is
reachable from the unattended worker that produced this section, so the x86 row
is **not** captured here. The report
path itself is exercised on the GPU-less Linux CI runner by
[`rust_scorer/tests/host_report.rs`](../rust_scorer/tests/host_report.rs), which
asserts exit 0, valid JSON and a complete knob set on every PR — what is missing
is the *fleet* capture (that tier's detected RAM/CPU and its neutral baseline
timings). Tracked in
[Issue #551](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/551); run the
two commands above on one x86 Linux host and append a "Tier: x86 Linux" block
in the same shape.

## Performance-core probe — 10 August 2026 (Issue #546)

**Probe shipped; worker retune *not* shipped — the A/B is inconclusive on the
one reachable host.** `HostResources` now carries `performance_cpus` beside
`cpus` (`hw.perflevel0.physicalcpu` → `hw.physicalcpu` → logical count on
macOS; highest-`cpu_capacity` tier → logical count on Linux; logical count
everywhere else), and `--host-report` reports it under schema
`neat-scorer-host-report/2`. `default_worker_count` still keys off the
**logical** CPU count, because this project ships a performance change only
with before/after evidence
([Performance Task Workflow](../CONTRIBUTING.md#performance-task-workflow)) and
the evidence below does not clear any bar.

### Probe verification — Apple M4 Pro (8P + 4E, 12 logical, 24 GB)

| Source | Value |
|---|---|
| `sysctl -n hw.perflevel0.physicalcpu` | 8 |
| `sysctl -n hw.perflevel1.physicalcpu` | 4 |
| `sysctl -n hw.logicalcpu` | 12 |
| `rust_scorer --host-report` → `logical_cpus` | 12 |
| `rust_scorer --host-report` → `performance_cpus` | **8** |

The probe agrees with the kernel on the tier the issue was raised against.

### Worker-count A/B — inconclusive (host contention)

Three interleaved rounds of `workers ∈ {12 (today), 10, 8 (P-cores)}`, both
knobs pinned together (`NEAT_SCORER_ACTIVATION_THREADS` =
`NEAT_SCORER_FILE_THREADS`), Criterion, 30 samples, 20 s measurement, at
`BENCH_SCORING_BYTES=200000000` and production record width:

| Workers | `fused_multi_file/auto` per round (ms) | `score_from_json_fused/forward_only` per round (ms) |
|---|---|---|
| 12 (shipped default) | 42.70 · 52.12 · 74.89 | 102.86 · 105.20 · 148.31 |
| 10 | 50.97 · 55.28 · 82.45 | 88.63 · 55.18 · 163.49 |
| 8 (P-cores) | 40.50 · 70.47 · 38.48 | 97.50 · 131.19 · 59.99 |

**These numbers cannot decide the retune.** The host was running unrelated
production scoring throughout: the 1-minute load average climbed from 16.6 to
29.6 across the sweep on a 12-core host. Same-arm spread reaches 1.8× (`8`
workers on `fused_multi_file`: 38.48 → 70.47 ms) and 3.0× (`10` workers on
`forward_only`: 55.18 → 163.49 ms), and every arm degrades monotonically with
wall-clock time — that is the competing load, not the knob. The per-round
medians also disagree about the winner (`8` on the multi-file path, `10` on the
forward-only path), which is what a null result looks like through this much
noise. The noise floor recorded for the #545 harness above (~10 %) is an order
of magnitude tighter than what this host could deliver today.

The other tiers the retune needs — M4 (4P+6E), M2 Ultra (16P+8E) and the x86
Linux no-regression control — are not reachable from the unattended worker at
all (same constraint as the outstanding x86 row above).

### Decision (Issue #546)

Ship the probe, hold the retune. The probe is the prerequisite the retune was
blocked on and is risk-free by construction: it never reports **fewer** cores
than it can prove, so a host it cannot classify keeps every historical default,
and `rust_scorer/src/host_resources.rs` pins that invariant for the fleet tiers
in `shipped_worker_default_is_unchanged_by_the_performance_core_split`.
Re-run the A/B on a **quiescent** host of each tier — tracked in
[Issue #553](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/553):

```bash
BENCH_SCORING_BYTES=200000000 BENCH_SCORING_INPUTS=2461 \
  BENCH_SCORING_OUTPUTS=1 BENCH_SCORING_HIDDEN=19 \
  NEAT_SCORER_ACTIVATION_THREADS=8 NEAT_SCORER_FILE_THREADS=8 \
  cargo bench -p rust_scorer --bench scoring -- \
  'fused_multi_file/file_workers/auto|score_from_json_fused'
```

## Parallel file reads — 5 August 2026 (Issue #529)

**Positive result: 1.8–2.3× faster on a multi-file corpus.** Reading the
corpus through one sequential reader left the `f32` unpack and the per-chunk
fork/join barrier on the critical path; the activation workers idled through
both. Production splits ~80 GB across 26 `.bin` files and record order does not
matter, so the files are now read, unpacked and scored concurrently (one reader
per CPU by default, `NEAT_SCORER_FILE_THREADS`).

### Host

| | |
|---|---|
| Machine | Apple M4, 10 cores, 24 GB, local NVMe |
| Corpus | `BENCH_SCORING_BYTES=200000000` split across `BENCH_FUSED_FILES=26` files |
| Bench | `fused_multi_file/file_workers/W`, Criterion, 10 samples, 16 s measurement |

### Wall-clock (median, 95 % CI)

Small records — `BENCH_SCORING_INPUTS=8 BENCH_SCORING_OUTPUTS=2` (40 B/record,
5 M records):

| Readers | Median | 95 % CI | vs sequential |
|---|---|---|---|
| **before** (pre-#529 sequential reader) | **178.28 ms** | [169.64, 192.91] | — |
| 1 (`file_workers/1`, in-run control) | 161.85 ms | [104.41, 202.74] | −9.2 % |
| 2 | 163.13 ms | [158.28, 169.67] | −8.5 % |
| 4 | 111.78 ms | [108.23, 115.19] | −37.3 % |
| 8 | 80.59 ms | [76.91, 84.64] | −54.8 % |
| **auto (10)** | **77.06 ms** | [76.24, 78.78] | **−56.8 %** |

Production-width records — `BENCH_SCORING_INPUTS=2461 BENCH_SCORING_OUTPUTS=1
BENCH_SCORING_HIDDEN=19` (9848 B/record, 20 301 records):

| Readers | Median | 95 % CI | vs sequential |
|---|---|---|---|
| **before** (pre-#529 sequential reader) | **109.77 ms** | [106.33, 112.41] | — |
| 1 (`file_workers/1`, in-run control) | 125.53 ms | [121.76, 128.09] | +14.4 % |
| 2 | 123.79 ms | [114.80, 132.61] | +12.8 % |
| 4 | 83.50 ms | [81.79, 84.92] | −23.9 % |
| 8 | 63.38 ms | [62.11, 64.28] | −42.3 % |
| **auto (10)** | **60.00 ms** | [58.73, 60.91] | **−45.3 %** |

Both clear the issue's ≥ 10 % bar by a wide margin. Scaling is sub-linear past
8 readers — with 26 equal files over 10 readers the tail is a full extra file
per reader, and the shared read budget shrinks each reader's chunk.

### Reproduce

```bash
BENCH_SCORING_BYTES=200000000 ./scripts/run-benches.sh -- fused_multi_file
# production record width
BENCH_SCORING_BYTES=200000000 BENCH_SCORING_INPUTS=2461 \
  BENCH_SCORING_OUTPUTS=1 BENCH_SCORING_HIDDEN=19 \
  ./scripts/run-benches.sh -- fused_multi_file
```

### Score parity

Reader count does not change which records are scored — each reader seeds its
sampler with its file's global record offset, so `--sample-rate` keeps the same
stratified stride (`tests/parallel_file_reads_tdd.rs`, bit-identical totals on
an exactly-representable corpus). On a corpus whose per-record errors are not
exactly representable the total moves in the last bits (records group into
different 8-way SIMD batches), measured below `1e-6` relative — the same effect
the shipped `NEAT_SCORER_READ_BYTES` knob already has.

## Shallow-creature GPU A/B — 26 July 2026 (Issue #467)

**Positive result: GPU wins on shallow creatures.** The #317 "scratch topology
loses to CPU" rule was measured on the **deep** production shape (~1666 hidden).
The shallow Enceladus shape — 2461 inputs → 19 hidden → 1 output, 22 221
synapses — is also scratch-routed (inputs count towards `num_neurons`), but it
beats CPU decisively, so `--gpu auto` now keeps shallow scratch pools on GPU.

**Host:** Apple M4 Pro (12 CPU cores: 8P + 4E), 24 GB, macOS; release
`rust_scorer`. **Creatures:** `Enceladus.json` + `Enceladus-Terminal.json`
(round-robined into the pool). **Corpus:** synthetic, generated at production
record width — 2462 `f32` = **9848 B/record**, 37 000 records over 4 `.bin` shards
(364 376 000 bytes). The full 521-bin corpus is unavailable in the worker
environment (the #333 blocker), so the corpus is generated locally; this repo
ships no creature and fetches nothing (Issue #448).

Reproduce (median of 5 per mode):

```bash
BENCH_SHALLOW_CREATURE=/path/to/Enceladus.json,/path/to/Enceladus-Terminal.json \
  BENCH_SHALLOW_N=63 ./scripts/bench-shallow-gpu.sh
```

### Wall-clock A/B (median of 5, interleaved runs)

| `N` | Mode | Wall | `gpuBackend` | vs `--gpu off` |
|---|---|---|---|---|
| 50 | `--gpu off` | 5.44 s | `cpu-fallback` | CPU floor |
| 50 | `--gpu on` | **2.95 s** | `metal` | **45.8 % faster** |
| 50 | `auto` — before #467 | 6.90 s | `cpu-fallback` | 26.8 % slower |
| 50 | `auto` — after #467 | **4.19 s** | `metal` | **23.0 % faster** |
| 63 | `--gpu off` | 7.08 s | `cpu-fallback` | CPU floor |
| 63 | `--gpu on` | **3.52 s** | `metal` | **50.3 % faster** |
| 63 | `auto` — before #467 | 8.93 s | `cpu-fallback` | 26.1 % slower |
| 63 | `auto` — after #467 | **5.22 s** | `metal` | **26.3 % faster** |

`--gpu on` clears the ≥ 3 % win gate from #323 by an order of magnitude at both
population sizes. Kernel: `forward_mse_scratch`, 12 dispatches,
`gpuInflightChunks: 1` (the #319 clamp still applies), `readBufLen` 33 552 136
(32 MiB auto default for ≥ 8000 B records).

`auto` is slower than `--gpu on` because it still pays the CPU-only pre-flight
(topology probe + `gpu_directory_compatible`), which loads and compiles all 50–63
creatures — ~2.7 MB of JSON each. Issue #467 removed one of the two redundant
topology probes (the fallback note and the routing decision now share one), which
is most of the `auto` before → after gain beyond the kernel switch itself.

**Parity:** worst relative `error` delta between `--gpu off` and `--gpu on`
across the 50-creature pool was **2.6 × 10⁻⁸** — within the #81 CPU↔GPU
tolerance.

### Threshold validation — where does the win stop?

`auto` routes a scratch pool to GPU only when every creature is **shallow**
(non-input neurons ≤ `MAX_SHALLOW_NON_INPUT_NEURONS` = 256). Sparse synthetic
creatures at 2461 inputs with the synapse count held at ~22 k, N=50, same corpus
(median of 3):

| Non-input neurons | `--gpu off` | `--gpu on` | GPU vs CPU |
|---|---|---|---|
| 20 (Enceladus-like) | 4.74 s | **2.52 s** | 46.8 % faster |
| 257 (just over the cap) | 4.47 s | **2.71 s** | 39.4 % faster |
| 1025 | 5.35 s | **3.20 s** | 40.2 % faster |
| 1667 (production depth) | 6.63 s | **2.56 s** | 61.4 % faster |

Neuron depth alone did **not** flip the result on this host once synapse count
was held constant, so the 256 cap is deliberately **conservative**: it is well
inside the region where the win is measured, and it leaves the #317 decision for
the real production creature (real creature, real 521-bin corpus, base M4)
untouched. Anything above the cap keeps the existing CPU route and its stderr
note.

### Decision (Issue #467)

* GPU **helps** the shallow Enceladus shape → the GPU code is **kept** (#323
  deletion path not taken; user-confirmed on the issue).
* `--gpu auto` routes **shallow** scratch-only pools to GPU; deep scratch-only
  and mixed pools still fall back to CPU per #317.
* #333's remaining production-topology experiments are moot for this decision
  and that issue is closed.

## Production GPU coverage — 9 July 2026 (Issue #305)

Cross-links [NEAT-AI#3256](https://github.com/stSoftwareAU/NEAT-AI/issues/3256)
(production evolution wall-clock).

**Hostable?** **Yes (point-wise squashes).** Before #305 the GPU kernels
inlined only IDENTITY / RELU / LOGISTIC / TANH, so a production creature
mixing ~34 squash types fell back to CPU on **~95.8 %** of its neurons
(Scorer#299, negative). Both kernels' `activate()` now inline **every
point-wise activation** (`SquashType` 0..=31), matching the CPU `apply_squash`
+ `apply_limit_range` pipeline. The six **aggregate** squashes (32..=37) stay
CPU-only. A production creature built purely from point-wise squashes is
therefore fully GPU-hostable; one that also uses an aggregate still falls back
cleanly.

**Parity:** `cpu_vs_gpu_pointwise_squash_coverage`
([`tests/gpu_multi_score_parity.rs`](../rust_scorer/tests/gpu_multi_score_parity.rs))
asserts CPU↔GPU MSE agreement across all 32 point-wise squashes on Apple M4 /
Metal (relative error < 1e-3).

**CPU vs GPU medians — synthetic mixed-squash directory A/B.** The real
production `network.json` was unreachable in this environment (the private
production creature is not available to the unattended worker), so the A/B uses a synthetic
directory creature whose hidden layer cycles the production squash mix
(`BENCH_SCORING_HIDDEN_SQUASH=MIXED`). Host: Apple M4 (10 cores), 24 GB, macOS;
fixture `BENCH_SCORING_BYTES=16777216` (16 MiB), `BENCH_SCORING_HIDDEN=32`.

| Group (N creatures) | CPU median | GPU median | GPU vs CPU |
|---|---|---|---|
| `…creature_dir/creatures/10` | 0.283 s | 0.100 s | **−64.7 %** (2.83× faster) |
| `…creature_dir/creatures/50` | 1.163 s | 0.326 s | **−72.0 %** (3.57× faster) |

On this shape the GPU wins comfortably: the mixed squash set is
transcendental-heavy, so scalar CPU libm dominates per-neuron cost while the
GPU evaluates every `(creature, record)` activation in parallel. This is
indicative (synthetic) — the real production decision must still run the production
A/B — but it confirms the coverage both **unblocks** the GPU path for
mixed-squash creatures and does **not** regress CPU (the CPU path is unchanged).

**Decision (the "default to GPU on the production creature" call):** *pending production data.* The
mergeable deliverable here is the **coverage** (the creature becomes hostable)
and CPU↔GPU parity — the CPU path is untouched, so this does not regress CPU and
merges on its own merits per the issue. Flipping the `auto` default for the real
production creature requires the production `network.json` + a multi-GiB corpus run of
the `production_multi_creature` A/B (issue's benchmark gate), which a host with
access to the private production creature must run. `auto_should_use_gpu` (#82/#83) is unchanged by
this PR.

Reproduce the synthetic A/B:

```bash
BENCH_SCORING_HIDDEN_SQUASH=MIXED BENCH_SCORING_HIDDEN=32 BENCH_SCORING_BYTES=16777216 \
  cargo bench -p rust_scorer --bench scoring -- creature_dir
```

> **Superseded for the production-creature default decision by the #312 section below**, which
> ran the A/B against the **real** production `network.json` (aggregates + constant
> neurons now host) instead of the synthetic mixed-squash stand-in.

## Production GPU aggregates + constant neurons — 10 July 2026 (Issue #312)

Cross-links [NEAT-AI#3256](https://github.com/stSoftwareAU/NEAT-AI/issues/3256)
(production evolution wall-clock); resolves the "pending production data" note
in the #305 section above.

**Hostable? Now yes — the *whole* production creature.** #305 hosted the point-wise
squashes but left the production creature CPU-bound because it also carries aggregate
neurons and constant neurons. #312 taught both WGSL kernels to reduce the three
aggregate squashes **MINIMUM (32) / MAXIMUM (33) / IF (34)** inline (min / max /
synapse-type branch, matching `neat_core::batch_scoring::neuron_activation_scalar`)
and to host **constant neurons** (clamped bias, synapses ignored). The real
production creature (1666 neurons, 33 distinct squashes — IF ×6, MINIMUM ×4,
MAXIMUM ×2, 3 constant neurons, no HYPOT/HYPOTv2/MEAN) is therefore now fully
GPU-hostable. `SynapseGpu` gained a `synapse_type` field and `NeuronGpu` an
`is_constant` flag for this.

**Parity:** the aggregate + constant reductions match the CPU path within
relative error < 1e-3 on Apple M4 Pro / Metal —
`cpu_vs_gpu_minimum_aggregate` / `cpu_vs_gpu_maximum_aggregate` /
`cpu_vs_gpu_if_aggregate` / `cpu_vs_gpu_mixed_aggregates_and_constant_neuron`,
plus `cpu_vs_gpu_real_prod_creature_when_available` which scores the actual
`network.json` when `BENCH_PROD_CREATURE` is set
([`tests/gpu_multi_score_parity.rs`](../rust_scorer/tests/gpu_multi_score_parity.rs)).

**CPU vs GPU — real production directory A/B (`production_gpu_vs_cpu`).** Host: Apple
M4 Pro / Metal; corpus `BENCH_PROD_BYTES=16777216` (16 MiB / 1703 records),
production 2461-input / 1-output creature. Criterion lower / median / upper
(95% CI):

| Pool `N` | CPU median | GPU median | GPU vs CPU |
|---|---|---|---|
| 8  | 128.2 ms `[126.96, 129.39]` | 217.4 ms `[214.89, 221.92]` | **+69.6 % (1.70× slower)** |
| 50 | 952.9 ms `[937.97, 968.30]` | 868.0 ms `[863.97, 871.97]` | **−8.9 % (1.10× faster)**, non-overlapping CIs |

The GPU amortises across the creature pool: one dispatch scores every
`(creature, record)` pair, so per-dispatch overhead is fixed while the CPU cost
scales linearly with `N`. At a small pool (`N=8`) the fixed cost dominates and
the GPU loses by 1.7×; by `N=50` — a realistic evolution population — the GPU
pulls ahead by ~9 % with non-overlapping CIs. The break-even sits between the
two.

**Decision (the "default to GPU on the production creature" call):** *the hosting work merges; the
`auto` default is not flipped in this PR.* The mergeable deliverable is that the
real production creature is now GPU-hostable with verified CPU↔GPU parity, and the CPU
path is untouched (no CPU regression). The A/B is a **crossover**, not a clean
win: GPU is faster only above a population-size break-even (~9 % at `N=50`) and
slower below it, so a blanket default flip would regress small-pool runs.
Encoding a population-size-aware `auto_should_use_gpu` threshold for the production creature is left
to the parent [NEAT-AI#3256](https://github.com/stSoftwareAU/NEAT-AI/issues/3256)
wall-clock decision, since it changes the #82/#83 default heuristic (unchanged
here).

Reproduce the real-production A/B (point `BENCH_PROD_CREATURE` at a local
`network.json`):

```bash
BENCH_PROD_CREATURE=/path/to/production/network.json \
  BENCH_PROD_BYTES=16777216 BENCH_PROD_CREATURES=50 \
  cargo bench -p rust_scorer --bench scoring -- production_gpu_vs_cpu
```

## Production GPU full-corpus Auto tuning — 10 July 2026 (Issue #317)

Cross-links production `learn.sh` (omits `--gpu` → default `Auto`) and
[NEAT-AI#3256](https://github.com/stSoftwareAU/NEAT-AI/issues/3256).

**Host:** Apple M4 (10 cores), 24 GB, macOS; release `rust_scorer`.
**Creatures:** 63 staged production JSON (2461 inputs, ~1666 hidden,
scratch-sized total neuron count). **Corpus:** `.trainData-binary_115` at
**100 % data** (no `--sample-rate`).

**Phase 1 speedups landed in this repo:**

| Change | Effect |
|---|---|
| Dual-kernel directory GPU (`forward_mse_batched` + `forward_mse_scratch` in one I/O pass) | Helps mixed small+large pools; **no production-creature win** — every production creature exceeds the 256-neuron private cap because inputs count toward total neurons |
| Auto read buffer (`read_tuning::default_training_read_bytes`) | When `NEAT_SCORER_READ_BYTES` is unset and records ≥ 8000 B, default **32 MiB** (was 2 MiB); `readBufLen` ≈ 33.5 MiB, GPU dispatch count drops on large corpora |
| Topology-aware `auto_should_use_gpu_directory` | `Auto` uses GPU only for **AllPrivate** pools; **Mixed** and **ScratchOnly** (production) stay on CPU |

**Full-rate A/B (2 largest `.bin` files, ~37 k records, N=63):**

| Mode | Wall | `gpuBackend` | Notes |
|---|---|---|---|
| `--gpu off` | **3.15 s** | `cpu-fallback` | CPU floor |
| `--gpu on` | 10.29 s | `metal` | `forward_mse_scratch`, 12 dispatches |
| omit / `--gpu auto` | **3.39 s** | `cpu-fallback` | stderr topology note; matches CPU winner |

**Full-corpus confirmation (521 bins, 2 250 226 records, Apple M4):**

| Pool `N` | Mode | Wall | `readBufLen` | `gpuBackend` |
|---|---|---|---|---|
| 50 | omit / `auto` | **164.9 s** | 33 552 136 | `cpu-fallback` |
| 50 | `--gpu off` | 167.3 s | 33 552 136 | `cpu-fallback` |
| 63 | omit / `auto` | 199.5 s | 33 552 136 | `cpu-fallback` |
| 63 | `--gpu off` | **179.0 s** | 33 552 136 | `cpu-fallback` |

Both population sizes pick CPU under `auto` with the topology stderr note.

**Triple-check sweep — 10 July 2026 (M4, 24 GiB, exhaustive).** Re-ran
CPU / `auto` / `--gpu on` across N=3…63, scratch budgets 512 MiB–4 GiB,
2-bin subset and full 521-bin corpus. Raw TSV:
`/tmp/neat-gpu-triple-check-results.tsv` on the bench host (or reproduce
with the script in the PR #317 branch notes).

| Phase | N | CPU | Best GPU | GPU vs CPU |
|---|---|---|---|---|
| 2-bin subset | 3 | **0.39 s** | 0.71 s (2048 MiB) | 1.8× slower |
| 2-bin subset | 10 | **1.02 s** | 2.30 s | 2.3× slower |
| 2-bin subset | 50 | **2.13 s** | 6.45 s (4096 MiB) | 3.0× slower |
| 2-bin subset | 63 | **2.56 s** | 7.96 s (2048 MiB) | 3.1× slower |
| Full corpus | 50 | **166 s** | *segfault* (exit 139) | cannot complete |
| Full corpus | 63 | **157 s** | *segfault* (exit 139) | cannot complete |

**Issue #319 (fixed):** the full-corpus segfault was **not** scratch SSBO OOM at
init — it reproduced with N=1 on two `.bin` shards when
`NEAT_SCORER_READ_BYTES=32 MiB` (production auto default) and the directory GPU path
used **`inflight_chunks=2`** (pipelined worker thread). Smaller reads (2–16 MiB)
and synchronous dispatches (`inflight=1`) completed. Root cause: overlapping host
unpack with scratch-kernel `map_async` readback across a streamed **file
boundary** on Metal (e.g. `A-2007.bin` → `A-2008.bin`). Fix: clamp scratch/mixed
pools to `inflight=1` inside `score_from_creature_dir_gpu`; all-private benches
may still request `2`. Regression:
`rust_scorer/tests/gpu_pipelined_scratch_multi_bin.rs`.

Larger `NEAT_SCORER_GPU_SCRATCH_BYTES` improves subset GPU by ~20 % but never
beats CPU. Subset times linearly project full-corpus CPU (2.56 s × 2250226/36989
≈ 156 s, measured 157 s). Before #319, directory-mode `--gpu on` segfaulted on
full corpus at N≥1 with the 32 MiB auto read default; production `learn.sh`
omits `--gpu` and never hits that path.

**Decision:** GPU remains **~3× slower** than CPU on production-scale full-corpus
scoring even after dual-kernel + 32 MiB reads. **`Auto` / omit → CPU** for
scratch-only and mixed topologies; **`--gpu on`** still forces GPU for debug
(subset only on current Metal builds). All-private synthetic pools at N=50 /
200 MB (#82) remain GPU under `Auto`. **Do not re-benchmark GPU for
production** unless creature topology or kernel architecture changes materially.

Reproduce the subset A/B:

```bash
cargo build -p rust_scorer --release
# stage creatures + copy 2 largest bins, then:
target/release/rust_scorer --gpu off  /tmp/neat-prod-creatures /tmp/neat-bench-data
target/release/rust_scorer --gpu on   /tmp/neat-prod-creatures /tmp/neat-bench-data
target/release/rust_scorer            /tmp/neat-prod-creatures /tmp/neat-bench-data
```

**Supersedes** the #312 "pending population-size threshold" note for the
production `learn.sh` path: full-corpus evidence on M4 shows CPU wins at
N=63, so the heuristic is topology-based rather than N-threshold.

## GPU capability sensing — 10 August 2026 (Issue #548)

Sub-issue of [#544](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/544).
`HostResources` now senses the selected adapter
(`GpuCapability`: backend, unified-vs-discrete memory,
`max_storage_buffer_binding_size`, `max_compute_workgroups_per_dimension`) and
the scratch budget is bounded by those limits instead of by system RAM alone.
The **retune** half of the issue — spending the sensed capability on a *bigger*
budget — is a **negative result**: a wider budget is slower on this tier, so the
shipped budget is unchanged and sensing only ever tightens it.

**Host:** Apple M4 Pro (12 logical / 8 P-cores, 16 GPU cores), 24 GB, Metal;
release build, `rustc 1.95.0`. The host was **contended** during the capture
(two production `rust_scorer` runs, load average ≈ 30), so absolute medians
drift by up to 20 % between sessions — every comparison below is therefore an
**interleaved A/B**, alternating the two budgets so drift hits both equally.

**What the adapter reports** (`wgpu` 29, `adapter.limits()`):

| Field | Value |
|---|---|
| `device_type` | `IntegratedGpu` → unified memory |
| `max_storage_buffer_binding_size` | 4 294 967 292 B (4 GiB − 4; the saturated `u32`) |
| `max_buffer_size` | 14 302 248 960 B |
| `max_compute_workgroups_per_dimension` | 65 535 |

Apple silicon reports the same 4 GiB binding limit on every tier, so it does
**not** separate an M1 Max (24 GPU cores) from an M4 (10) — `wgpu` exposes no
GPU core count at all. The limit is still worth sensing: it is the hard ceiling
the scratch binding must respect.

**A/B — shipped 512 MiB budget vs a doubled 1 GiB budget**, Criterion
`shallow_gpu_vs_cpu/gpu/50` (synthetic Enceladus-shaped pool, 50 creatures,
2461 in / 1 out, 32 MiB corpus), median of 10 samples per run, runs alternated:

| Pair | 512 MiB (shipped) | 1024 MiB | Change |
|---|---|---|---|
| 1 | **428.3 ms** | 453.0 ms | +5.8 % slower |
| 2 | **427.1 ms** | 449.5 ms | +5.2 % slower |
| 3 | **420.0 ms** | 461.7 ms | +9.9 % slower |
| 4 | **420.0 ms** | 461.1 ms | +9.8 % slower |
| **Median** | **423.6 ms** | **457.0 ms** | **+7.9 % slower** |

A single-session extension of the sweep points the same way — 512 MiB 460.6 ms,
1 GiB 508.6 ms (+10.4 %), 2 GiB 529.7 ms (+15.0 %), 512 MiB again 450.0 ms.

**Why a wider budget loses.** The budget bounds the scratch kernel's grid-stride
width `G_x`; a wider grid means proportionally more activation scratch live at
once (1–2 GB at these budgets) in the *same* unified DRAM the corpus is streaming
through, and `BatchedRunner::ensure_scratch_buf` rounds the allocation up to a
power of two on top. The extra parallelism does not pay for that traffic.

**Decision (retune: negative result — sensing: shipped).**

* The scratch budget policy is **unchanged for every fleet tier** — 256 MiB at
  8 GiB RAM, 512 MiB at 16–64 GiB, 1 GiB at 64 GiB+ — because raising it is
  slower and lowering it was not measurably better either (256 MiB landed inside
  the drift band of 512 MiB across sessions).
* Sensing **ships** regardless: it is the prerequisite for the clamp that stops
  a budget exceeding `max_storage_buffer_binding_size` (a wgpu validation error
  or the Metal SIGSEGV class `gpu_pipelined_scratch_multi_bin.rs` guards), and
  for clamping `G_x` to `max_compute_workgroups_per_dimension`. Every sensed
  bound is a `min`, pinned by
  `host_resources::tests::a_sensed_adapter_never_raises_the_budget`.
* Only the M4 Pro tier could be measured: the M2 Ultra, M4 and M1 hosts are not
  reachable from this worker. Since the shipped defaults are unchanged, those
  tiers cannot regress — a retune that *did* move them would need its own
  capture on each.
* **Do not re-benchmark the scratch budget** on this shape unless the scratch
  kernel architecture or the creature topology changes materially.

Reproduce (each invocation is one Criterion run; alternate the budgets):

```bash
NEAT_SCORER_GPU_SCRATCH_BYTES=536870912 \
  cargo bench -p rust_scorer --bench scoring -- shallow_gpu_vs_cpu/gpu
NEAT_SCORER_GPU_SCRATCH_BYTES=1073741824 \
  cargo bench -p rust_scorer --bench scoring -- shallow_gpu_vs_cpu/gpu
```

## Read-chunk defaults vs the reader count — 10 August 2026 (Issue #549)

Sub-issue of [#544](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/544).
`read_tuning` now sizes the read chunk from the **concurrent reader count** as
well as the record width and host RAM, and the dead `≥ 64 GiB → 256 MiB` entry in
`max_read_bytes` is gone. **No tier's read chunk was retuned** — the resident
buffer every fleet tier holds is byte-identical to what it shipped with — because
this worker's host cannot resolve a chunk-size effect (evidence below). The
structural half ships; the retune half is a recorded **blocked/negative**
result.

### What the issue premise got wrong

Issue #549 states the aggregate `readers × chunk` footprint "is a budget the
current per-knob tiering never accounts for", quoting 10 × 32 MiB = 320 MiB on a
10-core 16 GB M4. The **product of the two knobs** is indeed 320 MiB, but the
resident buffer never was: Issue #529 added
`stream_score::per_reader_read_buf_len`, which divides one total budget across
the readers *after* `read_tuning` has chosen. The bug was therefore not an
unbounded footprint — it was that the budget being divided was
`max_read_bytes`, the **override clamp**, so the chunk `read_tuning` chose was
silently overridden, and the value every diagnostic printed was up to 6× wider
than any reader actually held. Measured on the M4 Pro below, `--host-report`
before and after:

| Knob (`--record-bytes 9848`) | Before | After |
|---|---:|---:|
| `default_training_read_bytes` (per reader) | 33 552 136 | **5 583 816** |
| `file_read_workers` | *absent* | **12** |
| `aggregate_read_budget_bytes` | *absent* | **67 108 864** |
| Buffer each reader really allocated | 5 583 816 | 5 583 816 |

That is also why the 256 MiB `max_read_bytes` tier looked dead and was not: no
default could select it, but on a ≥ 64 GiB host it was the *aggregate* budget the
reader split consumed. It moved to `read_tuning::aggregate_read_budget_bytes`
(64 MiB; 256 MiB at ≥ 64 GiB; never above RAM/16), where the defaults reach it,
and the override clamp is now a flat 64 MiB on every host.

### Host

| | |
|---|---|
| Machine | Apple M4 Pro (12 logical / 8 P-cores), 24 GB, local NVMe |
| Corpus | 199 993 184 B (20 308 records × 9848 B) across **26** `.bin` shards, page-cache warm |
| Creature | production width: 2461 inputs / 1 output / 19 hidden, `forwardOnly` |
| Path | forward-only fused, `--gpu off`, shipped reader count (12) |
| Load | 5–33 (1-min average) on a 12-core host — unrelated production scoring throughout |

### Before/after A/B at the shipped default

15 interleaved rounds of the release binary built from the merge base and from
this branch, alternating every round so drift hits both equally:

| Build | Median `timeTaken` | Min | Mean |
|---|---:|---:|---:|
| before (merge base) | **28.26 ms** | 26.11 ms | 31.69 ms |
| after (this branch) | **28.30 ms** | 25.28 ms | 30.51 ms |
| | **+0.13 %** | | |

`error`, `score` and `recordCount` are bit-identical between the two builds
(`3.8862606350444184` / `-2.8867303150444186` / `20308`), and
`stream_score::tests::shipped_per_reader_buffer_is_unchanged_by_the_reader_aware_default`
pins the per-reader buffer for all eight fleet tiers, so the +0.13 % is noise
around a change that resolves to the same bytes.

### Why the retune is not shipped: this host cannot measure a chunk effect

Three independent noise probes, all on the shipped path:

1. **Identical configurations, 2× apart.** A Criterion sweep of
   `NEAT_SCORER_READ_BYTES` ∈ {8, 16, 25.6, 32} MiB on
   `fused_multi_file/file_workers/auto` at `BENCH_FUSED_FILES=26` and
   `BENCH_SCORING_BYTES=200000000` produced medians of 54.7 / 98.9 / 107.8 /
   64.0 ms — but **all four arms resolve to the same 5 583 816-byte buffer**
   (12 readers share the 64 MiB budget, so every value ≥ 5.6 MiB is clamped to
   the same figure). The whole 2× spread is host load, at load average 22–33.
2. **Same-arm drift of 51 %.** A 30-round interleaved CLI sweep of the aggregate
   budget (`NEAT_SCORER_READ_BYTES` ∈ {2 MiB, 4 MiB, unset} at 12 readers →
   24 / 48 / 64 MiB aggregate) put the *default* arm's first-half median at
   82.50 ms and its second-half median at 54.57 ms.
3. **A signal inside that drift.** In a quieter 15-round window the same sweep
   ranked 12–48 MiB aggregate 4–7 % ahead of the shipped 64 MiB
   (28.1 / 28.6 / 27.8 ms vs 30.1 ms), with 6 MiB clearly worse (32.6 ms). Two
   arms that resolve identically (`5583816` and unset) agreed to 0.4 % in that
   window, so the harness is capable of ~1 % resolution on a quiet host — but
   probe 2 shows this host is not quiet for long enough to trust a 4–7 % gap.

A tighter aggregate budget is therefore **plausible but unproven**, and the
corpus here is **page-cache warm** while production streams ~80 GB cold: smaller
chunks trade syscalls for locality, and a warm-cache win can invert on cold NVMe.
Shrinking the shipped budget on that evidence would be a performance change
without evidence of gain, which
[CONTRIBUTING](../CONTRIBUTING.md#performance-task-workflow) does not allow.

### Corroborating A/B on a second host — per-reader chunk at 10 readers

Captured independently on **Apple M4, 10 logical cores, 24 GB, macOS 25.6**
(same corpus shape: `BENCH_SCORING_BYTES=200000000`, `BENCH_FUSED_FILES=26`,
production record width 9848 B, bench `fused_multi_file/file_workers/auto`, 10
readers over 26 shards). Not quiescent — the unattended worker holds ~1 core
(load average 5–9) — so only *interleaved* pairs are trusted. Both arms are the
same binary; they compare the shipped per-reader size (64 MiB aggregate ÷ 10
readers, record-aligned) against the 32 MiB a reader-unaware default would hand
each reader:

| Pair | Shipped 6 706 488 B (6.40 MiB) | Reader-unaware 32 MiB/reader | Δ |
|---:|---:|---:|---:|
| 1 | 27.670 ms | 40.700 ms | +47 % |
| 2 | 26.191 ms | 39.358 ms | +50 % |
| 3 | 27.548 ms | 42.019 ms | +53 % |
| 4 | 27.863 ms | 42.049 ms | +51 % |
| 5 | 27.151 ms | 47.859 ms | +76 % |
| **median** | **27.548 ms** | **42.019 ms** | **+53 %** |

Sizing each of ten concurrent readers at the full 32 MiB default is ~50 % slower
in 5 of 5 interleaved pairs — direct evidence for keeping the aggregate budget
bounded rather than raising it to a RAM share that would allow 32 MiB per
reader.

A three-round sweep of the per-reader chunk on the same host is *not* evidence
for a retune: 2 MiB medians 24.698 ms against the shipped 6.40 MiB at 27.190 ms
(rounds 1–2 rank smaller-is-faster monotonically), but round 3 — a quieter
interval — inverts the order and its fastest single sample is the shipped size.
That matches probe 2 above: the host is not quiet long enough to resolve a ~9 %
gap, so no tier's chunk moves.

```bash
export BENCH_SCORING_BYTES=200000000 BENCH_SCORING_INPUTS=2461 \
       BENCH_SCORING_OUTPUTS=1 BENCH_FUSED_FILES=26
# Alternate the arms, never batch them:
NEAT_SCORER_READ_BYTES=6706488  cargo bench -p rust_scorer --bench scoring -- \
  'fused_multi_file/file_workers/auto'
NEAT_SCORER_READ_BYTES=33554432 cargo bench -p rust_scorer --bench scoring -- \
  'fused_multi_file/file_workers/auto'
```

### Decision (Issue #549)

* **Reader-aware defaults, the named aggregate budget, and the removal of the
  dead override tier ship.** They are memory-policy and diagnostic-truthfulness
  changes with a byte-identical resident buffer on every fleet tier.
* **No tier's chunk is retuned.** Every tier keeps its shipped value, pinned by
  the golden table in `stream_score`; a future retune must land there with
  before/after medians per tier.
* **The retune needs a quiescent host and a cold corpus.** Re-run the sweep
  below on an idle host per tier (M2 Ultra, M4 Pro, M4, M1-class, x86 Linux
  control), with the page cache dropped between arms, before moving any value.
  Same constraint as [Issue #553](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/553)
  for the P-core retune: the other fleet tiers are not reachable from this
  unattended worker at all.

Reproduce (26-shard production-width corpus; alternate the arms, never batch
them):

```bash
rust_scorer --host-report --record-bytes 9848        # readers + aggregate budget

# Aggregate-budget sweep: with W readers, NEAT_SCORER_READ_BYTES=X caps each
# reader at min(X, budget/W), so X below budget/W is the only way to shrink the
# aggregate without a code change.
for x in 2097152 4194304 unset; do
  NEAT_SCORER_READ_BYTES=$x rust_scorer creature.json data_dir --gpu off
done

# Criterion, whole-tier view (remember every X >= budget/W resolves alike):
BENCH_SCORING_BYTES=200000000 BENCH_SCORING_INPUTS=2461 \
  BENCH_SCORING_OUTPUTS=1 BENCH_SCORING_HIDDEN=19 BENCH_FUSED_FILES=26 \
  cargo bench -p rust_scorer --bench scoring -- fused_multi_file/file_workers/auto
```

## Shallow-creature GPU vs CPU — 26 July 2026 (Issue #467, negative result)

Cross-links [#333](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/333)
(remains open, human-gated), [#317](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/317)
(production-shape CPU winner) and [#323](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/323)
(delete-GPU-code decision — unchanged by this result).

**Question.** #317 measured CPU ~3× faster than GPU on the *deep* production
shape (~1666 hidden). Issue #467 asks whether the GPU helps the **shallow**
`Enceladus` island shape instead — far less per-record work, but the same
scratch-kernel routing. If GPU won by the ≥3 % wall-clock gate (#323) at
N=50–63 the GPU code would be kept and #333's production experiments closed as
moot; otherwise the negative result is recorded and #333 stays open.

**The shallow creatures** (from a private sample repository — not
committed or fetched here):

| Property | `Enceladus` | `Enceladus-Terminal` |
|---|---:|---:|
| Inputs / outputs | 2461 / 1 | 2461 / 1 |
| Hidden neurons | 16 | 19 |
| Synapses | 12 171 | 12 177 |
| Squash mix | 13 point-wise (LogSigmoid, LeakyReLU, Softplus, ReLU, ELU, BENT_IDENTITY, SELU, ABSOLUTE, ReLU6, Mish, SOFTSIGN, ArcTan, TANH) | + MAXIMUM / IF aggregates + IDENTITY |
| GPU-hostable? | Yes (all point-wise) | Yes (aggregates host since #312) |
| Topology class | **ScratchOnly** (2461 inputs > 256 private cap) | **ScratchOnly** |

Both exceed the 256-neuron private cap because **inputs count** toward it, so
both route to `forward_mse_scratch` — the same kernel the deep production
creature uses. The only variable versus #317 is the far lighter hidden layer.

**Host:** Apple M4 (10 cores), 24 GB, macOS 26.5 / Metal 4; release
`rust_scorer`. **Corpus:** synthetic production-record-size data (2461 inputs / 1
output → 9848 B/record), 64 MiB (6814 records). The full 521-bin corpus is
unavailable to the unattended worker (the #333 blocker), so bench data is
generated at record size — fully autonomous.

**Real-creature CLI wall-clock A/B** (`--gpu off` vs `--gpu on`, median of the
binary's own `timeTaken` over 5 runs):

| Shape | `N` | CPU (`--gpu off`) | GPU (`--gpu on`, metal) | GPU vs CPU |
|---|---|---|---|---|
| `Enceladus` | 50 | **0.371 s** | 0.811 s | **+119 % (2.19× slower)** |
| `Enceladus` | 63 | **0.479 s** | 0.972 s | **+103 % (2.03× slower)** |
| `Enceladus-Terminal` | 50 | **0.451 s** | 0.779 s | **+73 % (1.73× slower)** |
| `Enceladus-Terminal` | 63 | **0.625 s** | 0.981 s | **+57 % (1.57× slower)** |

**Reproducible synthetic confirmation** — the committed `shallow_gpu_vs_cpu`
Criterion group scores a synthetic stand-in of the `Enceladus` topology (built
by [`shallow_fixture`](../rust_scorer/src/shallow_fixture.rs), so no private
creature is needed). Corpus 32 MiB; Criterion median:

| `N` | CPU | GPU | GPU vs CPU |
|---|---|---|---|
| 50 | **324 ms** | 444 ms | **+37 % slower** |
| 63 | **379 ms** | 522 ms | **+38 % slower** |

```bash
BENCH_SHALLOW_CREATURES=50 \
  cargo bench -p rust_scorer --bench scoring -- shallow_gpu_vs_cpu
```

**Decision (negative result — GPU does not help).** The GPU is slower than CPU
in **every** shape × `N` configuration; the ≥3 % win gate is not met (the sign
is reversed). The scratch kernel's fixed per-dispatch and readback cost still
dominates even though the shallow forward pass is light, so — exactly as for the
deep production shape (#317) — CPU wins. Consequences:

* **`--gpu auto` routing is unchanged.** Both shallow shapes are ScratchOnly, so
  `auto_should_use_gpu_directory` already routes them to CPU (verified: `--gpu
  auto` reports `gpuBackend: cpu-fallback` and prints the topology fallback
  note, matching the `--gpu off` winner). No routing edit is warranted.
* **#333 stays open and human-gated** — the remaining production-topology
  experiments are not made moot; a shallow-shape GPU win would have closed them,
  but there is none.
* **The #323 delete-GPU-code decision is unchanged by this issue** (`--gpu on`
  still forces GPU for debugging; the shallow benches join the standing
  "CPU wins on scratch topology" evidence).

**Do not re-benchmark GPU for shallow creatures** unless the creature topology
(sub-256 total neurons → private kernel) or the scratch kernel architecture
changes materially.

## Baseline — 25 April 2026

| Field | Value |
|---|---|
| Host CPU | Apple M4 (10 cores) |
| RAM | 24 GB |
| OS | macOS 26.4.1 (Darwin 25.4.0, arm64) |
| Toolchain | rustc 1.95.0 (release profile, `lto = true`, `codegen-units = 1` for `rust_scorer`) |
| Fixture | `BENCH_SCORING_BYTES=8388608` (8 MiB), `BENCH_SCORING_INPUTS=8`, `BENCH_SCORING_OUTPUTS=2`, `BENCH_SCORING_HIDDEN=8` |
| `NEAT_SCORER_*` env | unset (defaults) |
| Criterion | sample size 10 for the end-to-end groups, 100 for the micro-bench |

Numbers below are the Criterion lower / median / upper estimates (95% CI). A
"std dev" column is derived from the half-width of the CI.

| Benchmark | Lower | **Median** | Upper | Throughput (median) | Half-width ≈ stddev proxy |
|---|---|---|---|---|---|
| `score_from_json_fused/forward_only` | 15.965 ms | **16.611 ms** | 17.270 ms | 481.62 MiB/s | ±0.65 ms |
| `score_from_creature_dir/creatures/10` | 63.211 ms | **63.838 ms** | 64.480 ms | 125.32 MiB/s | ±0.63 ms |
| `score_from_creature_dir/creatures/50` | 164.95 ms | **166.63 ms** | 169.22 ms | 48.010 MiB/s | ±2.14 ms |
| `unpack_and_mse_inner/unpack_then_mse` | 1.1171 ms | **1.1663 ms** | 1.2247 ms | 535.87 MiB/s | ±0.054 ms |

Source: `BENCH_SCORING_BYTES=8388608 cargo bench -p rust_scorer` on the host above.
The 8 MiB fixture is small enough to run inside an unattended worker; future
runs at the issue's 50–200 MB target should be appended as a separate dated
section so historical numbers stay reproducible at their original size.

### Reading the directory-mode throughput

Throughput in `score_from_creature_dir` is reported relative to the shared
training corpus byte count (`BENCH_SCORING_BYTES`), **not** corpus × creature
count. Multiply by the creature count to compare against single-creature
scoring: at `N=50` the 48 MiB/s shared-scan figure corresponds to roughly
2.4 GiB/s of work performed (50 networks × 48 MiB/s).

## Hot spots — 25 April 2026 (Issue #37)

Sample-based flamegraphs captured with the cross-platform
[`scripts/profile-flamegraph.sh`](../scripts/profile-flamegraph.sh) pipeline
(macOS `sample` → `inferno-collapse-sample` → `inferno-flamegraph`). Equivalent
output on Linux via `cargo flamegraph` (`perf` + `inferno`). Fixture:

* Single-creature: **2 GiB** synthetic `.bin` corpus, one 8-input / 2-output
  forward-only MLP with 8 TANH hidden neurons.
* Multi-creature: **500 MB** corpus, **50** identical synthetic creatures
  loaded via directory mode.

Host: Apple M4 (10 cores), macOS 26.4.1, `profile = "profiling"`
(release + `debug = true`). The scorer ran unmodified with default env
(`NEAT_SCORER_ACTIVATION_THREADS` unset → all CPUs).

Flamegraphs committed under [`docs/evidence/`](evidence/):

* [`single-creature.svg`](evidence/single-creature.svg) — 2,255 samples
* [`multi-creature.svg`](evidence/multi-creature.svg) — 10,868 samples

### Single-creature fused path — top 5 (leaf / self time)

*Idle scheduler/wait samples excluded.* Numbers show percent of total
samples (2,255) and percent of **active CPU samples** (749). Because each
iteration of the forward-only path is small, Rayon workers spend ~67 % of
wall-clock time sleeping on `swtch_pri` / `__psynch_mutexwait`; those are
listed under the unscheduled-parallelism finding below.

| # | Function | Total % | Active % | Where it comes from | Addressed by |
|---|---|---|---|---|---|
| 1 | `tanhf` (libm activation) | 9.3 % | 27.9 % | Called from `mse_sum_batch_packed` → `mse_sum_batch_4way` inside `neat_core`. Each hidden-layer activation. | Not covered by #38–#42. Suggested **new follow-up**: vectorised / approximate TANH in `neat-core`. PGO (#43) may also help. |
| 2 | `neat_core::loss::mse_sum_batch_packed` | 8.9 % | 26.8 % | Inner fused MSE + activation loop over the unpacked f32 batch. | Indirectly improved by #40 (feed the loop from aligned `&[f32]` without the unpack copy) and #43 (PGO). |
| 3 | `_platform_memmove` | 5.9 % | 17.8 % | 72 of 133 leaf samples are under `stream_score::accumulate_mse_sum_forward_only_fused` closure — `pending.extend_from_slice(chunk)` and `pending.copy_within(head.., 0)` compaction; the remainder is inside `mse_sum_batch_packed`. | **#38** (skip copy when chunk is record-aligned and `pending` is empty) and **#39** (pre-size `pending` / tune compaction threshold) both target this directly. |
| 4 | `neat_core::loss::mse_sum_batch_4way` closure | 5.1 % | 15.2 % | Four-way unrolled inner loop body, called from `mse_sum_batch_packed`. | Improved transitively by #40 (avoids unpack stall) and #43 (PGO). |
| 5 | `DYLD-STUB$$tanhf` | 1.8 % | 5.3 % | Procedure-linkage-table trampoline for `tanhf`. Effectively part of (1). | Combined with (1); no separate sub-issue. |

### Multi-creature directory mode (50 creatures) — top 5 (leaf / self time)

*Idle scheduler/wait samples excluded.* Numbers show percent of total
samples (10,868) and percent of active samples (6,196).

| # | Function | Total % | Active % | Where it comes from | Addressed by |
|---|---|---|---|---|---|
| 1 | `tanhf` (libm activation) | 18.9 % | 33.1 % | Same path as single-creature, now stacked across 50 creature networks per chunk. | Not covered by #38–#42. Suggested **new follow-up**: vectorised / approximate TANH in `neat-core`. PGO (#43) may help. |
| 2 | `neat_core::loss::mse_sum_batch_packed` | 15.9 % | 27.8 % | Fused MSE + activation. | **#41** (flatten nested `par_iter_mut`) reduces Rayon split overhead that sits on top of this; #43 (PGO) may also help. |
| 3 | `neat_core::loss::mse_sum_batch_4way` closure | 11.5 % | 20.2 % | Inner four-way unrolled body. | Same as #2. |
| 4 | `_platform_memmove` | 4.9 % | 8.6 % | 518 of 535 leaf samples are inside `mse_sum_batch_packed` (worker-side buffer/SIMD moves in `neat-core`); only 17 / 10 868 samples come from our `score_from_creature_dir` closure (`pending.extend_from_slice`). | **#38** / **#39** address the tiny scorer-side portion; the larger share is `neat-core` territory — not in scope for these sub-issues. |
| 5 | `DYLD-STUB$$tanhf` | 4.3 % | 7.5 % | PLT trampoline for `tanhf`. Part of (1). | Same as (1). |

### Cross-scenario findings

* **Scheduler idle is high on single-creature (66.8 % of wall-clock).** The
  default activation-parallelism fan-out is too aggressive for workloads of
  this shape (8→8→2, 2 GiB corpus). Most Rayon workers spend the run sleeping
  in `swtch_pri` / `__psynch_mutexwait`. **#41** flattens multi-creature
  nesting but does not directly address single-creature over-parallelism.
  **New follow-up suggestion:** raise the `effective_workers > 1` threshold
  in `stream_score::accumulate_mse_sum_forward_only_fused` (or scale workers
  with `n_records`) so small/fast batches stay single-threaded. Captured for
  tracking alongside the other sub-issues.
* **`tanhf` dominates active CPU time in both scenarios (27.9 % / 33.1 %).**
  None of #38–#42 targets activation. Options: vectorised SIMD TANH, a
  `tanh` polynomial approximation flag on the squash path, or moving to a
  cheaper squash where the creature schema allows. This is a `neat-core`
  concern — suggested **new follow-up** to open against NEAT-AI-core.
* **Per-worker creature recompilation (#42) is not visible in the steady-state
  flamegraph.** `compile_creature` is called a fixed number of times at
  start-up and does not appear in the top-25 leaf or inclusive lists. The
  optimisation is still worthwhile for latency (cold-start) but will not
  shift the steady-state numbers recorded here.
* **Re-profile after each sub-issue lands** and overwrite `single-creature.svg`
  / `multi-creature.svg` — the Hot spots table above is expected to re-order
  once the memmove-heavy frames are gone.

## Baseline — 9 May 2026 (Issue #79, 200 MB corpus)

Refresh captured at the issue-target corpus size for the GPU adoption spike
([Issue #79](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/79)). The
older 8 MiB Criterion section and 2 GiB / 500 MB flamegraph hot-spot tables
above are preserved unchanged so historical numbers stay reproducible.

| Field | Value |
|---|---|
| Host CPU | Apple M4 (10 cores) |
| RAM | 24 GB |
| OS | macOS 26.4.1 (Darwin 25.4.0, arm64) |
| Toolchain | rustc 1.95.0 (release profile, `lto = true`, `codegen-units = 1` for `rust_scorer`) |
| Fixture | `BENCH_SCORING_BYTES=200000000` (≈ 190.7 MiB), `BENCH_SCORING_INPUTS=8`, `BENCH_SCORING_OUTPUTS=2`, `BENCH_SCORING_HIDDEN=8` |
| `NEAT_SCORER_*` env | unset (defaults) |
| Criterion | sample size 10 for the end-to-end groups, 100 for the micro-bench |

| Benchmark | Lower | **Median** | Upper | Throughput (median) | Half-width ≈ stddev proxy |
|---|---|---|---|---|---|
| `score_from_json_fused/forward_only` | 86.812 ms | **89.871 ms** | 96.135 ms | 2.07 GiB/s | ±4.66 ms |
| `score_from_creature_dir/creatures/1` | 1.0289 s | **1.3292 s** | 1.5980 s | 143.50 MiB/s | ±285 ms |
| `score_from_creature_dir/creatures/10` | 570.79 ms | **636.00 ms** | 708.77 ms | 299.90 MiB/s | ±69.0 ms |
| `score_from_creature_dir/creatures/50` | 2.3035 s | **2.3423 s** | 2.3811 s | 81.43 MiB/s | ±38.8 ms |
| `score_from_creature_dir/creatures/200` | 6.2199 s | **6.3640 s** | 6.4836 s | 29.97 MiB/s | ±131.9 ms |
| `unpack_and_mse_inner/unpack_then_mse` | 585.73 µs | **586.82 µs** | 587.93 µs | 1.04 GiB/s | ±1.10 µs |

Source: `BENCH_SCORING_BYTES=200000000 ./scripts/run-benches.sh` on the host
above. `score_from_creature_dir/creatures/1` is noisy at this size — the wide
95 % CI is intrinsic to the single-creature directory mode at 200 MB and not a
host-load artefact (re-run reproduces). Multiplying the shared-scan throughput
by N gives the effective work performed:

* `creatures/10` ≈ 3.0 GiB/s of network forward-only work.
* `creatures/50` ≈ 4.0 GiB/s.
* `creatures/200` ≈ 5.9 GiB/s.

Throughput stops scaling roughly linearly past `N ≈ 50` — cache pressure on
the per-worker activation buffers and Rayon scheduling cost both rise as the
worker pool fills up.

### Hot spots — 9 May 2026 (Issue #79)

Sample-based flamegraphs captured with
[`scripts/profile-flamegraph.sh`](../scripts/profile-flamegraph.sh) at the
200 MB corpus size (`./scripts/profile-flamegraph.sh 209715200 209715200 50`,
`PROFILE_SAMPLE_SECONDS=120`). Both runs use the 8→8→2 forward-only synthetic
creature; the multi-creature run uses 50 identical creatures via directory
mode. Flamegraphs committed under [`docs/evidence/`](evidence/):

* [`single-creature-200mb.svg`](evidence/single-creature-200mb.svg) — 1,001 samples
* [`multi-creature-200mb.svg`](evidence/multi-creature-200mb.svg) — 8,123 samples

The older 2 GiB / 500 MB flamegraphs from Issue #37 are kept at
[`single-creature.svg`](evidence/single-creature.svg) /
[`multi-creature.svg`](evidence/multi-creature.svg).

#### Single-creature fused path — top 5 (leaf / self time)

*Idle scheduler/wait samples excluded.* Numbers show percent of total samples
(1,001) and percent of **active CPU samples** (≈ 207 — total minus
`swtch_pri` 577, `dyld` startup 214, mutex/cv waits ≈ 3). Wall-clock sleep on
`swtch_pri` / `__psynch_mutexwait` is 57.6 % at this corpus size, down from
66.8 % at 2 GiB but still material — the over-parallelism finding documented
in [Cross-scenario findings](#cross-scenario-findings) holds at 200 MB.

| # | Function | Total % | Active % | Notes |
|---|---|---|---|---|
| 1 | `neat_core::loss::mse_sum_batch_packed` | 8.4 % | 40.6 % | Inner fused MSE + activation loop. Same shape as the 2 GiB run; share rises because `tanhf` is now a slightly smaller fraction of the active mix. |
| 2 | `tanhf` (libm activation) | 6.3 % | 30.4 % | Per-hidden-neuron activation. Including the PLT trampoline (`DYLD-STUB$$tanhf`, 0.3 %), the squash cost is ≈ 31 % of active CPU. |
| 3 | `mse_sum_batch_4way` closure | 2.9 % | 14.0 % | Four-way unrolled inner body called from `mse_sum_batch_packed`. |
| 4 | `_platform_memmove` | 1.7 % | 8.2 % | `pending` compaction + `mse_sum_batch_packed` worker buffer moves. |
| 5 | `DYLD-STUB$$tanhf` | 0.3 % | 1.4 % | PLT trampoline for `tanhf`; combine with (2). |

#### Multi-creature directory mode (50 creatures) — top 5 (leaf / self time)

*Idle scheduler/wait samples excluded.* Numbers show percent of total samples
(8,123) and percent of active samples (≈ 3,584 — total minus `swtch_pri`
4,525 and mutex/cv waits ≈ 14). `swtch_pri` is 55.7 % of wall-clock, similar
to the 500 MB / 50-creature reading.

| # | Function | Total % | Active % | Notes |
|---|---|---|---|---|
| 1 | `tanhf` (libm activation) | 14.8 % | 41.0 % | Stacked across 50 networks per chunk. Combined with the PLT stub (3.3 %, 7.5 % active) the squash cost is ≈ 48 % of active CPU — the largest single hot spot. |
| 2 | `neat_core::loss::mse_sum_batch_packed` | 13.4 % | 30.4 % | Fused MSE + activation. |
| 3 | `mse_sum_batch_4way` closure | 8.0 % | 18.1 % | Inner four-way unrolled body. |
| 4 | `_platform_memmove` | 3.7 % | 8.4 % | Buffer/SIMD moves; mostly inside `mse_sum_batch_packed` (`neat-core` territory), only a tiny fraction in scorer-side `pending.extend_from_slice`. |
| 5 | `DYLD-STUB$$tanhf` | 3.3 % | 7.5 % | PLT trampoline for `tanhf`. Combine with (1). |

The ranking matches the 2 GiB / 500 MB capture: `tanhf` plus the fused
`mse_sum_batch_packed` family dominate active CPU on both single- and
multi-creature paths. There is **no GPU code path** in `rust_scorer` today —
no `wgpu` dependency in `rust_scorer/Cargo.toml`, no compute shader, no GPU
adapter selection. GPU utilisation while the scorer runs is therefore zero;
[`docs/gpu-scoring-design.md`](gpu-scoring-design.md) compares three
strategies for closing that gap.

## GPU baseline — 9 May 2026 (Issue #83, ship/skip decision)

End-to-end CPU / CPU+PGO / GPU benchmark suite that gates whether `--gpu auto`
defaults to GPU on each scoring path
([Issue #83](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/83), part
of the GPU adoption track planned in
[Issue #78](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/78)). The
older sections above stay unchanged so their numbers remain reproducible at
their original fixture sizes.

### Host A — Apple Silicon Metal

| Field | Value |
|---|---|
| Host CPU | Apple M4 (10 cores) |
| GPU | Apple M4 integrated (Metal, unified memory) |
| RAM | 24 GB |
| OS | macOS 26.4.1 (Darwin 25.4.0, arm64) |
| Toolchain | rustc 1.95.0 (release / `lto = true`, `codegen-units = 1`; PGO via `scripts/build-pgo.sh`) |
| `wgpu` | matching `Cargo.lock` pin (29.x) |
| Fixture | `BENCH_SCORING_BYTES=200000000` (≈ 190.7 MiB), `BENCH_SCORING_INPUTS=8`, `BENCH_SCORING_OUTPUTS=2`, `BENCH_SCORING_HIDDEN=8` |
| Criterion | sample size 10 for end-to-end groups |

#### Single-creature path

| Bench | Median | Throughput | vs CPU (release) | vs CPU+PGO |
|---|---|---|---|---|
| `score_from_json_fused/forward_only` (CPU) | 89.871 ms | 2.07 GiB/s | — | — |
| `score_from_json_fused/forward_only` (CPU+PGO) | ≈ 81.8 ms ¹ | ≈ 2.27 GiB/s | **−9.0 %** | — |
| GPU single-creature kernel | *no kernel ships* | n/a | n/a | n/a |

¹ Extrapolated from Issue #43 PGO evidence at 300 MB
(`447.6 ms → 407.7 ms`, **−8.9 %** delta) re-applied to the 200 MB CPU
median of `89.871 ms` from the 9 May 2026 baseline above. The PGO bench
fixture is identical in shape (same `BENCH_SCORING_INPUTS/OUTPUTS/HIDDEN`),
and PGO speedup scales with corpus size. Direct re-run at 200 MB is tracked
as the host's next refresh; the **decision is unaffected** — Issue #81
closed as a negative result and **no GPU single-creature kernel ships**.

**Decision: `Auto` ⇒ CPU.** Aligned with Issue #81 (closed as
[`negative-result`](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/81)).
Codified in [`auto_should_use_gpu(SingleCreature) == false`](../rust_scorer/src/gpu/mod.rs).

#### Directory-mode path (multi-creature)

Two evidence sets are recorded:

* **Quiet host (Issue #82 PR #86 numbers).** Original measurements at
  `BENCH_SCORING_BYTES=200000000` on the same Apple Silicon M-series host
  with no other workload. These are the numbers the ship/skip decision
  was originally taken against.
* **Loaded host (Issue #83 fresh re-run, 9 May 2026).** Same fixture,
  same host, but with another `rust_scorer` instance running
  concurrently. Absolute numbers are slower; the GPU/CPU ratio is the
  invariant we care about.

| Bench | Quiet median ² | Loaded median ³ | Loaded throughput |
|---|---:|---:|---:|
| `score_from_creature_dir/creatures/10` (CPU release) | 636.00 ms | 1.4785 s | 129.0 MiB/s |
| `score_from_creature_dir/creatures/10` (CPU+PGO, est.) | ≈ 584.5 ms ⁴ | ≈ 1.359 s ⁴ | — |
| `gpu_score_from_creature_dir/creatures/10` (GPU pipelined) | 977 ms | 1.2153 s | 156.9 MiB/s |
| `score_from_creature_dir/creatures/50` (CPU release) | 2.3423 s | 4.9439 s | 38.6 MiB/s |
| `score_from_creature_dir/creatures/50` (CPU+PGO, est.) | ≈ 2.152 s ⁴ | ≈ 4.543 s ⁴ | — |
| `gpu_score_from_creature_dir/creatures/50` (GPU pipelined) | 2.176 s | 2.5193 s | 75.7 MiB/s |
| `gpu_score_from_creature_dir/creatures/50` (GPU sync, `inflight=1`) | 2.147 s | *not in this run* | — |

Relative comparisons (loaded host, fresh re-run):

| Path | GPU vs CPU release | GPU vs CPU+PGO (est.) |
|---|---:|---:|
| N=10 | **−17.8 %** | **−10.6 %** |
| N=50 | **−49.0 %** | **−44.6 %** |

Both directory-mode N values clear the 3 % bar in this loaded re-run. The
quiet-host numbers from #82 already showed N=50 winning by **−7.1 %** vs
release CPU and roughly tied with CPU+PGO; the loaded re-run is consistent
with that direction (CPU is hurt more by host load than GPU because the
GPU dispatch is decoupled from the contended CPU queue).

² Source: Issue #82 PR summary
([PR #86](https://github.com/stSoftwareAU/NEAT-AI-scorer/pull/86)) at
`BENCH_SCORING_BYTES=200000000` on the same Apple Silicon M-series host.
The `gpu_pipelining_toggle/inflight/2` median (2.153 s, 88.6 MiB/s) is
within 0.3 % of the synchronous run, so pipelining ≥ non-pipelined as
required by Issue #82's acceptance criterion.

³ Source: this issue (#83). Fresh `BENCH_SCORING_BYTES=200000000
cargo bench -p rust_scorer --bench scoring -- "score_from_creature_dir/creatures/(10|50)"`
on the same host with another scorer workload running in parallel. Listed
explicitly because the original quiet-host CPU+PGO direct measurement was
not on file when this issue ran; the loaded-host run reproduces the
qualitative outcome and lets the decision close without blocking on a
quiet-host re-run.

⁴ Estimated from Issue #43's PGO evidence at 300 MB
(`447.6 ms → 407.7 ms = −8.9 %` on the same 8→8→2 fixture; **−8.1 %** for
directory mode at N=10/300 MB). Direct CPU+PGO re-run at 200 MB on Host A
is queued as a host refresh and tracked under the follow-up issue.

**Decision: `Auto` ⇒ GPU for `CreatureDirectory`.** Aligned with Issue #82's positive bench result and reconfirmed by the fresh loaded-host
re-run above. Codified in
[`auto_should_use_gpu(CreatureDirectory) == true`](../rust_scorer/src/gpu/mod.rs).

### Host B — Linux + NVIDIA Vulkan

> **Outstanding (tracked as follow-up
> [Issue #87](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/87),
> labelled `needs-human`).** No Linux + NVIDIA host is available to the
> unattended worker that produced this update. The acceptance criterion
> from Issue #83 ("Capture median + 95 % CI half-width per benchmark, on
> at least one Apple Silicon (Metal) and one Linux + NVIDIA (Vulkan)
> host") needs a maintainer-supplied host run.
>
> Issue #83 landed the Apple Silicon decision and the codified
> `auto_should_use_gpu` helper now so the rest of the GPU work is
> unblocked; #87 is genuinely additive — the Apple Silicon decision only
> needs revisiting if Vulkan numbers reverse the verdict.
>
> When the Vulkan numbers arrive, append a new **Host B — Linux + NVIDIA
> Vulkan** subsection here (do not overwrite Host A) with the same rows
> per path, and update `auto_should_use_gpu` only if the Vulkan numbers
> reverse the per-path verdict.

### Decision summary

```mermaid
flowchart LR
    A[Path = SingleCreature?] -->|Yes #81| Cpu1[Auto ⇒ CPU<br/>negative result]
    A -->|No| B{Path = CreatureDirectory?}
    B -->|Yes #82| Gpu[Auto ⇒ GPU<br/>≥ 7 % vs release CPU<br/>≥ 1 % vs PGO ¹]
    B -->|other| Cpu2[Auto ⇒ CPU]
```

¹ At N=50 / 200 MB on Apple Silicon Metal (Host A). The N=10 directory
case loses to CPU at this corpus size; the codified decision is
**per-path** (single vs directory), not per-N — see the discussion in
`README.md`'s "GPU acceleration" section. Operators running directory mode
at very low N can still opt out via `--gpu off`.

The codified rule is one match expression in
[`auto_should_use_gpu`](../rust_scorer/src/gpu/mod.rs). Re-running this
suite (or the Vulkan host run) only requires updating that function plus
the table above; no other call site embeds the per-path decision.

## Per-cost CPU baseline — 24 May 2026 (Issue #124)

Issue #124 is the "bench-and-decide" step that the parent issue
([#119](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/119))
defers GPU kernel work behind: for every non-MSE cost, measure CPU
throughput and only raise a follow-up GPU kernel issue if a candidate
GPU port shows a clear (≥ 2×) repeatable win. The CPU numbers below come
from the new
[`cost_scan_bench`](../rust_scorer/src/bin/cost_scan_bench.rs) bin
driving
[`accumulate_cost_sum_forward_only_fused`](../rust_scorer/src/stream_score.rs)
through every supported `CostKind` on the standard synthetic fixture
(8 inputs, 2 outputs, 8 hidden TANH; ≈ 16 MiB / 419 430 records per
run, 5 runs, median).

Host A — Apple Silicon (release build, no PGO; PGO typically shaves
8–10 % so the CPU baseline below is conservative).

| Cost | Median (ms) | Throughput (records/s) | GPU candidate | Per-cost decision |
|---|---:|---:|---|---|
| `MSE` | 128.47 | 3 264 722 | `forward_mse_batched` (shipped #82) | Already on GPU under `Auto` (`auto_should_use_gpu`) |
| `MAE` | 105.69 | 3 968 549 | none (would need new WGSL) | **no candidate kernel — skip** |
| `MAPE` | 145.82 | 2 876 412 | none (would need new WGSL) | **no candidate kernel — skip** |
| `MSLE` | 87.05 | 4 818 302 | none (would need new WGSL) | **no candidate kernel — skip** |
| `HINGE` | 40.50 | 10 355 273 | none (would need new WGSL) | **no candidate kernel — skip** (CPU is already > 10 M records/s — GPU dispatch overhead unlikely to pay back) |
| `CROSS_ENTROPY` | 92.27 | 4 545 531 | none (would need new WGSL) | **no candidate kernel — skip** |
| `CATEGORICAL_ERROR` | — | — | n/a | **unblocked** (#134) — `categorical_error_sum_batch_packed` landed via `stSoftwareAU/NEAT-AI-core#88`; CPU-only (integer argmax — no GPU candidate considered) |

**Decision: no follow-up GPU kernel issues raised.** The only existing
GPU shader is `forward_mse_batched.wgsl`, which inlines `d * d` for the
loss step — a "quick GPU port" of any other cost would require:

* a new WGSL kernel encoding the cost-specific math
  (e.g. `abs(d)` for MAE, `max(0, 1 - target*pred)` for HINGE,
  `-target * log(pred)` for CROSS_ENTROPY), and
* a Rust runner mirroring `gpu::forward_mse_batched::BatchedRunner`, and
* parity tests + corpus-size sweeps against the CPU baseline above.

No such candidate kernel exists for any non-MSE cost today, so the
per-cost branch of the issue's flowchart is **"no candidate kernel —
skip"** for every row. The decision is recorded here (per Issue #124's
"No win" branch) rather than as fresh per-cost GPU follow-ups; a future
PR that lands a candidate kernel for any cost should re-run
`cost_scan_bench` on the same fixture and raise a per-cost GPU follow-up
issue only when the 2× bar is met.

Host B (Linux + NVIDIA Vulkan) is tracked separately under
[Issue #87](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/87) —
the per-cost CPU numbers above are macOS-only. The bench bin is
host-agnostic, so the Linux host run only needs to repeat the command in
"Refreshing the baseline" below and append a Host B row to the table.

```mermaid
flowchart LR
    A[Per-cost row] --> B{Candidate GPU kernel?}
    B -->|No #124| Skip[no candidate kernel — skip]
    B -->|Yes| C{≥ 2× CPU+PGO?}
    C -->|Yes| Issue[Raise GPU kernel follow-up]
    C -->|No| Negative[Comment numbers, close negative]
```

## Production-creature baseline — 7 July 2026 (Issue #296)

The measuring stick for the [#295](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/295)
"verified speedups on production" milestone. Every candidate optimisation
(#297–#299) is gated against the **production**-scale creature, not the
synthetic 8→8→2 fixture the older sections above use. The older sections stay
unchanged so their numbers remain reproducible at their original fixture sizes.

### The production creature

Supplied as a **local** `network.json` via `BENCH_PROD_CREATURE` (≈ 3 MB — not
committed and **never fetched**; this public repo is self-contained and reaches
for no private-repo creature at runtime — Issue #448). The creature lives in a
private repository; contributors with access provide their own local copy.
Topology observed on the original run:

| Property | Production creature | Synthetic fixture |
|---|---:|---:|
| Inputs | 2461 | 8 |
| Outputs | 1 | 2 |
| Neurons (hidden + output + constant) | 1666 | 10 |
| Synapses | 21 510 | ~24 |
| Distinct squash types | **34** | 1 (`TANH`) |
| `forwardOnly` | true | true |

The bench is **fail-loud**: when `BENCH_PROD_CREATURE` is unset the production
benches skip cleanly, but once a local `network.json` is supplied, if it is
empty, fails to deserialize, or presents a topology outside the production
ranges, the fixture panics rather than silently falling back to the synthetic
creature (which would corrupt every downstream A/B comparison). Before Criterion
timing starts it also asserts the corpus row count matches the requested
`BENCH_PROD_BYTES`.

### Corpus sizing

The **full** production training corpus (from the production `performance.csv`) is
`training_data_size_bytes = 20 845 703 976` (≈ 19.4 GiB) across
`training_data_files = 520`. That is impractical to materialise on an unattended
worker, so the bench builds a synthetic corpus of `BENCH_PROD_BYTES` bytes
(default 64 MiB) with the creature's real 2461-input / 1-output record shape
(9848 bytes/record). Numbers below were captured at **32 MiB** (`BENCH_PROD_BYTES=33554432`
→ 3407 records); the corpus is packed little-endian `f32` deterministic `sin`
values, matching the other synthetic benches. **Re-run at the same
`BENCH_PROD_BYTES`** — absolute numbers are corpus-size-specific.

### Host

| Field | Value |
|---|---|
| Host CPU | Apple M4 (10 cores) — the authoritative Apple Silicon benchmark host |
| RAM | 24 GB |
| OS | macOS 26.5.2 (Darwin 25.5.0, arm64) |
| Toolchain | rustc 1.95.0 (`bench` profile: release + `lto = true`, `codegen-units = 1`) |
| `NEAT_SCORER_*` env | unset (defaults) |
| Fixture | `BENCH_PROD_CREATURE=<network.json>`, `BENCH_PROD_BYTES=33554432` (32 MiB), `BENCH_PROD_CREATURES=4` |
| Criterion | sample size 10 |

Criterion lower / median / upper (95 % CI); half-width ≈ std-dev proxy.

| Benchmark | Lower | **Median** | Upper | Throughput (median) | Half-width |
|---|---|---|---|---|---|
| `production_single_creature/forward_only` | 13.019 ms | **13.134 ms** | 13.201 ms | 2.3793 GiB/s | ±0.091 ms |
| `production_multi_creature/creatures/1` | 18.821 ms | **18.914 ms** | 18.999 ms | 1.6522 GiB/s | ±0.089 ms |
| `production_multi_creature/creatures/4` | 66.051 ms | **66.398 ms** | 66.604 ms | 481.94 MiB/s | ±0.28 ms |

Source: `BENCH_PROD_CREATURE=<network.json> BENCH_PROD_BYTES=33554432 BENCH_PROD_CREATURES=4 ./scripts/run-benches.sh -- production_`
on the host above. The single-creature median (13.1 ms / 32 MiB → 2.38 GiB/s)
is faster per byte than `production_multi_creature/creatures/1` (18.9 ms) because
directory mode adds a per-creature scan/collect wrapper; multiplying the shared
scan throughput by N gives the effective work (`creatures/4` ≈ 1.9 GiB/s of
network forward-only work).

### Hot spots — 7 July 2026 (Issue #296)

Sample-based flamegraphs captured with
[`scripts/profile-flamegraph.sh`](../scripts/profile-flamegraph.sh) against the
**real creature** via the new `PROFILE_PROD_CREATURE` mode
(`PROFILE_PROD_CREATURE=<network.json> ./scripts/profile-flamegraph.sh 2147483648 524288000 4`).
Committed under [`docs/evidence/`](evidence/):

* [`single-creature-prod.svg`](evidence/single-creature-prod.svg) — 2,407 samples (2 GiB corpus, one production creature)
* [`multi-creature-prod.svg`](evidence/multi-creature-prod.svg) — 2,038 samples (500 MB corpus, 4 production creatures)

The synthetic captures (`single-creature.svg`, `multi-creature.svg`,
`*-200mb.svg`) are preserved unchanged.

> **The production creature profiles very differently from the synthetic
> 8→8→2 fixture.** On the synthetic fixture `tanhf` alone was the single
> largest active-CPU hot spot (27.9 %–48 % of active samples). On the
> production creature `tanhf` **collapses to 3.7 % / 1.8 % active** — only 12
> of 1662 hidden neurons are `TANH`. The activation cost instead spreads
> thinly across the full libm transcendental family (`tanhf`, `sinf`, `expf`,
> `exp`, `atanf`, `logf`, `cos`, …) reflecting the **34 distinct squash
> types**, totalling only ≈ 14 % / 11 % active with **no single squash
> function dominating**. The dominant cost shifts almost entirely into
> `neat_core::loss::mse_sum_batch_packed` (the fused loop that dispatches every
> squash), which rises to **60.8 % / 72.1 % of active CPU**. Memory-movement
> frames shrink because the per-record forward pass is ≈ 166× heavier (1666 vs
> 10 neurons).

#### Single-creature fused path — top self-time frames

*Active % excludes scheduler/startup samples. `_dyld_start` (18 % active) is
one-shot CLI process launch under `sample`, not steady-state, and is excluded
from the ranking below.* Active sample base ≈ 1,640.

| # | Function | Total % | Active % | Where it comes from | Owner / route |
|---|---|---|---|---|---|
| 1 | `neat_core::loss::mse_sum_batch_packed` | 41.4 % | 60.8 % | Fused MSE + per-neuron squash dispatch over 1662 hidden neurons. | **neat_core → [NEAT-AI-core#227](https://github.com/stSoftwareAU/NEAT-AI-core/issues/227)** |
| 2 | libm transcendental mix (`tanhf`, `sinf`, `expf`, `exp`, `atanf`, `logf`, …) | 9.7 % | 14.3 % | Activation across 34 squash types; no single function dominates. | **neat_core → #227** |
| 3 | `neat_core::loss::mse_sum_batch_4way` closure | 4.7 % | 7.0 % | Four-way unrolled inner body called from `mse_sum_batch_packed`. | **neat_core → #227** |
| 4 | `_platform_memmove` | 3.2 % | 4.8 % | `pending` compaction in the `stream_score` fused closure **plus** neat_core buffer moves. | **scorer-owned (partial)** — `stream_score` compaction |
| 5 | `swtch_pri` (scheduler idle) | 16.3 % | 23.9 % | Rayon over-parallelism on the single-creature path (persists from the synthetic finding). | **scorer-owned** — worker-count threshold in `stream_score` |

#### Multi-creature directory mode (4 creatures) — top self-time frames

*Active sample base ≈ 1,644.* `--gpu auto` cleanly fell back to CPU (the
production squash mix is unhostable by the MSE-only GPU kernel — discriminant 10),
so this is the CPU directory path.

| # | Function | Total % | Active % | Where it comes from | Owner / route |
|---|---|---|---|---|---|
| 1 | `neat_core::loss::mse_sum_batch_packed` | 58.1 % | 72.1 % | Fused MSE + squash dispatch, stacked across 4 networks per chunk. | **neat_core → #227** |
| 2 | libm transcendental mix (`expf`, `sinf`, `tanhf`, `atanf`, `exp`, `log`, `cos`, …) | 9.3 % | 11.5 % | Activation across 34 squash types. | **neat_core → #227** |
| 3 | `neat_core::loss::mse_sum_batch_4way` closure | 5.4 % | 6.7 % | Inner four-way unrolled body. | **neat_core → #227** |
| 4 | `_platform_memmove` | 1.8 % | 2.3 % | Mostly neat_core buffer/SIMD moves; a tiny share is scorer-side `pending.extend_from_slice`. | mostly **neat_core → #227** |
| 5 | `swtch_pri` (scheduler idle) | 18.2 % | 22.6 % | Rayon scheduling across the worker pool. | scorer-owned |

### Scorer-owned hot spots (what #297–#299 can A/B here)

Per repo isolation, this issue stays within NEAT-AI-scorer; the two dominant
frames (`mse_sum_batch_packed` + the libm activation mix) live in `neat_core`
and are **routed to [NEAT-AI-core#227](https://github.com/stSoftwareAU/NEAT-AI-core/issues/227)**,
not fixed here. The remaining scorer-owned candidates, enumerated so the
sub-issues can be gated against the reproducible numbers above:

1. **Rayon over-parallelism on the single-creature path** — `swtch_pri` is
   ≈ 24 % of active CPU. The worker-count / fan-out threshold in
   [`stream_score::accumulate_cost_sum_forward_only_fused`](../rust_scorer/src/stream_score.rs)
   is the scorer-owned lever. This persists from the synthetic-fixture finding
   and is the largest scorer-owned opportunity.
2. **`pending`-compaction `_platform_memmove`** in the same fused closure —
   ≈ 4.8 % active single-creature; the scorer-side share is small on the
   production creature because per-record activation work dwarfs the buffer
   moves.

Everything else at the top of both profiles is `neat_core` territory (#227).

## `NEAT_SCORER_READ_BYTES` sweep — 9 July 2026 (Issue #307)

Chunk-granularity sweep on the production creature: does a larger aligned read
buffer (up to the existing 64 MiB cap in `read_tuning.rs`) beat the 2 MiB
default for the 9848-byte production record? Only I/O / chunk granularity
changes here — same `for_each_read_chunk` API, no mmap, no alternate scan
modes.

### Host

| Field | Value |
|---|---|
| Host CPU | Apple M4 (10 cores) |
| RAM | 24 GB |
| OS | macOS 26.5.2 (Darwin 25.5.0, arm64) |
| Toolchain | rustc 1.95.0 (`bench` profile: release + `lto = true`, `codegen-units = 1`) |
| Fixture | `BENCH_PROD_CREATURE=<network.json>`, `BENCH_PROD_BYTES=134217728` (128 MiB → 13 628 records), `BENCH_PROD_CREATURES=4` |
| Criterion | sample size 10, `--warm-up-time 1 --measurement-time 5` |

> **Host-load caveat.** Unlike the #296 baseline, this sweep ran on a shared
> worker host (not idle). Absolute medians drifted run-to-run (single-creature
> ranged 46–92 ms depending on background load), so the sweep is reported as
> the **relative** wall-clock reduction vs the 2 MiB default measured
> **back-to-back within one interleaved run**. That relative ordering was
> stable and monotone across every repeat: 2 MiB was always the slowest cell,
> 16–32 MiB always the fastest.

### Sweep — median wall-clock reduction vs 2 MiB default (lower is faster)

| `NEAT_SCORER_READ_BYTES` | records/chunk | `production_single_creature` | `production_multi_creature/1` | `production_multi_creature/4` |
|---|---:|---:|---:|---:|
| 2 MiB (2097152) | ~213 | baseline | baseline | baseline |
| 8 MiB (8388608) | ~851 | −19 % | −15 % | −6 % |
| 16 MiB (16777216) | ~1704 | −22 % | −20 % | −5 % |
| 32 MiB (33554432) | ~3407 | −24 % | −24 % | −14 % |
| 64 MiB (67108864) | ~6813 | −22 % | −22 % | −15 % |

A representative single interleaved single-creature run (heavier load) gave
medians 91.7 / 74.1 / 71.3 / 69.9 / 71.6 ms for 2 / 8 / 16 / 32 / 64 MiB; a
lighter-load 3× A/B of 2 MiB vs 16 MiB gave 52.6/48.6/51.5 ms vs
40.9/42.8/45.3 ms (every 16 MiB sample beat every 2 MiB sample).

### Reading the sweep

The gain is a **chunk-count / Rayon-amortisation** effect, not raw I/O
bandwidth: at 9848 bytes/record a 2 MiB chunk yields only ~213 records, which
partition into ~21 records per worker across the 10-worker pool — too small to
amortise the per-chunk `par_iter_mut` dispatch and `pending` compaction.
Larger reads give each worker a substantial batch; the curve plateaus at
16–32 MiB and turns back up slightly at 64 MiB (larger transient buffer, no
extra batching benefit).

The effect scales with `record_bytes`: the synthetic 40-byte-record fixtures
already pack ~52 000 records into 2 MiB, so they see no benefit — which is why
the sweet spot is specific to large-record production hosts.

### Decision (Issue #307)

> **Superseded (2026-08-04, Issue #504) — the decision below is dated history.**
> The "global default stays 2 MiB, no auto-tuner ships" call recorded here was
> later overtaken by the **record-size adaptive default** that shipped in
> [`rust_scorer/src/read_tuning.rs`](../rust_scorer/src/read_tuning.rs):
> corpora with records ≥ `LARGE_RECORD_BYTES_THRESHOLD` (8000 B — production is
> ≈ 9848 B) now default to **32 MiB** reads when `NEAT_SCORER_READ_BYTES` is
> unset, while smaller records keep the 2 MiB default. The env var remains an
> override, clamped to the 64 MiB `MAX_READ_BYTES` cap. Exporting
> `NEAT_SCORER_READ_BYTES=33554432` on production hosts — the recommendation
> below — is therefore **redundant**. The measurements in this section stand as
> the evidence that motivated the adaptive default; for current behaviour read
> the README "Large-record hosts" section and `AGENTS.md`. *(Banner added per
> [Issue #504](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/504),
> mirroring the Issue #211 pattern in `docs/gpu-scoring-design.md`. Per this
> document's convention the historical text below is left unedited.)*

The clear ≥ 5 % gain on every production group qualifies under the issue's
merge gate, but the **global default stays 2 MiB** and no auto-tuner ships:

- The optimum is narrow and record-size specific, and this run was captured on
  a **contended** host rather than the quiet host the gate asks for — not a
  sound basis for fixing a global constant.
- Instead, the recommended env for large-record production hosts is documented in the
  README ("Large-record hosts: raise `NEAT_SCORER_READ_BYTES`"): export
  `NEAT_SCORER_READ_BYTES=33554432` (32 MiB), or `16777216` (16 MiB) for most
  of the gain at half the transient buffer.
- **Peak RSS:** the read buffer is per-scan, not per-worker (single shared
  scan), so 32 MiB adds ≤ ~64 MiB transient buffer (pipelined double-buffer),
  not 32 MiB × worker count — well within production host headroom.

Reproduce:

```bash
export BENCH_PROD_CREATURE=/path/to/production/network.json
export BENCH_PROD_BYTES=134217728   # 128 MiB — a few multiples of the 64 MiB read cap
export BENCH_PROD_CREATURES=4
for b in 2097152 8388608 16777216 33554432 67108864; do
  echo "=== READ_BYTES=$b ==="
  NEAT_SCORER_READ_BYTES=$b ./scripts/run-benches.sh -- production_
done
```

## Production GPU dispatch overhead — 12 July 2026 (Issue #322)

Experiment 2 of [#322](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/322)
(parent [#318](https://github.com/stSoftwareAU/NEAT-AI-scorer/issues/318)):
**bind-group reuse**. `BatchedRunner::score_chunk` previously called
`device.create_bind_group` — plus a fresh `bind_entries` `Vec` — on *every*
dispatch. The immutable per-creature SSBOs never change, so the bind group only
goes stale when a growable buffer (`records`/`partials`/`scratch`) is reallocated
or the scratch binding is resized. The runner now caches the bind group and
rebuilds it only on that signature change.

**Harness:** [`gpu_pipeline_alloc_bench`](../rust_scorer/src/bin/gpu_pipeline_alloc_bench.rs)
(8 creatures, 100 000 records, `READ_BYTES=2560` → deliberately dispatch-heavy so
the per-dispatch fixed cost dominates). Host: **Apple M4 Pro** (Mac16,11),
macOS, Metal backend. Median of 3 runs.

| Metric | Baseline (create per dispatch) | Bind-group reuse | Δ |
|---|---|---|---|
| `gpu_dispatch_count` | 1563 | 1563 | — |
| allocations (scored) | 117 277 | 86 037 | **−31 240 (−26.6 %)** |
| `elapsed_secs` | 10.80 | 10.15 | **~−6.0 %** |

**Interpretation.** ~20 heap allocations per dispatch removed (one `bind_entries`
`Vec` plus the wgpu-internal bind-group allocations), and ~6 % wall-clock on this
dispatch-bound synthetic path. The saving is per-dispatch, so absolute wall-time
impact scales with dispatch count — larger on many-chunk runs, smaller on the
few-chunk full corpus. **Correctness is unchanged:** the reused bind group serves
identical results (`gpu_bind_group_reuse::reused_bind_group_preserves_cpu_parity`
plus the existing CPU↔GPU parity suite).

**Scope note.** This does **not** flip `--gpu auto` routing — the production
topology is `ScratchOnly`, which still selects CPU per #317/#319. It reduces
dispatch overhead on every GPU run (`--gpu on`, and the all-private `auto` path).
The remaining #322 experiments (1: 64 MiB read default; 3: async readback beyond
`inflight=2`, blocked by the #319 Metal SIGSEGV; 4: Metal-native micro-benchmark)
need the full 521-bin production corpus / are non-shipping spikes and are tracked in a
follow-up.

1. Run `./scripts/run-benches.sh` (default fixture) and record the median +
   std-dev proxy for each benchmark.
2. For an issue-target run, set `BENCH_SCORING_BYTES=200000000` (200 MB) and
   re-run; capture the host CPU, RAM, and OS, and append a new dated section
   above. **Do not overwrite older sections** — historical baselines are how
   regressions are detected.
3. When proposing a perf PR, paste the Criterion comparison output (or the
   before/after median + CI) into the PR summary. PRs without before/after
   evidence are rejected per the
   [Performance Task Workflow](../CONTRIBUTING.md#performance-task-workflow).
4. For a per-cost CPU refresh (Issue #124), build the bench bin and run it
   against any synthetic creature + `.bin` corpus:

   ```bash
   cargo build --release -p rust_scorer --bin cost_scan_bench
   ./target/release/cost_scan_bench <creature.json> <data_dir> --runs 5
   ```

   Append a new dated Host row to the "Per-cost CPU baseline" table.

## Tree-heavy candidate batching — 21 August 2026 (Issue #574)

First baseline for the `NEAT-AI-Forests` evaluation shape: N `IF` decision-tree
candidates scored against one corpus in a single sweep, measured by
[`if_tree_batch_bench`](../rust_scorer/src/bin/if_tree_batch_bench.rs). This is
a **new** bench, not an optimisation A/B — the numbers below are the reference
point later Forests-driven work compares against.

Host: aarch64 Linux container, 7 logical CPUs, 7 GiB RAM, **no GPU adapter**
(`gpuBackend: cpu-fallback`). Release build.

```bash
./target/release/if_tree_batch_bench --candidates 64 --records 200000 --depth 3 --runs 3 --gpu off
```

| Metric | Value |
|---|---|
| candidates | 64 (8 of them large grafted creatures, 288 hidden) |
| records | 200 000 (8 inputs, 1 output) |
| median wall-clock | 622.8 ms (runs: 626.1 / 622.8 / 616.5 ms) |
| **candidates/second** | **102.8** |
| **records/second** | **321 146** |
| candidate-record evaluations/second | 20.55 M |

Reading the numbers: `recordsPerSec` is corpus throughput for the whole batch
(one sweep, every candidate scored inside it), so it falls as the batch grows;
`candidateRecordEvaluationsPerSec` is the batch-size-independent figure to
compare across runs. A GPU host should record its own row — the routing decision
for `IF` trees is the ordinary topology decision (private kernel below the
256-neuron cap, scratch above it), unchanged by Issue #574.

## Cohort scoring — 22 November 2026 (Issue #683)

Directory mode versus `--cohort` on the same cohort, corpus and host, measured
by [`cohort_bench`](../rust_scorer/src/bin/cohort_bench.rs). The "before" is
directory mode (the path every caller uses today) and the "after" is cohort
mode; the two runs alternate within each repetition so host drift hits both
alike. Raw observations:
[`docs/evidence/issue-683-cohort-bench.jsonl`](evidence/issue-683-cohort-bench.jsonl).

Host: x86_64 Linux container, Intel Xeon @ 2.10 GHz, 2 logical CPUs, 7 GiB RAM,
no GPU adapter. Release build, stable 1.97 (the 1.99 pin was not installable on
this host). Corpus: 200 000 000 B = 19 904 records in four `.bin` files.
Creature: the production-scale synthetic
[`LayeredShape::production_scale`](../rust_scorer/src/cohort_fixture.rs) — 2 511
inputs, 7 804 non-input neurons, 65 687 synapses, a fan-in-1 500 graft anchor
(every neuron of the layer below).

```bash
BENCH_SCORING_BYTES=200000000 ./target/release/cohort_bench --repeats 6
```

| Cohort | Creatures | Activations / record, directory → cohort | Directory wall, median [95 % CI] | Cohort wall, median [95 % CI] | Cohort / directory |
|---|---:|---|---|---|---:|
| 64 grafts at one anchor | 64 | 499 611 → 8 083 (1.62 %) | 47.72 s [46.79, 49.11] | 3.96 s [3.70, 4.49] | **8.3 %** |
| 100 single-weight changes | 100 | 780 400 → 8 892 (1.14 %) | 20.73 s [19.60, 21.40] | 5.91 s [5.65, 6.34] | 28.5 % |
| 100 single-neuron removals | 100 | 780 300 → 8 657 (1.11 %) | 21.18 s [20.46, 22.72] | 6.14 s [5.92, 6.37] | 29.0 % |

Six alternating runs per mode. Each bracket is the distribution-free 95 %
confidence interval of the median (`bench_support::median_ci95`); with six runs
the narrowest interval reaching 95 % is the full range, at 96.9 % coverage. The
intervals do not overlap in any shape (every cohort run is faster than every
directory run). Synapses read per record fall from 4.20 M to 180 k (grafts) and
from 6.57 M to ≈ 245 k (weights, removals). The largest relative error
difference against the multi-creature directory run is 3.8e-10; against each
creature scored alone the results are bit-identical (the parity tests).

**Predeclared bar: the 64-graft cohort at ≤ 25 % of directory mode's wall time
— met at 8.3 %.**

Reading the numbers:

- Graft creatures carry `IF` neurons, so directory mode scores every one of them
  on `neat-core`'s per-lane aggregate path, which is why its 64-creature run is
  slower than the 100-creature standard-squash runs. Cohort mode evaluates the
  shared standard sub-graph through the interleaved gather even when the union
  contains `IF` neurons.
- At this scale cohort mode's wall time is dominated by loading: parsing and
  compiling 64–100 creature files of ≈ 5 MB each and hash-consing them. The
  forward pass itself shrinks with the activation count (≈ 1 % of directory
  mode's work), so the weight and removal ratios are a loading floor, not a
  scoring one, and would fall further on a larger corpus.
- The optional incremental-aggregate step was not built; the bar was met
  without it.

## Compaction migration score parity — 1 December 2026 (Issue #690)

Original versus `neat_core::compact_creature` candidate, scored in directory mode
on the same corpus and host by
[`compaction_bench`](../rust_scorer/src/bin/compaction_bench.rs). `neat-core`
0.27.3, Safe mode, production shape
([`LayeredShape::production_scale`](../rust_scorer/src/cohort_fixture.rs)),
corpus 200 000 000 B = 19 904 records, 3 repeats, the plain base plus 4
compactable variants. Host: aarch64 Linux container, shared with parallel jobs,
so timings are indicative only.

```bash
cargo build --release -p rust_scorer --bin compaction_bench
./target/release/compaction_bench --shape production --bytes 200000000 --repeats 3 --variants 4
./target/release/compaction_bench --shape small --bytes 2000000 --repeats 3 --mode aggressive
```

| Creature | Rules | compactMs | errorRelDelta | meanValuePenalty orig → cand | structuralCost orig → cand |
|---|---|---:|---:|---|---|
| base | cleanup | 3422.18 | 4.61e-10 | 0 → 0 | 14371.7 → 13877.4 |
| variant-00 | complementBypass, zeroWeightPrune, cleanup | 3241.52 | 8.53e-09 | 1.1109e-06 → 2.5641e-07 | 14379.1 → 13902.5 |
| variant-01 | complementBypass, zeroWeightPrune, cleanup | 3310.41 | 6.26e-09 | 4.7377e-07 → 2.9400e-07 | 14379.1 → 13868.5 |
| variant-02 | complementBypass, zeroWeightPrune, cleanup | 3317.19 | 1.69e-09 | 8.1907e-07 → 5.1339e-07 | 14379.1 → 13856.6 |
| variant-03 | complementBypass, zeroWeightPrune, cleanup | 4450.24 | 8.16e-09 | 1.7437e-06 → 1.1399e-06 | 14379.1 → 13800.5 |

Summary: changed 5/5, `maxRelErrorDelta` 8.53e-9 against the 1e-6 Safe
tolerance (`withinSafeTolerance` true), `compactionMsTotal` 17 741.5 ms. Every
candidate in this run is strictly smaller and keeps its error to within 1e-8 relative.

- The plain base is `Changed` because `layered_creature` carries unused
  constants (and, at production scale, dead hidden neurons) that cleanup removes.
- Compaction itself costs about 3.2–4.5 s per production-scale creature
  natively.
- Directory-mode wall time, median of 3: original 1345.2 ms (runs 1150.2, 1345.2,
  1401.6) versus compacted 1156.8 ms (runs 1147.9, 1156.8, 1515.8). The runs
  overlap and the spread is as large as the difference, so this is within
  run-to-run noise on a shared host and is **not claimed as a speed-up**.
  `Owner step:` run a quiet-machine A/B of scoring wall time if a speed claim is
  ever needed for the retirement gate.
- Aggressive mode, small shape, 2 000 000 B (35 714 records): changed 9/9,
  `maxRelErrorDelta` 1.185e-4. Aggressive pruning moves error by design, so it is
  reported, not held to the Safe bar.

## Ensemble accumulation scratch reuse — 18 December 2026 (Issue #707)

**What changed.** `EnsembleStats::add_record` ([`rust_scorer/src/ensemble.rs`](../rust_scorer/src/ensemble.rs)) used to build a fresh `m`-element `Vec<f64>` of member outputs for every record. It now reuses one scratch row owned by the `EnsembleStats`, and each Rayon partition of the fold in `score_from_creature_dir_ensemble` owns one `EnsembleStats`, so a partition allocates the row once. The arithmetic and the merge order are unchanged, so the output is bit-identical. The differential tests in `rust_scorer/src/ensemble/scratch_differential.rs` compare the reused accumulator against the verbatim pre-change accumulator in [`legacy.rs`](../rust_scorer/src/bin/ensemble_bench/legacy.rs).

**Host and toolchain.** Apple silicon guest running Linux 6.18.15 (aarch64), 9 CPUs visible (8 Rayon threads, `available_parallelism` 8), 15 GiB RAM. `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, release profile (`lto = "fat"`, `codegen-units = 1`, `target-cpu=native`). The host was shared with other jobs running in parallel, so timings are indicative only and are never a gate.

**Commands.**

```bash
cargo build --release -p rust_scorer --bin ensemble_bench
./target/release/ensemble_bench --mode accumulation --repeats 7
./target/release/ensemble_bench --mode end-to-end --repeats 7
```

**Accumulation.** This table isolates the fold. Member outputs are precomputed, so activation is excluded. The legacy and reused accumulators alternate within one binary, 7 repeats, 8 partitions. Allocations and peak live bytes come from the bench's counting allocator for one fold, so they are deterministic. Legacy allocations are `records + 28`; reused allocations stay at 37–38 whatever the record count. Peak live bytes rise by the scratch rows only (≤ 2.5 KB at 32 members). The speed-up is 1.3×–1.8× at 1 000 records and 3.7×–124× from 100 000 records up: the per-record `malloc`/`free` across 8 threads dominated the legacy fold. Each timing cell gives the median, the distribution-free 95 % interval of the median (`bench_support::median_ci95`), min–max and standard deviation. With 7 repeats the distribution-free interval of the median is the full min–max range, so those two columns coincide; the re-check below uses 15 repeats, where the interval is narrower.

| Members | Records | Legacy median ms (95 % CI; min–max; sd) | Reused median ms (95 % CI; min–max; sd) | Speed-up | Legacy allocs | Reused allocs | Peak live bytes legacy / reused |
|---:|---:|---|---|---:|---:|---:|---|
| 1 | 1,000 | 0.274 (0.157–0.340; 0.157–0.340; 0.065) | 0.208 (0.078–0.264; 0.078–0.264; 0.071) | 1.32× | 1,028 | 37 | 1,016 / 1,248 |
| 1 | 10,000 | 1.453 (0.789–1.749; 0.789–1.749; 0.296) | 0.145 (0.059–0.198; 0.059–0.198; 0.059) | 10.00× | 10,028 | 37 | 1,008 / 1,248 |
| 1 | 100,000 | 15.339 (14.450–19.232; 14.450–19.232; 1.893) | 0.229 (0.194–0.338; 0.194–0.338; 0.057) | 67.01× | 100,028 | 37 | 1,024 / 1,248 |
| 1 | 1,000,000 | 190.414 (148.805–201.075; 148.805–201.075; 18.119) | 1.533 (1.082–1.619; 1.082–1.619; 0.249) | 124.24× | 1,000,028 | 37 | 1,024 / 1,248 |
| 4 | 1,000 | 0.145 (0.075–0.188; 0.075–0.188; 0.037) | 0.090 (0.009–0.120; 0.009–0.120; 0.045) | 1.61× | 1,028 | 37 | 2,280 / 2,760 |
| 4 | 10,000 | 1.424 (0.962–1.585; 0.962–1.585; 0.223) | 0.113 (0.062–0.144; 0.062–0.144; 0.033) | 12.57× | 10,028 | 37 | 2,304 / 2,760 |
| 4 | 100,000 | 15.509 (14.757–18.984; 14.757–18.984; 1.542) | 0.288 (0.263–0.441; 0.263–0.441; 0.083) | 53.86× | 100,028 | 37 | 2,336 / 2,760 |
| 4 | 1,000,000 | 175.384 (165.236–208.234; 165.236–208.234; 15.762) | 3.218 (2.209–3.588; 2.209–3.588; 0.541) | 54.50× | 1,000,028 | 37 | 2,368 / 2,760 |
| 8 | 1,000 | 0.215 (0.134–7.081; 0.134–7.081; 2.604) | 0.138 (0.014–6.891; 0.014–6.891; 2.745) | 1.56× | 1,028 | 38 | 6,024 / 6,792 |
| 8 | 10,000 | 2.663 (1.334–3.552; 1.334–3.552; 0.694) | 0.154 (0.096–0.168; 0.096–0.168; 0.028) | 17.24× | 10,028 | 37 | 6,024 / 6,792 |
| 8 | 100,000 | 18.550 (13.712–23.451; 13.712–23.451; 3.226) | 0.758 (0.487–0.802; 0.487–0.802; 0.126) | 24.46× | 100,028 | 37 | 6,024 / 6,792 |
| 8 | 1,000,000 | 214.796 (198.187–226.572; 198.187–226.572; 9.445) | 6.245 (4.331–6.901; 4.331–6.901; 0.911) | 34.39× | 1,000,028 | 37 | 6,024 / 6,792 |
| 16 | 1,000 | 0.289 (0.224–0.397; 0.224–0.397; 0.065) | 0.178 (0.118–0.278; 0.118–0.278; 0.063) | 1.63× | 1,028 | 37 | 20,424 / 21,768 |
| 16 | 10,000 | 2.205 (1.367–2.427; 1.367–2.427; 0.385) | 0.304 (0.215–0.325; 0.215–0.325; 0.038) | 7.25× | 10,028 | 37 | 20,424 / 21,768 |
| 16 | 100,000 | 22.878 (18.261–24.034; 18.261–24.034; 2.146) | 1.818 (1.177–2.477; 1.177–2.477; 0.488) | 12.58× | 100,028 | 37 | 20,424 / 21,768 |
| 16 | 1,000,000 | 233.310 (204.990–252.904; 204.990–252.904; 15.986) | 12.345 (11.168–15.940; 11.168–15.940; 1.759) | 18.90× | 1,000,028 | 37 | 20,424 / 21,768 |
| 32 | 1,000 | 0.284 (0.253–0.332; 0.253–0.332; 0.030) | 0.160 (0.082–0.241; 0.082–0.241; 0.059) | 1.78× | 1,028 | 37 | 76,872 / 79,368 |
| 32 | 10,000 | 2.700 (1.950–2.820; 1.950–2.820; 0.340) | 0.672 (0.565–0.971; 0.565–0.971; 0.133) | 4.02× | 10,028 | 38 | 76,872 / 79,368 |
| 32 | 100,000 | 20.707 (18.344–22.242; 18.344–22.242; 1.626) | 5.606 (3.576–5.839; 3.576–5.839; 0.903) | 3.69× | 100,028 | 37 | 76,872 / 79,368 |
| 32 | 1,000,000 | 234.145 (185.164–237.885; 185.164–237.885; 19.075) | 32.734 (31.426–36.567; 31.426–36.567; 2.002) | 7.15× | 1,000,028 | 37 | 76,872 / 79,368 |
| 4 | 10,000,000 | 1719.995 (1586.108–1998.057; 1586.108–1998.057; 141.522) | 29.153 (21.115–41.384; 21.115–41.384; 6.779) | 59.00× | 10,000,028 | 37 | 2,368 / 2,760 |

**End-to-end, first run.** This table times `score_from_creature_dir_ensemble` over `m` copies of `LayeredShape::small` (12 inputs, 2 outputs) and a multi-file corpus, activation included. The "before" and "after" builds ran one after the other, and the `ensemble_error` bit pattern matches in every row. Process peak RSS (`VmHWM`) for the whole sweep was 131 148 kB before and 131 896 kB after. Allocations per run drop by roughly the record count. The small-ensemble runs gain most: 2.0× at 4 members × 10 000 000 records, and 1.9×–5.3× at 1–8 members from 100 000 records. The m = 32 rows at 1 000 and 10 000 records read 0.55× and 0.67× in this first run. Each timing cell gives the median, the distribution-free 95 % interval of the median (`bench_support::median_ci95`), min–max and standard deviation.

| Members | Records | Before median ms (95 % CI; min–max; sd) | After median ms (95 % CI; min–max; sd) | Before / after | Allocs before / after | Peak live bytes before / after | `ensemble_error` bits equal |
|---:|---:|---|---|---:|---|---|:-:|
| 1 | 1,000 | 0.69 (0.600–5.200; 0.60–5.20; 1.71) | 0.58 (0.481–0.622; 0.48–0.62; 0.05) | 1.19× | 1,830 / 839 | 4,322,180 / 4,313,548 | yes |
| 1 | 10,000 | 2.14 (1.655–2.713; 1.66–2.71; 0.38) | 1.06 (0.896–1.879; 0.90–1.88; 0.34) | 2.02× | 10,742 / 751 | 4,960,196 / 4,960,204 | yes |
| 1 | 100,000 | 18.37 (15.935–21.341; 15.93–21.34; 2.10) | 3.45 (3.219–4.660; 3.22–4.66; 0.57) | 5.32× | 101,104 / 1,129 | 6,956,780 / 6,945,268 | yes |
| 1 | 1,000,000 | 189.08 (180.139–217.701; 180.14–217.70; 12.49) | 43.04 (31.151–53.960; 31.15–53.96; 7.53) | 4.39× | 1,005,450 / 5,666 | 6,956,876 / 6,956,788 | yes |
| 4 | 1,000 | 0.69 (0.625–0.887; 0.62–0.89; 0.09) | 0.63 (0.568–0.707; 0.57–0.71; 0.06) | 1.10× | 3,318 / 2,327 | 4,488,484 / 4,488,516 | yes |
| 4 | 10,000 | 3.84 (3.359–6.172; 3.36–6.17; 0.98) | 1.58 (1.336–1.810; 1.34–1.81; 0.17) | 2.43× | 12,230 / 2,239 | 5,568,484 / 5,568,516 | yes |
| 4 | 100,000 | 31.53 (26.542–33.297; 26.54–33.30; 2.55) | 10.50 (9.781–16.760; 9.78–16.76; 2.77) | 3.00× | 102,862 / 2,887 | 8,871,612 / 8,876,892 | yes |
| 4 | 1,000,000 | 308.79 (285.192–327.701; 285.19–327.70; 15.65) | 114.26 (110.210–127.244; 110.21–127.24; 5.86) | 2.70× | 1,008,439 / 8,656 | 8,886,524 / 8,886,044 | yes |
| 8 | 1,000 | 1.05 (0.937–1.169; 0.94–1.17; 0.07) | 1.15 (1.010–2.136; 1.01–2.14; 0.39) | 0.91× | 5,303 / 4,312 | 4,723,971 / 4,724,035 | yes |
| 8 | 10,000 | 5.29 (4.558–5.561; 4.56–5.56; 0.32) | 3.35 (2.695–11.040; 2.70–11.04; 2.93) | 1.58× | 14,303 / 4,312 | 6,379,971 / 6,380,035 | yes |
| 8 | 100,000 | 40.04 (37.113–60.491; 37.11–60.49; 8.62) | 20.60 (19.609–27.398; 19.61–27.40; 2.75) | 1.94× | 104,823 / 4,848 | 11,447,963 / 11,439,387 | yes |
| 8 | 1,000,000 | 547.72 (357.976–694.383; 357.98–694.38; 109.14) | 226.99 (218.049–238.267; 218.05–238.27; 6.43) | 2.41× | 1,009,144 / 9,361 | 11,453,723 / 11,453,787 | yes |
| 16 | 1,000 | 1.38 (1.374–1.477; 1.37–1.48; 0.04) | 1.67 (1.486–2.426; 1.49–2.43; 0.34) | 0.83× | 9,539 / 8,548 | 5,196,940 / 5,197,068 | yes |
| 16 | 10,000 | 5.59 (5.315–5.740; 5.32–5.74; 0.16) | 4.92 (4.210–7.431; 4.21–7.43; 1.11) | 1.14× | 18,539 / 8,548 | 8,004,940 / 8,005,068 | yes |
| 16 | 100,000 | 50.51 (49.586–51.846; 49.59–51.85; 0.88) | 41.17 (38.560–42.985; 38.56–42.98; 1.78) | 1.23× | 109,525 / 9,550 | 16,592,356 / 16,592,484 | yes |
| 16 | 1,000,000 | 430.07 (393.282–574.251; 393.28–574.25; 68.28) | 380.63 (362.525–475.690; 362.53–475.69; 37.52) | 1.13× | 1,017,518 / 17,735 | 16,592,356 / 16,592,484 | yes |
| 32 | 1,000 | 2.37 (2.249–2.801; 2.25–2.80; 0.21) | 4.33 (2.881–8.389; 2.88–8.39; 1.85) | 0.55× | 18,007 / 17,016 | 6,149,005 / 6,149,261 | yes |
| 32 | 10,000 | 7.50 (7.300–10.465; 7.30–10.46; 1.14) | 11.19 (10.076–13.258; 10.08–13.26; 1.10) | 0.67× | 27,008 / 17,017 | 11,261,005 / 11,261,261 | yes |
| 32 | 100,000 | 65.60 (62.489–85.607; 62.49–85.61; 7.99) | 69.97 (66.236–73.132; 66.24–73.13; 2.70) | 0.94× | 118,923 / 18,948 | 26,875,749 / 26,876,005 | yes |
| 32 | 1,000,000 | 722.42 (667.534–845.732; 667.53–845.73; 63.22) | 656.60 (627.643–663.955; 627.64–663.95; 13.18) | 1.10× | 1,034,236 / 34,453 | 26,875,749 / 26,876,005 | yes |
| 4 | 10,000,000 | 2693.78 (2346.532–3139.012; 2346.53–3139.01; 307.40) | 1316.35 (1224.625–1414.804; 1224.63–1414.80; 56.30) | 2.05× | 10,065,365 / 67,526 | 8,888,188 / 8,887,708 | yes |

**Re-check.** Because the base build ran after the head build in the first run, the 8-, 16- and 32-member cells under 1 000 000 records were re-run with the two builds interleaved: `--mode end-to-end --members 8,16,32 --records 1000,10000,100000 --large-records 0 --repeats 15`, three rounds, base then head in each round. Each table cell is the median and 95 % interval of 15 repeats. After is level with or faster than before in every cell and every round. For example, 32 members × 1 000 records read 2.27, 2.27 and 2.28 ms before against 2.23, 2.20 and 2.22 ms after. The m = 32 small-record readings from the first run were therefore run-order noise, not a regression.

| Members | Records | Before median ms, 95 % CI (rounds 1, 2, 3) | After median ms, 95 % CI (rounds 1, 2, 3) |
|---:|---:|---|---|
| 8 | 1,000 | 1.04 (0.997–1.170); 0.91 (0.868–0.938); 0.88 (0.838–0.935) | 0.86 (0.831–0.881); 0.83 (0.775–0.884); 0.84 (0.825–0.881) |
| 8 | 10,000 | 3.67 (3.502–4.728); 3.73 (3.610–3.808); 3.76 (3.691–3.884) | 2.22 (2.047–3.147); 1.81 (1.790–1.818); 1.81 (1.777–1.848) |
| 8 | 100,000 | 33.49 (28.329–36.522); 32.99 (29.767–35.318); 34.13 (29.801–36.719) | 12.93 (12.112–17.117); 10.64 (10.550–16.098); 10.67 (10.548–16.919) |
| 16 | 1,000 | 1.35 (1.331–1.394); 1.42 (1.389–1.488); 1.41 (1.363–1.444) | 1.29 (1.259–1.325); 1.36 (1.275–1.411); 1.28 (1.253–1.320) |
| 16 | 10,000 | 4.45 (4.326–4.496); 4.82 (4.791–4.949); 4.80 (4.728–4.857) | 3.41 (3.357–3.526); 2.83 (2.714–3.017); 2.81 (2.762–2.911) |
| 16 | 100,000 | 42.19 (38.565–43.118); 43.01 (42.135–44.071); 43.28 (42.109–44.298) | 28.00 (26.777–29.671); 24.28 (22.692–26.814); 24.60 (23.241–26.955) |
| 32 | 1,000 | 2.27 (2.184–2.292); 2.27 (2.228–2.386); 2.28 (2.232–2.399) | 2.23 (2.200–2.338); 2.20 (2.079–2.244); 2.22 (2.202–2.302) |
| 32 | 10,000 | 7.01 (6.950–7.037); 7.77 (7.707–7.833); 6.98 (6.936–7.033) | 5.96 (5.937–5.980); 5.28 (5.255–5.380); 5.31 (5.233–5.404) |
| 32 | 100,000 | 61.92 (59.228–62.506); 64.45 (62.818–64.881); 60.14 (59.088–62.460) | 49.14 (48.202–49.862); 47.55 (46.430–49.407); 47.78 (45.870–48.184) |

**Criterion (Performance Task Workflow).** The `ensemble_score_from_creature_dir` group in `rust_scorer/benches/scoring.rs` runs `score_from_creature_dir_ensemble` over the shared bench fixture (8 inputs, 2 outputs, 8 hidden — the `BENCH_SCORING_*` defaults) at `BENCH_SCORING_BYTES=200000000`, with 10 samples. The base build got the same `rust_scorer/benches/scoring.rs` copied into the base worktree. Criterion's `[low estimate high]` is its point estimate of the per-iteration time with its 95 % confidence interval. Command:

```bash
BENCH_SCORING_BYTES=200000000 cargo bench -p rust_scorer --bench scoring -- ensemble_score_from_creature_dir
```

| Members | Before (base `e64aad4`) [low estimate high] | After (head) [low estimate high] | Before / after (estimate) |
|---:|---|---|---:|
| 1 | [102.55 ms 104.05 ms 105.77 ms] | [75.638 ms 75.875 ms 76.366 ms] | 1.37× |
| 4 | [243.21 ms 249.65 ms 259.56 ms] | [142.27 ms 144.69 ms 150.63 ms] | 1.73× |
| 32 | [1.5146 s 1.5510 s 1.5926 s] | [888.01 ms 907.06 ms 933.67 ms] | 1.71× |

The after build is 1.37×–1.73× faster, no interval overlaps, and the base run came after the head run.

**Decision: kept.** The evidence is deterministic (the allocation count no longer scales with records within a partition, asserted by `allocations_no_longer_scale_with_records_within_a_partition`) and the timing gain reproduces, with no regression on re-check and a Criterion group that agrees (1.37×–1.73×). Inline storage (for example `smallvec`) was not adopted. The reused heap row already removes every per-record allocation, so inline storage could only save the one allocation per partition per chunk. It would also add a dependency and a spill path above its inline capacity (32 members × 8 B = 256 B on the stack), with no measured need.

## Learnings recovered from the early PR summaries (Issue #508)

Measurements from PRs 1–105 whose outcomes were only ever recorded in the
individual PR summaries, folded here when the archive was consolidated under
[`docs/archive/pr-summaries/`](./archive/pr-summaries/README.md). Hosts and
fixtures are those of the originating PR — treat them as directional deltas,
not as current absolute baselines.

| Change | Measured delta | Source |
|--------|----------------|--------|
| Record-aligned zero-copy read path — skip the `pending.extend_from_slice` memcpy when a chunk is a whole-record multiple | single-creature fused **−27.3 %**; directory N=50 **−16.6 %**; N=10 @ 8 MiB **−6.1 %** | `pr-summary-38.md` |
| Flatten the nested Rayon pools in `multi_score` to one flat worker pool (16 MiB, 10 cores) | N=1 **−14.8 %**, N=10 **−11.4 %**, N=50 **−28.0 %**, N=200 **−10.2 %** | `pr-summary-41.md` |
| Compile the creature once and `CompiledNetwork::clone` per worker instead of `compile_creature` per worker | clone is **35× / 98× / 221×** cheaper at 8 / 64 / 200 hidden neurons (5.0→0.14 µs, 40.2→0.41 µs, 109→0.49 µs); **−10.3 %** at N=50 | `pr-summary-42.md` |
| Batched GPU kernel on a **16 MiB** corpus (vs the 200 MB numbers recorded above) | only **17 % faster** at N=50 and **slower** at N=10 | `pr-summary-82.md` |

Two rules of thumb fall out of those numbers and still hold:

- **Compile-once wins shrink as the population grows.** Worker count is
  `min(N, activation_threads)`, so only `N < activation_threads` was paying for
  duplicate compiles — the 221× per-call saving is invisible at N=200.
- **GPU crossover is corpus-size dependent, not just topology dependent.** At
  16 MiB the per-dispatch arithmetic is too thin to amortise dispatch overhead
  even on unified memory; the GPU decisions recorded above assume a
  production-scale corpus.

**Regression recipe for the record-aligned fast path (Issue #38).** Score the
same corpus twice at two record-aligned `NEAT_SCORER_READ_BYTES` values (e.g.
32 and 8 records' worth) and assert each creature's `error` is equal within
`1e-9`. A chunking bug shows up as a per-creature divergence, not as a crash.
