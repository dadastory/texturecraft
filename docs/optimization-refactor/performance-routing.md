# Measuring when to use the CPU or GPU

Make the decision at the point where both implementations can return the same result to the caller. A bake that returns CPU pixels pays for readback. A viewport pass whose next consumer reads a GPU texture has a different cost. Record each boundary as its own workload. The tables below summarize measurements from one machine. The native bake probe in this checkout can reproduce individual timing pairs. [Current measurements](optimization-performance-targets.md) · [Earlier crossover analysis](routing-results.md)

## Read the measured intervals

On the measured RTX 3070 with eight CPU workers, resident closest-hit batches favored the CPU at 4–2,048 rays and the GPU at 4,096–65,536 rays. Preparing the scene or creating the device changes the crossover. Measure again for sizes outside those intervals or for a different adapter, worker count or fixture. Review the worker count, data ownership and device state alongside each recommendation. [Latest bake calibration](optimization-performance-targets.md#reproduction-and-verification)

On the 8K clone and smudge fixture with a 96-pixel brush and an active GPU compositor, CPU won for 13–193 inputs and GPU for 577–1,025. The 289- and 385-input samples were inconclusive. A recorded stroke has a known length. At pointer-down the live tool has no such information, so that table cannot select its initial route. [End-to-end stroke timings](optimization-performance-targets.md#where-a-longer-stroke-crosses-over)

The native lighting and regional repaint gates do run in the application. Lighting accounts for whether the compute pipelines already exist. Regional repaint compares the area saved after expanding and clipping the affected regions. [Lighting thresholds](optimization-followthrough.md#environment-lighting) · [Regional repaint](optimization-performance-targets.md#regional-filter-dispatch)

## Measure another feature

1. Choose a workload an implementation can recognize before making its decision. Include the options that materially change work, such as covered texels, mesh identity and complexity, rays per texel, dirty tiles or required output location. Define one work unit and version the fixture. For a stream of edits, measure the expected sequence as well as one isolated edit.
2. Force the CPU and eligible GPU versions of the same operation. Start from the same input ownership. Time through the first point at which the caller can consume the complete result. Verify the actual backend, output dimensions and observable result after stopping both timers. Use the existing numerical tolerance when floating-point routes differ.
3. Measure each state that the call site can actually reach. `cold` includes first device and pipeline creation. `device_ready` reuses the device and charges for preparing and transferring the scene. `resident` reuses scene data and appropriately sized working buffers. A resident scene that must grow its buffers warrants a separate state when that cost matters. Give asynchronous GPU-to-GPU work its own completion boundary.
4. Sweep realistic sizes on both sides of the expected crossing. Alternate which backend goes first, vary size order and collect repeated pairs with the same CPU worker count. Check explicit CPU selection, software fallback, budgets and correctness using their normal entry points. Benchmark rejected GPU submissions as refusals. Preserve the existing fallback on rejection.
5. Record the versioned fixture, per-pair order, measured durations and any refusal reason. The repository's native release probe accepts `FEATURE WORKLOAD STATE WORK cpu|gpu`. The last argument selects the route that runs first. It verifies hits or pixels and reports the actual worker count and tracer. [Probe source](../../crates/render/examples/route_probe/native.rs)

For example, run these commands in the same shell with a fixed Rayon worker count. In PowerShell set `$env:RAYON_NUM_THREADS = "8"`. Each timing command starts a fresh process and warms the scene for its resident pair. Swap the last argument to reverse the order.

```sh
export RAYON_NUM_THREADS=8
cargo run --release --locked -p texturecraft-render --example route_probe -- adapter
cargo run --release --locked -p texturecraft-render --example route_probe -- bake.closest plane256-mixed-v1 resident 4096 cpu
cargo run --release --locked -p texturecraft-render --example route_probe -- bake.closest plane256-mixed-v1 resident 4096 gpu
```

The checkout includes probes for closest-hit rays and full AO bakes. The original profile generator and lookup were local analysis tools. To reproduce an interval, collect the probe output for each size and apply the voting rule below. For another feature, first identify a harness that exercises its two output paths.

The original calibration used the following fields. They allow the CPU and GPU results to be compared for the same execution state.

| Profile input | Meaning |
| --- | --- |
| `environments.json` | Map from environment ID to CPU, workers, affinity where available, OS, adapter/backend/driver, toolchain and a digest of the measured executable. The digest identifies an uncommitted build as well as a committed one. |
| `environment,feature,workload,state,unit,work` | The environment, operation, versioned input and output contract, starting GPU state, unit and positive size. A different residency, fixture, worker count or implementation requires its own measurements. |
| `pair,first,status,cpu_ns,gpu_ns,reason` | A unique pair at that size, which route ran first, and either two verified positive durations or a GPU refusal with its reason and empty durations. A CPU fallback can complete a user job but cannot supply a GPU timing. |

## Interpret the bracket

The calibration called a size for one route when at least 80% of balanced pairs are at least 10% faster for that route. It required at least five pairs and two adjacent tested sizes to support an interval. Each size records the two time medians, vote and refusal counts, the median paired CPU/GPU time ratio and its median absolute deviation. A ratio above one favors the GPU. The percentages are engineering decision margins.

The CPU band begins at the smallest measured size. The GPU band ends at the largest comparable size before a refusal or an insufficient sample. A confident CPU win above a confident GPU win prevents publication of a single increasing crossover for the series. Such a result can motivate a more representative work unit or separate workloads. Keep the individual observations alongside the intervals so another contributor can check the calculation.

For a sequence that can reuse its device and scene, compare the measured first-job time plus `(jobs - 1) × resident job time` on **each** route. Measure the real sequence before adopting a predicted crossing. Include eviction, shader compilation, buffer growth and eventual readback if the caller incurs them. An isolated click and a sustained brush drag can make different choices.

For an eventual production Auto policy, check user preference, capability, data ownership and available memory first. Read known device and scene state without creating them to make the decision. Use a matching calibrated band only for its workload and valid sizes. In the uncertain interval, keeping the current route also avoids repeated uploads when work fluctuates. Validate transitions, cancellation and route reporting with deterministic behavior tests. Timing measurements stay in the release probe. [Production bake selection](../../crates/engine/src/bake/mesh_map_command.rs) · [CPU fallback](../../crates/bake/src/bake_passes.rs)
