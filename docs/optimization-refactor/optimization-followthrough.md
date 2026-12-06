# Optimization follow-through

This pass uses the local refactor immediately before the follow-through as its baseline. The earlier main-to-branch comparison remains in the [optimization report](optimization-results.md). Native timings use Linux release builds on a Ryzen 9 5950X and an 8 GiB RTX 3070 under Vulkan driver 620.73.04. The timing processes used eight physical cores, with the GPU timing workloads run in sequence. Other builds and software tests had separate CPU affinity on the same host.

The later [Rust style and optimization audit](optimization-style-audit.md) records the final source layout, the streamed-mesh validation change and the recalibrated executables. The tables below describe the preceding build.

## Bake and lighting changes

A bake now retains its immutable triangle metadata, ray frame and accelerator across streamed maps. A GPU ray submission covers at most 65,536 origins, with a smaller bound for limited devices. AO and thickness pack each group of results once and scatter them into their original pass order. Cancellation is checked between transfers. The CPU fallback still computes the entire affected map. Streaming reports the actual backends used by the ray passes.

A native viewport keeps showing its last complete environment while a worker prepares the requested replacement. It installs the diffuse coefficients and filtered texture together. Rapid selections cancel superseded work. Large imported environments can build their clamped source pyramid and GGX levels on the existing GPU. The built-in sky, software devices and the browser retain CPU preparation. Headless calls complete synchronously so that subsequent reads see the requested lighting. The CPU filter moves the sharp level into its output, saving one full-size RGB float copy.

The first 2K GPU lighting experiment exposed a wgpu staging allocation failure while creating a mapped uniform. The revised implementation uploads the sharp input once, uses bounded staging writes and builds the sampling pyramid on the GPU. A regression comparison covers every mip, HDR highlights, longitude wrapping and the poles.

## Filtered painting

The CPU scheduler queries dirty tiles within the current filter block and caps speculative work after a cache hit. Five candidate caps were tested on a 4K mask blur with eight workers and a 30 ms frame budget. Each entry is the median of three fresh processes. The selected cap is two tiles per worker.

| Maximum tiles per filtered chunk | Longest engine slice, ms | Time to finish, ms |
| ---: | ---: | ---: |
| 16 | 40.99 | 1,120 |
| 32 | 46.39 | 1,360 |
| 64 | 43.87 | 1,440 |
| 128 | 50.95 | 1,200 |
| 256 | 66.47 | 1,120 |

The GPU compositor can dispatch two distant paint groups separately. It expands each group by the stack's actual filter reach and keeps a single dispatch for edits that do not save enough area. Within the split regions, the comparison checks the full recomposite. Outside them it checks the previous display byte for byte. Full recomposition of the test fixture differed from the existing display at three untouched base-colour bytes by one quantization step.

## Bake route lookup

All 1,188 paired production and explicitly chunked probe attempts completed and matched their CPU references. The earlier sweep recorded 66 GPU refusals. The profile records exact measurements, hardware, worker count, process state and probe digest. Each sampled size has nine alternating CPU/GPU pairs. The lookup returns `measure` around crossings and for unrecognized environments. The bake preference and fallback rules remain in force. [Lookup instructions](performance-routing.md)

| Workload | CPU band, 1 worker | GPU band, 1 worker | CPU band, 8 workers | GPU band, 8 workers |
| --- | ---: | ---: | ---: | ---: |
| Closest hits, resident, rays | 4–256 | 512–65,536 | 4–2,048 | 4,096–65,536 |
| Closest hits, device ready, rays | 4,096–8,192 | 24,576–1,048,576 | 4,096–163,840 | 786,432–1,048,576 |
| Closest hits, cold, rays | 32,768–262,144 | 786,432–4,194,304 | 32,768–3,145,728 | — |
| 64-ray Material Ball AO, cold, side in pixels | 16–64 | 128–512 | 16–128 | 256–512 |
| 64-ray Material Ball AO, device ready, side in pixels | — | 16–512 | — | 32–512 |

A dash means the trials established no band for that route. The local lookup for 8,192 resident rays and eight workers returned the GPU band from 4,096 through 65,536 rays. With the same device and workers, the lookup selected CPU at 128 rays and returned `measure` at 3,072. The lookup fingerprint includes the measured executable. An overlapping Cargo build replaced an example executable during an earlier sweep. The final sweep repeated every pair using an immutable copy. The collector now detects replacement during a run.

## Bounded bake transfers

The alternating comparison below uses five fresh before/after process pairs per cell. The ray fixture has 131,072 triangles and a mix of hits and misses. Each successful GPU result was checked against the independently computed CPU hits. The resident cases keep geometry on the device and return hits to CPU memory. The device-ready case includes scene upload. The cold case also includes device and pipeline creation. Times are medians in milliseconds.

| CPU workers | Rays | State | Before GPU | After GPU | After CPU |
| ---: | ---: | --- | ---: | ---: | ---: |
| 1 | 4,096 | Resident | 0.183 | 0.178 | 2.041 |
| 1 | 65,536 | Resident | 0.853 | 1.032 | 20.911 |
| 1 | 262,144 | Device ready | 10.117 | 10.719 | 86.812 |
| 1 | 4,194,304 | Cold | Refused 5/5 | 220.116 | 1,353.305 |
| 8 | 4,096 | Resident | 0.201 | 0.227 | 0.301 |
| 8 | 65,536 | Resident | 0.758 | 0.696 | 2.729 |
| 8 | 262,144 | Device ready | 10.314 | 10.753 | 13.198 |
| 8 | 4,194,304 | Cold | Refused 5/5 | 196.024 | 184.287 |

Chunking recovered all ten previously refused large jobs. At 4.2 million cold rays the eight-worker CPU still finished sooner. Work size by itself cannot choose the fastest backend. The one-worker CPU took over six times as long as the GPU at that same size.

## End-to-end CPU slices

Five alternating before/after runs exercised the final two-tiles-per-worker policy. Each process rendered both stacks at 4K with a 30 ms engine budget. The “worst slice” column is the median of the five within-process maxima. These times exclude drawing and presentation.

| Stack | Worst slice before | Worst slice after | Total before | Total after |
| --- | ---: | ---: | ---: | ---: |
| Plain | 35.02 ms | 32.29 ms | 667 ms | 678 ms |
| Radius-8 mask blur | 72.18 ms | 46.44 ms | 1,240 ms | 1,290 ms |

The blur's worst slice fell 35.7%. Completion took 4.0% longer and the 30 ms budget still had overruns. The scheduler keeps the existing unlimited batch for headless work.

## Display initialization under memory pressure

The full-resolution CPU brush fixture exposed wgpu exhausting host-visible staging in a 4K display upload. Repeated neutral texture writes had retained every band until submission. Large textures now upload a single aligned 256 KiB band and the GPU copies it across the destination. Small placeholders still use a single write. A readback test checks sRGB bytes and half-float texels on an odd-width surface, including its final partial band. The filter benchmark independently reproduced a mapped uniform panic on the previous branch binary. Band uniforms now use an unmapped buffer under the existing allocation error scope so the compositor can perform its eviction retry. [Texture initialization](../../crates/render/src/renderer.rs) · [Compositor allocation](../../crates/render/src/gpu_composite/gpu_compositor.rs)

### Competing viewport uploads and paint retries

Two 4096 × 4096 triplanar fills each need a 128 MiB UV texture. With a 64 MiB input cache, the viewport stages one surface in 8 MiB slices and protects it until its set draws. An abandoned job releases its claim. A material or mask that runs out of GPU memory keeps its one retry and its smaller paint window across upload frames. A mask retry repaints the full preview into a fresh texture.

| Linux Vulkan check | Before, RTX 3070 (`a87e4134`) | After, RTX 3070 | After, llvmpipe |
| --- | --- | --- | --- |
| Two 4K sets, update when each published its material | Neither finished in 34 updates | 16 and 31 | 16 and 31 |
| Material, largest paint upload on the resumed attempt | 2,113 words | 913 words | 913 words |
| Mask, largest paint upload on the resumed attempt | 2,113 words | 913 words | 913 words |

The test completes the previous GPU submission between updates. Repeating the workload with two 8192 × 8192 sets and a 256 MiB cache produced complete, matching displays on updates 64 and 127 on both adapters.

Paint recovery uses a 1536 × 1536 surface and injects one allocation failure after a successful draw with a 2,113-word window. The recovered material and mask match their uninterrupted GPU readbacks byte for byte. A fresh edit uses the full window again. The tests also cancel the first of two competing uploads and interleave a mask draw with a material retry. [GPU regression tests](../../crates/render/src/renderer/viewport_composite_tests.rs)

Run the following command on a native GPU adapter to print the completion updates and paint-window sizes.

```sh
cargo test --release --locked -p texturecraft-render --lib viewport_composite_tests -- --test-threads=1 --nocapture
```

The clone and smudge benchmark waits for deferred GPU composites before reading the initial display, each drag sample and the committed row. In matched 4K clone runs with a 96-pixel brush, CPU, synchronous GPU and asynchronous GPU each changed 210 row bytes and touched 7,544 texels. Both GPU runs produced identical authored pixels across all 18 tiles. Compared with the CPU, 38 channel values differed by one 16-bit unit.

To repeat the asynchronous case, set `TC_PICKUP_ROUTE=gpu`, `TC_PICKUP_DIAMETER=96` and `TC_PICKUP_ASYNC=1` in the shell. The output includes the actual brush route, changed row bytes and how many display polls reported deferred work. [Pickup benchmark](../../crates/ui-egui/src/gpu/tests/pickup_benchmark.rs)

```sh
cargo test --release --locked -p texturecraft-ui-egui --lib bench_mixed_tile_pickup -- --ignored --test-threads=1 --nocapture
```

## Environment lighting

Five release processes measured source conversion, diffuse coefficients, GGX filtering, upload, and a wait for GPU completion. Each process already owned a viewport device. A fresh pipeline means a new application filter object. The driver could reuse its disk shader cache. The resident case also reused the application's compute pipelines. Every requested GPU run reported that compute actually ran. Mip zero matched the CPU half-float conversion exactly. The filtered mips were compared channel by channel with an absolute-plus-relative tolerance, including a bright seam and pole. [Benchmark and pixel comparison](../../crates/render/src/renderer/environment_filter.rs)

| HDR dimensions | CPU | GPU, fresh pipeline | GPU, resident pipeline |
| --- | ---: | ---: | ---: |
| 128 × 64 | 2.41 ms | 1.53 ms | 0.78 ms |
| 256 × 128 | 9.04 ms | 1.31 ms | 0.80 ms |
| 512 × 256 | 31.41 ms | 1.66 ms | 1.08 ms |
| 1,024 × 512 | 122.39 ms | 4.07 ms | 2.84 ms |
| 2,048 × 1,024 | 508.40 ms | 13.28 ms | 12.31 ms |

At 2K, resident compute reduced preparation time by 97.6%. The native policy starts a new compute pipeline at 131,072 imported texels and reuses it from 8,192 texels. The cold default leaves room for an empty driver cache and slower adapters. These are application thresholds with measurements on one physical GPU. Capability and allocation failures retain the CPU route. The background worker handles both native routes.

## Large projects and mesh import

The generated OBJ contains 524,288 triangles. Both builds imported the expected triangle count through the high-poly command. The 138 MiB archive contains the shipped Material Ball plus eight original, independently seeded 2K RGBA PNGs. Every timed open/save preserved all 22 binary entries, verified by SHA-256 after decompression. The numbers are whole-process medians of three alternating pairs on eight workers, including CLI startup. RSS is the kernel's maximum resident set size.

| Workload | Before | After | Peak RSS before | Peak RSS after |
| --- | ---: | ---: | ---: | ---: |
| High-poly import | 614 ms | 616 ms | 148.5 MiB | 158.5 MiB |
| Embedded-resource project open and save | 827 ms | 857 ms | 856.2 MiB | 864.5 MiB |

Both costs remain material. This pass did not demonstrate a reduction for either workload. The shared decoder and archive proposals remain in the [craft-libs plan](craft-libs-optimization.md).

## Streamed seven-map bake

The production streaming API rendered the generated Material Ball, with 16 rays for each selected hemisphere map. Five alternating process pairs per size and route began without a bake device. A counting tracer recorded each successful GPU scene upload. All seven maps were emitted and every float was hashed in emission order. The before and after digests matched within each route in all 20 pairs.

| Output size | Route | Before | After | GPU scene uploads | Peak RSS before → after |
| --- | --- | ---: | ---: | ---: | ---: |
| 64 × 64 | CPU | 24.53 ms | 25.03 ms | 0 → 0 | 19.2 → 19.2 MiB |
| 64 × 64 | GPU | 140.39 ms | 131.25 ms | 3 → 1 | 157.2 → 157.1 MiB |
| 256 × 256 | CPU | 294.20 ms | 294.09 ms | 0 → 0 | 75.2 → 75.5 MiB |
| 256 × 256 | GPU | 218.34 ms | 196.82 ms | 3 → 1 | 249.1 → 216.1 MiB |

The previous streaming summary reported CPU for both GPU workloads, despite three observed GPU scene uploads. The updated summary named the RTX 3070. On this fixture the CPU won at 64 pixels and the GPU won at 256 pixels. Two sizes locate a crossing between those cases without defining a general resolution threshold.

## Browser frame stalls and memory

Three fresh browser profiles per build and backend opened the shipped Material Ball through a native file drop. Each saved it through the application shortcut. All 12 saves preserved the mesh, layer identities, texture-set settings and all 14 binary payloads. Two animation callbacks after opening captured the long frame delayed by the synchronous load. Measurements describe a headless Chromium 158 browser. Its ANGLE renderer reported SwiftShader and the application confirmed the requested WebGPU or WebGL backend.

| Backend | Median longest open frame, before → after | Idle Wasm capacity, before → after | After-open Wasm capacity, before → after | After-open JS heap, before → after |
| --- | ---: | ---: | ---: | ---: |
| WebGPU | 7.15 → 6.83 s | 17.31 → 15.75 MiB | 219.25 → 151.44 MiB | 7.69 → 7.29 MiB |
| WebGL | 7.97 → 7.65 s | 21.00 → 20.44 MiB | 241.19 → 180.81 MiB | 3.67 → 3.69 MiB |

After opening the project, Wasm capacity fell about 31% on WebGPU and 25% on WebGL. Both backends still stalled for seconds. Wasm linear-memory capacity includes reserved reusable space. JS heap and graphics allocations are separate. A browser worker or chunked project-open experiment should measure first usable frame and the same save round trip before adoption.

## Distant edits on the GPU

Each cell is the median of five fresh release processes. Each process averaged five completed GPU submissions for the same blur/invert/blur stack at 2,048 × 2,048. The two-corner cases use the same operations and source pixels. One uses the formerly joined rectangle and the other dispatches two expanded regions. The timer includes compositor preparation, submission and a GPU fence. Viewport presentation and subsequent mipmap generation lie outside it. [Timed comparison and readback regression](../../crates/render/src/gpu_composite_udim.rs)

| Atlas | Full surface | One 128 × 128 edit | Two corners joined | Two corners split | Joined / split |
| --- | ---: | ---: | ---: | ---: | ---: |
| Uniform | 551.3 ms | 14.1 ms | 549.88 ms | 20.58 ms | 26.7× |
| Three UV-tile resolutions | 1,095.2 ms | 32.7 ms | 1,112.71 ms | 21.24 ms | 52.4× |

A full filter run also reproduced host-visible staging pressure outside the lighting path. The compositor now drains accumulated paint uploads in 8 MiB windows. Large brush UV-surface uploads use the same budget. The 4K/8K replay revealed this issue before the brush could bind its geometry.

## Clone and smudge on mixed-resolution UV tiles

Each stroke crosses the boundary between two UV tiles with a 2:1 resolution ratio. A visible layer instance depends on the painted source. The atlas is 4,096 × 2,048 or 8,192 × 4,096 and the viewport displays it at full resolution. Both timed paths use atlas-space padding. Each timing cell is the median of five fresh processes per route, alternating their order. All 80 processes completed on the requested route. A separate 16-run replay used the default 3D seam padding. Every GPU request reported the CPU compositor, and every pair produced identical authoring pixels. [Fixture](../../crates/ui-egui/src/gpu/tests/pickup_benchmark.rs)

The first-dab timer starts on a ready display and ends when a readback first shows new paint. The next 12 samples each wait for display work and a row readback. Their nearest-rank P95 is the slowest of the 12. Release times the engine commit, which leaves the authoring pixels on the CPU. Each process created its own device and could use the driver's disk shader cache. Each pair compares every stored RGBA16 component, including tiles present on only one route. The soft-edged clone differed by at most one level out of 65,535. Smudge differed by at most two levels at 4K and one at 8K. Both routes changed the same number of texels in every pair.

| Atlas width | Tool | Diameter, px | Changed texels | First visible, CPU / GPU ms | Drag P95, CPU / GPU ms | Release, CPU / GPU ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 4,096 | Clone | 32 | 834 | 2.67 / 59.46 | 1.54 / 0.46 | 0.04 / 0.68 |
| 4,096 | Clone | 96 | 7,544 | 4.58 / 60.84 | 2.80 / 0.89 | 0.09 / 1.06 |
| 4,096 | Smudge | 32 | 1,010 | 2.13 / 67.47 | 1.83 / 0.47 | 0.05 / 2.31 |
| 4,096 | Smudge | 96 | 10,802 | 3.31 / 68.88 | 2.87 / 0.85 | 0.07 / 2.69 |
| 8,192 | Clone | 32 | 834 | 3.41 / 163.53 | 2.20 / 0.48 | 0.07 / 2.35 |
| 8,192 | Clone | 96 | 7,540 | 8.73 / 166.90 | 3.12 / 1.01 | 0.11 / 2.76 |
| 8,192 | Smudge | 32 | 1,178 | 2.95 / 181.34 | 2.67 / 0.55 | 0.06 / 9.11 |
| 8,192 | Smudge | 96 | 9,230 | 7.10 / 180.74 | 3.32 / 1.01 | 0.09 / 9.71 |

Starting the clock before device creation and project setup changes the first-dab result. At 8K and 96 px the complete CPU/GPU smudge setup and first visible dab took 1,404.8 / 665.7 ms. After the display was ready, CPU was faster to show the first dab on all eight fixtures. During an active stroke the GPU was faster for both tools. Release included GPU readback and was faster on CPU. The lookup publishes these as separate phases. The two diameters support a 32–96 px interval for this fixture. The trials switched the display compositor and brush together. A hybrid policy that only switches the brush needs its own paired run.

The replay found separate memory failures during display initialization, source upload and 8K pickup allocation. The brush now streams upload batches and uses a one-texel placeholder for channel groups with no layers. A fast CPU also used to queue thousands of display-tile writes in one frame. The uploader now accounts for row alignment and schedules up to 16 MiB per frame while retaining the touched-tile and texture-set priorities. The regression checks that all pending tiles arrive exactly once. The diagnostic matrix before all fixes completed 14/40 CPU requests and 20/40 GPU requests. The final matrix completed 40/40 on each route. [Upload budget](../../crates/render/src/gpu_memory/upload_budget.rs) · [Pickup allocation](../../crates/render/src/gpu_brush/smudge.rs) · [Display scheduling and regression](../../crates/ui-egui/src/gpu.rs)

The physical mask checks found a regression in that allocation change. Preview validation required both channel families to have full-sized textures. Clone and smudge could show the old mask during the stroke, and a live colour clone could start on the GPU and continue on the CPU. The validator now checks the extent and layer count of every value or alpha the shader actually samples. The original mask tests exercise live and committed pixels. The resource test rejects a placeholder when a channel refers to it. The benchmark also verifies the stroke and display routes immediately before commit so a mid-drag fallback cannot supply a GPU timing. [Live brush validation](../../crates/render/src/gpu_composite/live_brush.rs)

The following 96-pixel cases include viewport construction, document setup and the initial full display. The cold-to-first column adds each trial's setup and first feedback before taking the median. Host RSS is the kernel high-water mark over five timing runs. Device memory is the median sampled high-water mark across three additional runs, polling the NVIDIA process counter on a 10 ms interval. The CPU route also owns GPU memory for the viewport. Sampling can miss a short-lived allocation.

| Atlas width | Tool | Display setup, CPU / GPU ms | Cold to first visible, CPU / GPU ms | Peak host RSS, CPU / GPU MiB | Sampled device peak, CPU / GPU MiB |
| ---: | --- | ---: | ---: | ---: | ---: |
| 4,096 | Clone | 558.4 / 312.8 | 563.1 / 373.0 | 411.6 / 350.8 | 332 / 348 |
| 4,096 | Smudge | 545.3 / 318.5 | 549.2 / 386.9 | 411.6 / 350.2 | 332 / 509 |
| 8,192 | Clone | 1,462.4 / 497.4 | 1,471.0 / 661.8 | 1,072.4 / 932.1 | 1,228 / 1,180 |
| 8,192 | Smudge | 1,398.3 / 485.0 | 1,404.8 / 665.7 | 1,072.8 / 931.8 | 1,228 / 1,759 |

The 8K GPU smudge used less host memory and more device memory than the CPU smudge on this card. The device cost matters when another texture set or viewport already occupies VRAM.

## Remaining measured costs and hardware coverage

The largest interactive stall measured here is opening the Material Ball in a browser. A chunked open or a worker needs to preserve the verified save round trip and improve the first usable frame on both web backends. The 4K CPU mask blur still overruns its 30 ms budget, and the 8K brush data makes first-stroke pickup preparation a separate target from sustained dragging. A direct hybrid replay would be needed to decide whether moving only pickup or only display work helps. A compositor crossover also needs identical filter stacks, dirty regions and output ownership on both routes.

The high-poly import and resource-heavy archive have similar or higher time and host memory after this pass. The earlier measurements also found cumulative allocation traffic in 8K PNG decoding and a throughput cost for robust intersections in the seven-map CPU bake. The shared-code candidates and the evidence required to justify changes remain in the [craft-libs plan](craft-libs-optimization.md). The local branch uses the existing craft-libs revision and egui stack.

Linux Vulkan covers one discrete GPU and a software implementation. Chromium used SwiftShader for the WebGPU and WebGL runs. Integrated graphics, Metal, DX12, hardware-accelerated browsers and physical pen-to-display latency still need measurements on their respective devices. The lookup requires an environment match before returning a performance band.

## Verification

| Check | Observed result |
| --- | --- |
| Workspace gate, `cargo xtask ci` | All five stages passed, including formatting, dependency layers, workspace Clippy with warnings denied, the workspace test suite and the isolated Wasm checks. The workspace reported 4,617 passed and 146 ignored. |
| Release suites for bake, engine, render and UI | `cargo test --locked --release` for these four packages reported 3,402 passed, zero failures and 131 ignored. The release build used the pinned fonts and translations. |
| Software Vulkan | All 13 focused tests passed across nine test groups on llvmpipe. |
| Physical Vulkan | Seven render tests and four UI tests passed on the RTX 3070. They cover bake parity and ray filters, every HDR filter mip, distant edits, neutral texels, mask and colour pickup, rapid light changes, complete display uploads and carried texture validation. |
| Calibration tools | Seven tests passed. They cover ambiguous samples, unsupported contexts, backend refusals, independent feature producers and changes to the executable during collection. The archived profiles rebuilt from all 1,188 ray/AO pairs and 160 brush phase pairs. Six local lookups verified CPU, GPU, the unresolved ray interval and an out-of-range brush size. |
| UI capture with release fonts and translations | All 54 opt-in tests passed. Each of 371 PNGs decoded and had a populated control-tree file. The initial capture used English-only build assets. Supplying the pinned translation catalog enabled the multilingual snapshot case. |
| Browser release | The Wasm artifact was 25,042,094 bytes against a 25,165,824-byte budget. All 12 WebGPU and WebGL open/save trials verified their project payloads. |

The verification plan describes the workloads and the output comparisons used for these measurements. [Verification plan](optimization-verification.md) · [Routing lookup](performance-routing.md)
