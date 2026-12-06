# CPU and GPU routing measurements

TextureCraft already checks whether an operation is eligible for GPU execution, honors CPU selection and retries an eligible failed bake through the CPU oracle. A non-ray map uses the CPU before a bake device is requested. This follow-up adds an opt-in performance calibration and queryable results. Production still chooses the bake tracer through the existing capability and preference path. [Bake selection](../../crates/engine/src/bake/mesh_map_command.rs) · [GPU fallback and non-ray routing](../../crates/bake/src/lib.rs) · [Using a calibration](performance-routing.md)

The [follow-through report](optimization-followthrough.md) records the bounded GPU transfers, lighting and interactive brush measurements on the updated branch.

## Original thresholds before bounded bake transfers

The final sweep made 1,188 paired attempts across 12 configurations. Both routes completed and passed the output comparison in 1,122 pairs. The GPU refused 66 submissions. Each size was attempted nine times. A band requires at least eight of those pairs to favor the same route by at least 10%, with support at adjacent sizes. A dash means the evidence did not establish a band.

| Workload and initial GPU state | CPU band, 1 worker | GPU band, 1 worker | CPU band, 8 workers | GPU band, 8 workers |
| --- | ---: | ---: | ---: | ---: |
| Closest hits, resident (rays) | 4–128 | 512–65,536 | 4–2,048 | 3,584–65,536 |
| Closest hits, device ready (rays) | 4,096–8,192 | 24,576–1,048,576 | 4,096–131,072 | 524,288–1,048,576 |
| Closest hits, cold (rays) | 32,768–262,144 | 524,288–1,572,864 | 32,768–1,572,864 | — |
| Chunked closest hits, cold (rays) | — | 524,288–4,194,304 | 262,144–3,145,728 | — |
| Complete AO, device ready (side in pixels) | — | 16–512 | — | 32–512 |
| Complete AO, cold (side in pixels) | 16–32 | 128–512 | 16–128 | 256–512 |

The next table shows elapsed medians on the eight-worker configuration. Empty timing cells denote a GPU refusal on every attempt. A result from a single size can still fall in the uncertainty interval.

| Operation | Work | Initial GPU state | CPU ms | GPU ms | Verified pairs |
| --- | ---: | --- | ---: | ---: | ---: |
| Closest hits | 2,048 | resident | 0.128 | 0.161 | 9/9 |
| Closest hits | 8,192 | resident | 0.421 | 0.206 | 9/9 |
| Closest hits | 32,768 | resident | 1.45 | 0.379 | 9/9 |
| Closest hits | 32,768 | device ready | 1.75 | 7.15 | 9/9 |
| Closest hits | 32,768 | cold | 1.69 | 112.82 | 9/9 |
| Closest hits | 262,144 | device ready | 11.07 | 9.91 | 9/9 |
| Closest hits | 4,194,304 | cold | — | — | 0/9 |
| Chunked closest hits | 4,194,304 | cold | 165.96 | 166.71 | 9/9 |
| AO map | 128² | cold | 48.62 | 119.10 | 9/9 |
| AO map | 128² | device ready | 48.90 | 5.17 | 9/9 |
| AO map | 256² | cold | 190.38 | 124.80 | 9/9 |

At 4,194,304 rays the unchunked GPU completed 0/18 attempts across both worker settings. The 65,536-ray chunks completed 18/18 and retained every hit, miss and result position. One chunk uses 2 MiB of input rows and 1 MiB of result rows, plus its readback staging. Both paths still return the full host-side output. The raw refusal reason was a GPU allocation failure during dispatch. Smaller submissions can also be refused as available memory changes.

For that cold chunked job, one worker took 1,265.66 ms on the CPU and 181.15 ms on the GPU. With eight workers, 165.96 ms on the CPU and 166.71 ms on the GPU fell inside the uncertainty band. The chunk size solved the observed allocation problem in both configurations. The timing benefit depended on CPU parallelism.

**Amortizing startup.** With eight CPU workers, the medians imply that 3 successive 128² AO bakes can recover the first device startup if later bakes reuse the device. At 32,768 closest-hit rays per job, the analogous estimate is 106 jobs if the scene and its buffers remain resident. These are estimates from separately measured first and repeated job costs. Interactive reuse, idle clocks and eviction need a direct sequence measurement before using either count as policy.

## What each measurement includes

The native release probe calls the same `RayScene::closest`, `bake` and `bake_on` entry points used by the application. The CPU owns the source geometry and BVH on entry. Both implementations return CPU-readable outputs. The timers include allocations, transfers, submission, waits and result conversion wherever the caller pays them. Fixture construction and output comparisons happen outside the timers. [Probe implementation](../../crates/render/examples/route_probe/native.rs)

| Workload | Measured operation | Output check |
| --- | --- | --- |
| `bake.closest` / `plane256-mixed-v1` | One batch against a generated 131,072-triangle plane. Seven of every eight rays hit distinct cell interiors in the repeating sequence and one points away. Work is measured in rays. | Every hit/miss, original triangle ID, distance and both barycentric coordinates are compared with the CPU result. |
| `bake.closest` / `plane256-mixed-chunk64k-v1` | Same rays and geometry. The GPU probe reuses one scene, submits up to 65,536 rays at a time and appends the returned hits into one ordered result. This is an experiment for a possible production change. | The unchunked CPU oracle checks the entire returned array with the same tolerances. |
| `bake.ao` / `material-ball-set0-64rays-v1` | A complete ambient-occlusion map for material 0 of the shipped Material Ball geometry, at 64 rays per covered sample and the default bake options. The unit is the square map’s side in pixels. | The probe checks the selected map, its dimensions, the actual tracer and all float values against the existing mean, P99 and outlier limits. |

A `cold` sample starts a fresh process with a fresh bake device and normal OS and driver caches. In `device_ready`, the same tracer has completed a tiny workload and released that scene. The timed job still prepares and uploads its target scene. The desktop viewport uses a separate device, so the baker's own initialization determines its state. In `resident`, the target scene and correctly sized query/readback buffers have already served the same batch. A whole AO bake constructs a scene per invocation, so its supported states are cold and device-ready. [Bake device ownership](../../crates/render/src/gpu_bake/gpu_baker.rs)

The runs used a Ryzen 9 5950X, a GeForce RTX 3070 with driver 620.73.04 and Linux Vulkan. Each worker configuration had the same eight physical cores available. The worker count applies to the CPU oracle and to Rayon work that prepares or unpacks GPU queries. The source inputs and the Rayon pool were ready when timing began. The driver randomized size order within each round and alternated which backend ran first at each size. Adapter identity, CPU affinity, binary SHA-256, compiler and OS are recorded with the samples.

## Other optimization candidates

The table records the findings before the follow-through. Items 1–3 now run in production. The large-ray and streamed-map comparisons measure their effect. Items 4–5 remain open, with the original allocation and CPU-bake measurements available for comparison. [Bounded ray transfers](optimization-followthrough.md#bounded-bake-transfers) · [Streamed seven-map bake](optimization-followthrough.md#streamed-seven-map-bake)

| Priority | Candidate | Evidence and next comparison |
| --- | --- | --- |
| 1 | Bound GPU query and readback buffers independently of the logical ray batch. | The bake shader already splits dispatches, while its input, output and staging allocations still span the logical batch. The chunked experiment above measures the effect of retaining one scene and reusing bounded buffers. Compare several chunk sizes, count readbacks and check order, cancellation, resource refusal and fallback before adopting it. [Dispatch and buffers](../../crates/render/src/gpu_bake/gpu_scene.rs) |
| 2 | Reuse prepared geometry within a streamed multi-map bake. | The streaming task invokes one map at a time. Each ray-casting map constructs a scene. The resident and warm-device curves quantify the value of avoiding an upload. Profile a real multi-map stream with low/high meshes and prove that material keys, backface flags and cancellation still apply to the correct scene. [Streaming task](../../crates/engine/src/bake/bake_task.rs) · [Per-map scene creation](../../crates/bake/src/lib.rs) |
| 3 | Remove the second host copy of GPU hemisphere queries. | The baker collects four 16-byte rows per query and concatenates that vector into another one before upload. At 1,048,576 queries the two allocations overlap by approximately 64 MiB. Try passing the contiguous fixed-size rows directly through the existing bytemuck API. Compare AO, thickness and bent normals, peak RSS and end-to-end bake time. The 64 MiB is a storage calculation. [Query packing](../../crates/render/src/gpu_bake/gpu_scene.rs) |
| 4 | Reduce cumulative allocation in 8K PNG import while preserving bounded growth. | The refactor saved 512 MiB at peak and 16.6% of decode time, but allocated about 512 MiB more cumulatively as the float buffer grew. Sweep reserve sizes using valid and truncated PNGs and the existing cook limits. This work is CPU-owned and independent of GPU routing. [PNG adapter](../../crates/formats/src/image_res.rs) |
| 5 | Profile the CPU cost of robust ray intersections on real meshes. | The seven-map CPU bake grew from 43.86 to 45.84 s after fixing the shared-edge miss. Count leaf visits and double-precision retries on the Material Ball and on sliver-heavy and ordinary meshes. Compare computing each leaf’s conservative extent during traversal with storing it once at build time. Include BVH size, cache effects and the full-resolution thickness comparison. [CPU intersection](../../crates/geom/src/bvh.rs) · [Bake timings and fidelity](optimization-results.md#full-resolution-bake-fidelity) |

Brush and compositor routing need separate measurements. For a brush, vary touched texels, dab count, pickup dependencies and whether the next consumer needs CPU pixels. For the compositor, vary dirty tiles, stack depth, filter halos and the cost of the final upload or readback. Measure the first visible result and sustained frames independently. The ray measurements apply to the documented bake workloads. [Brush and compositor workstreams](optimization-workstreams.md)

The follow-through measured 4K and 8K brush strokes through first feedback, active dragging and release. It also measured the 4K CPU mask blur and the 2K GPU blur stack across mixed-resolution tiles. A paired comparison on the same filter stack, dirty region and output boundary is still needed to establish a compositor crossover. [Brush measurements](optimization-followthrough.md#clone-and-smudge-on-mixed-resolution-uv-tiles) · [CPU filter slices](optimization-followthrough.md#end-to-end-cpu-slices) · [GPU filter regions](optimization-followthrough.md#distant-edits-on-the-gpu)

## Reproduction

The release probe accepts the feature, workload, initial device state, work size and which route runs first. For example, the following invocation measures a CPU-first resident pair of 512 rays on the local adapter and checks the results. The historical sweep alternated both orders across nine pairs at each size, using one and eight CPU workers. [Native probe](../../crates/render/examples/route_probe/native.rs) · [Calibration method](performance-routing.md)

```sh
cargo run --locked --release -p texturecraft-render --example route_probe -- bake.closest plane256-mixed-v1 resident 512 cpu
```

## Verification and scope

All 382 non-ignored render release tests passed. Fifteen opt-in cases were outside that invocation. Workspace formatting, the 15-crate layering check, strict all-target render Clippy, the 11 isolated Wasm package checks and an explicit Wasm compilation of the native probe's platform entry point passed. Five analyzer tests cover uncertainty, reversed winners, resource failures, duplicate or unbalanced pairs and independent feature producers.

All ten attempts in a separate software-Vulkan check reported the hardware baker's refusal, and the analyzer withheld a GPU band. The calibration profile rebuilt byte for byte from its inputs. Automatic local matching and an explicit environment lookup returned the same band. Unknown hardware, different worker counts, a new feature, refused work sizes and work above the sampled range all returned `measure`.

The timing evidence covers one discrete adapter on Linux. Integrated graphics, Metal, DX12, browser execution, power-saving modes, different meshes and data that stays on the GPU need their own profiles. The published work sizes and source geometry give a reproducible starting point for those measurements.
