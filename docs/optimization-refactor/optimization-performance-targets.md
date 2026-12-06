# Interactive performance targets

The browser file-open stall, CPU filter scheduling and native pickup-brush preparation all involved TextureCraft code. The measurements use the shipped Material Ball, the engine's 4K filtered-mask fixture and a mixed-resolution paint layer with an instance. They exercise the existing egui, wgpu and craft-libs implementations. [Original audit](optimization-style-audit.md#performance-work-still-open)

## Browser project opening

The browser frame clock returned zero. The CPU compositor therefore kept taking dirty tiles after its frame budget had expired. In a symbol-bearing diagnostic build, Chromium attributed 6.15 s on WebGPU and 6.17 s on WebGL to tile compositing during open. The entire file handler accounted for roughly 0.13 s on each backend. These are inclusive samples from the diagnostic build. The release comparisons below time browser actions directly. [Viewport scheduling](../../crates/ui-egui/src/gpu.rs) · [Frame clock](../../crates/ui-egui/src/lib.rs)

The frame scheduler reads eframe's monotonic browser clock. During an unfocused project rebuild, the browser keeps displaying the material overview while the CPU prepares detail. When presentations are slow, it uses the measured interval between overview frames to allow a longer background slice, capped at 70 ms. A brush or focused region immediately restores the ordinary input budget and tile priority. [Display scheduler](../../crates/ui-egui/src/gpu.rs)

The table gives medians from three fresh processes per build, backend and metric. The save probe queues a real Ctrl+S 250 ms after dropping the project. Every round trip preserved the texture sets, layer structure and the 14 binary archive entries. The frame, save and full-detail probes ran separately. The last column times all 256 tile positions reaching each of eight 1K display textures. A three-second quiet interval confirms completion and is excluded from the time.

| Chromium backend | Longest frame during open, before → after | Drop to verified save | Last full-detail upload |
| --- | ---: | ---: | ---: |
| WebGPU, SwiftShader | 6.70 → 0.35 s | 7.08 → 0.74 s | 7.63 → 9.65 s |
| WebGL, SwiftShader | 7.17 → 0.73 s | 9.08 → 2.57 s | 11.04 → 30.83 s |
| WebGL, RTX 3070 | 6.30 → 0.35 s | 7.26 → 0.76 s | 7.19 → 8.95 s |

On software WebGL, the original blocking scheduler reached full detail in 11.04 s, the baseline in the table. The first responsive build used a fixed background slice and took 47.58 s. Adapting that slice to the interval between overview frames brought full-detail time to 30.83 s. Procedural noise accounted for about 3.8 s of the sampled CPU work and remains an application-side cost.

The physical WebGL tests used NVIDIA's OpenGL driver through ANGLE. This host's Chromium offered SwiftShader or no adapter for WebGPU. With a forced Vulkan browser compositor, Chromium reported a surface initialization failure on both builds. The prior build still submitted all tile positions. A build containing only the clock fix and the final build lost their WebGL contexts during open. The final diagnostic save preserved all 14 binary entries. The cause of the context loss remains open. The timing harness rejects these runs.

### WebGL overview and full-detail timing

The WebGL trace exposed two bursts of temporal anti-aliasing while the CPU was still composing the two Material Ball texture sets. The renderer drew the same overview from the same camera as many as 15 extra times per burst. On SwiftShader those mesh draws occupied roughly half a second of frame time apiece. WebGL now reuses the last image while the overview is stationary and full-resolution work is pending. Camera motion, new material data and focused painting can still redraw. The final image receives the full 16 samples. [Renderer](../../crates/render/src/renderer.rs) · [Viewport scheduling](../../crates/ui-egui/src/gpu.rs) · [Accumulation regression](../../crates/render/tests/headless.rs)

For a replay, serve each release build over loopback and open `/?webgl` in a fresh Chromium process. Record the reported ANGLE renderer. Drop the shipped Material Ball project into the same viewport with low-resolution material preview and temporal anti-aliasing enabled. Time three milestones from the drop.

| Milestone | How to observe it |
| --- | --- |
| First material frame | In the WebGL trace, identify the Material Ball mesh draw with a 128 × 128 overview texture bound. Record the next animation-frame callback. This is a presentation opportunity. Physical display latency is outside this measurement. |
| Verified save | In a separate process, queue Ctrl+S 250 ms after the drop and time the completed download. Compare the layer and texture-set structure and the SHA-256 of each binary archive entry. |
| Full detail | Record the last level-zero 64 × 64 tile submission after all 256 positions have arrived on each of eight 1K display textures. Exclude the three-second quiet interval used to confirm completion. Reject any run that loses its WebGL context. |

Each value below is the median of three fresh Linux Chromium 158 processes. The reviewed build (`2c9579f5`) and the fix alternated order. The archived blocking build from the original comparison then ran through the same probes. The 36 processes used the shipped Material Ball and eight pinned CPU cores. ANGLE identified SwiftShader on the software runs and an RTX 3070 on NVIDIA's OpenGL driver 620.73.04 on the hardware runs.

| WebGL adapter | Build | First material frame | Verified save | Full detail |
| --- | --- | ---: | ---: | ---: |
| SwiftShader | Archived blocking | 1.52 s | 9.25 s | 10.58 s |
| SwiftShader | Reviewed | 1.50 s | 2.67 s | 29.03 s |
| SwiftShader | Defer overview samples | 1.50 s | 2.27 s | 18.10 s |
| RTX 3070 | Archived blocking | 0.52 s | 7.38 s | 7.65 s |
| RTX 3070 | Reviewed | 0.52 s | 0.78 s | 9.83 s |
| RTX 3070 | Defer overview samples | 0.51 s | 0.79 s | 9.82 s |

SwiftShader reached full detail 10.93 s sooner (37.7%). Its three trials spanned 28.52–29.68 s before and 18.08–18.88 s after. The RTX 3070 ranges overlapped (9.35–10.65 s before and 9.59–10.27 s after). The hardware timings establish no full-detail speedup on this workload.

The first material frame appeared at similar times on all three builds. The blocking build could then stall before processing the save. Its SwiftShader saves took 2.20, 9.25 and 9.59 s, compared with 2.26–2.40 s on the fix. Against the blocking replay, full detail still took 7.52 s longer on SwiftShader and 2.17 s longer on the RTX 3070. Both builds with responsive input spread CPU tile preparation and uploads across frames.

On each adapter, a trace through final convergence contained 55 frames that drew the mesh on the reviewed build and 25 after the change. Both builds drew all 16 final samples. The settled 1280 × 663 captures matched pixel for pixel within each adapter. Each saved archive retained the layer and texture-set structure and all 14 binary entries.

#### WebGL detail uploads in the split viewport

The default layout draws the same material in a 3D view and a UV view. After the overview appeared, the previous build redrew both stationary views and regenerated mipmaps as each partial batch reached the GPU. The renderer now uploads the tiles on schedule and reuses each stationary view's last image until a material finishes. A camera change or UV zoom redraws that view immediately. Painting, focused tile requests and unrelated scene changes can also redraw. For a larger transfer, the renderer publishes intermediate detail on the batch that takes it to 1,024 tile writes since the last release. Four 1K display maps contain that many 64 × 64 tiles. This rule applies when the browser is using WebGL and has an overview on screen. [Viewport scheduling](../../crates/ui-egui/src/gpu.rs) · [Renderer](../../crates/render/src/renderer.rs) · [Renderer regressions](../../crates/render/tests/headless.rs)

The table compares the previous PR head (`42b4e84f`) with this change in 32 fresh Linux Chromium 158 sessions on eight pinned Ryzen 9 5950X cores. Five alternating pairs per adapter measured the first frame and full detail. Three additional pairs per adapter measured the save. Times are medians from dropping the shipped Material Ball project.

| WebGL adapter | First material frame | Verified Ctrl+S | Last full-detail upload | Full-detail change |
| --- | ---: | ---: | ---: | --- |
| SwiftShader | 1.52 → 1.55 s | 2.26 → 2.29 s | 18.13 → 16.51 s | 1.62 s sooner (8.9%), faster in 5/5 pairs |
| RTX 3070, NVIDIA OpenGL | 0.52 → 0.53 s | 0.78 → 0.79 s | 10.21 → 10.30 s | 0.09 s longer (0.9%), faster in 3/5 pairs |

SwiftShader's full-detail runs spanned 17.49–18.86 s before and 15.90–16.66 s after. The RTX ranges overlapped at 9.51–10.47 s and 9.87–10.59 s. The hardware trials establish no consistent change in load time. For context, the archived blocking replay above reached full detail in 10.58 s on SwiftShader and 7.65 s on the RTX. In that replay, processing the early save took 9.25 and 7.38 s respectively.

The trace through convergence drew the mesh on 24 → 19 frames on SwiftShader and 25 → 19 frames on the RTX. All four traces included the 16 final anti-aliasing samples. The settled 1280 × 663 images matched pixel for pixel within each adapter. All 32 timed sessions retained the project structure and all 14 binary archive entries on save. Median Wasm linear memory sampled after the uploads was 168.6 → 168.7 MiB on SwiftShader and 162.5 → 162.3 MiB on RTX. The release Wasm grew by 115 bytes to 25,085,383 bytes, within the 24 MiB package limit.

Separate WebGL readbacks matched all 11 mip levels of all eight display textures on each adapter. In those runs, a wheel event reached the application after the first material's tile uploads. The 3D view on SwiftShader drew the mesh 66 ms after event delivery. The UV view on RTX drew it after 38 ms. Both redraws occurred before the second material finished. The renderer regression also checks that zooming during an unfinished material shows the same detail as a fresh view.

Use the three milestones above to repeat the comparison with the default split layout. Alternate the order of the two release builds and start a fresh browser for each trial. Record the first material frame and the last full-detail upload in the same run. Count each animation frame that issues a 49,152-index mesh draw once, even if both views draw. Time the early Ctrl+S in a separate run so the download does not affect the render timing.

To verify image quality, let the mesh finish its 16 final samples and compare the settled screenshots on each adapter. Identify the eight 1K display textures by their 256 distinct level-zero tile positions. Attach each mip level to a WebGL framebuffer, read it with the driver's supported format and type, then compare its SHA-256 to the same texture and level on the previous build. To check interaction, send a wheel event over a viewport during a partial upload and record the tile count at the next mesh draw.

## CPU filter slices

The scheduler previously sized the next batch from the last batch alone. A cheap hit on a prepared blur field could be followed by a field rebuild with little time left in the frame. Finite slices now keep an estimate of recent rebuild cost per texture set and leave headroom before starting another batch. Unbounded engine updates still run through completion. The fixed-point blur reuses row scratch within Rayon jobs, releases the first full field after transposing it and converts the final transpose directly into the output. Wrapping and the order of integer rounding are preserved. [Scheduler](../../crates/engine/src/session.rs) · [Blur implementation](../../crates/compose/src/eval.rs)

Nine alternating pairs rebuilt the same 4K texture set. Each trial records its slowest slice. The total sums back-to-back slice work and excludes time spent waiting for the next frame. More slices can extend full-detail latency when the application draws only one per frame.

| 4K workload | Median slowest slice, before → after | Slowest across all nine | Trials within 30 ms | Median slices | Median total work |
| --- | ---: | ---: | ---: | ---: | ---: |
| Blurred mask | 46.62 → 25.23 ms | 53.49 → 27.89 ms | 0/9 → 9/9 | 40 → 106 | 1.37 → 1.33 s |
| Unfiltered control | 33.13 → 28.87 ms | 37.90 → 30.19 ms | 0/9 → 7/9 | 23 → 27 | 679 → 692 ms |

## Regional filter dispatch

The 1K fixture paints two 64 × 64 Base Color tiles beneath blur, invert and blur. Each route starts with the original GPU display restored and fenced. The CPU route recomputes the affected tiles, packs the display maps, uploads them and waits for completion. Both GPU routes upload the edited source and wait for the display update. The verifier reads both changed Base Color tiles after timing and checks every byte against the CPU result. The separate full-display oracle also checks the unchanged surroundings. [Filter fixture and oracle](../../crates/render/src/gpu_composite_udim.rs) · [Routing rule](../../crates/render/src/gpu_composite/composite_program.rs)

The runtime compares areas after expanding both regions by the filter footprint, applying the display scale and clipping to the texture. A neighbourhood filter can split when it saves a third of the joined area and at least one display tile. A pointwise repaint keeps the half-area threshold. This gate chooses how to issue an eligible GPU repaint. The CPU/GPU profile separately records ownership and transfer costs.

The original base-level measurements below end when level zero of the display texture is ready. Each offset has 18 matched trials across three release processes and all six route orders. At a two-tile diagonal separation the prior gate joined the regions. Splitting was at least 10% faster in all 18 pairs. The new gate selected the faster median strategy at every sampled offset. The largest observed difference from CPU Base Color was one 8-bit level.

| Diagonal offset | Joined / separate area in pixels | CPU + upload | Joined GPU | Separate GPU | Runtime |
| ---: | ---: | ---: | ---: | ---: | --- |
| 1 tile | 50,176 / 51,200 | 29.44 ms | 11.23 ms | 17.97 ms | Join |
| 2 tiles | 82,944 / 51,200 | 31.67 ms | 26.40 ms | 18.07 ms | Split |
| 3 tiles | 123,904 / 51,200 | 46.47 ms | 31.38 ms | 18.51 ms | Split |
| 4 tiles | 173,056 / 51,200 | 65.45 ms | 39.45 ms | 18.67 ms | Split |
| 6 tiles | 295,936 / 51,200 | 86.84 ms | 64.56 ms | 18.55 ms | Split |
| 9 tiles | 541,696 / 51,200 | 168.70 ms | 89.59 ms | 19.11 ms | Split |
| 12 tiles | 861,184 / 51,200 | 300.73 ms | 137.81 ms | 16.49 ms | Split |

### Repaint through a submitted viewport frame

The review replay includes mip regeneration and a 512 × 512 UV view on every route. Each trial restores and draws the original, waits for the device, applies the edit, submits the next view and waits again. The times are medians of 18 observations per route and offset on the RTX 3070 with eight Rayon workers on Linux logical CPUs 0–7, across three optimized `verify` processes. The six route orders ran in each process. At a two-tile offset, splitting was at least 10% faster in all 18 pairs. The routing choice matched the faster GPU median at every sampled offset.

| Diagonal offset (tiles) | CPU + upload + view | Joined GPU + view | Split GPU + view | Faster GPU route |
| ---: | ---: | ---: | ---: | --- |
| 1 | 54.89 ms | 14.31 ms | 21.39 ms | Join |
| 2 | 66.94 ms | 30.48 ms | 21.47 ms | Split |
| 3 | 97.77 ms | 36.83 ms | 21.82 ms | Split |
| 4 | 113.09 ms | 44.28 ms | 22.02 ms | Split |
| 6 | 184.13 ms | 73.05 ms | 22.58 ms | Split |
| 9 | 322.07 ms | 95.13 ms | 22.42 ms | Split |
| 12 | 458.58 ms | 108.21 ms | 17.86 ms | Split |

The renderer tracks the rectangles actually written. Each mip level expands the filter footprint, clips to the texture and merges the rectangles where they meet. The regression compares the regional Base Color mip chain with a full redraw. Reproduce the table with three invocations of `cargo test --profile verify --locked -p texturecraft-render --lib bench_filter_region_routes -- --ignored --nocapture` and eight Rayon workers. [Benchmark and mip oracle](../../crates/render/src/gpu_composite_udim.rs)

## Cold viewport UV surface upload

An 8,192 × 8,192 surface uses 512 MiB for triangle IDs and packed barycentrics. The viewport submits up to 8 MiB per upload call and gives input processing a turn while the GPU completes that submission. The renderer keeps the previous display until the new surface is ready. Headless callers can complete the same transfer in one call.

| RTX 3070, eight CPU workers | Calls to finish | Median longest call | Median total through final GPU fence |
| --- | ---: | ---: | ---: |
| Synchronous upload | 1 | 155.32 ms | 155.57 ms |
| Viewport upload | 64 | 13.54 ms | 241.60 ms |

These are three cold surfaces per route, alternating which route ran first in each pair. The longest caller stall fell 91.3%. Total upload time rose 55.3% in this run. The harness fences between calls and excludes the event-loop delay a real viewport can introduce. Run `cargo test --profile verify --locked -p texturecraft-render --lib bench_cold_surface_upload -- --ignored --nocapture` to measure both boundaries on another adapter. [Upload benchmark](../../crates/render/src/gpu_composite/gpu_compositor.rs)

## Committed tiles in a solo view

The CPU scheduler reserves progress for a committed tile while new edits arrive. It measures the settling allowance from the first settling work, so preparing a large solo project cannot spend it before a tile runs. In headless Chromium, the WebAssembly engine settled all 42 committed tiles of a 2,048 × 2,048 project with 514 layers in 23 updates. The replay marked a separate tile dirty on every update and used the browser clock with a 6 ms budget. The median update took 4.7 ms and the longest took 5.8 ms. This measures the engine update within the browser. The deterministic regression drives setup past the frame budget and checks the composed pixels against a full update. [Scheduler regression](../../crates/engine/tests/session.rs)

## Clone and smudge

A UV dab without a projected stencil needs to know whether a texel is covered. The GPU brush now reuses the compositor's one-bit coverage map. This replaces an eight-byte triangle and barycentric record per texel for this path. On the 8,192 × 4,096 fixture, those inputs occupy 4 MiB and 256 MiB respectively. World dabs and projected stencils use the geometry path. Both ordinary painting and recorded paint replay carry the UV placement information to the device. [Brush startup](../../crates/render/src/renderer.rs) · [Coverage packing](../../crates/render/src/gpu_composite/gpu_compositor.rs) · [Brush shader](../../crates/render/src/shaders/brush.wgsl)

The replay times a 13-input stroke in fresh processes after display setup. A fenced display submission and a visible row readback follow every input. Commit materializes the authored tiles. The transfer case starts on the GPU, reads back coverage, carried channels and smudge trails midway through dragging, then continues painting on the CPU while the compositor stays on the GPU. The CPU brush and CPU compositor supply the stored-pixel reference. All routes ultimately upload or render to a display texture on the same adapter. [Replay](../../crates/ui-egui/src/gpu/tests/pickup_benchmark.rs)

For a 96-pixel brush on the 8K fixture, GPU first-feedback time fell from 159.82 to 107.64 ms for clone and from 178.88 to 126.45 ms for smudge. GPU dragging was fastest. Through commit, a CPU brush with a GPU compositor won these short strokes. Medians below use five fresh processes per route. The last column includes all 13 inputs and CPU-visible commit. Each drag P95 is the slowest of 12 synchronized drag inputs. These historical commit timings end when the authored tiles reach the CPU. The replay also reports `visible_commit_ms`, measured from pointer-up through the final drained display and row readback. In a separate 13-input, 96-pixel clone replay at 8K, CPU commit and visible commit took 0.80 and 9.81 ms. The GPU route took 2.80 and 3.51 ms. Both changed 211 row bytes and 7,540 authored texels. Those four timings each come from one run.

| Tool | Brush / compositor | First feedback | Drag P95 | Commit | Through commit |
| --- | --- | ---: | ---: | ---: | ---: |
| Clone | CPU / CPU | 7.58 ms | 2.76 ms | 0.10 ms | 20.82 ms |
| Clone | CPU / GPU | 6.31 ms | 1.52 ms | 0.11 ms | 13.45 ms |
| Clone | GPU / GPU | 107.64 ms | 0.93 ms | 2.55 ms | 114.55 ms |
| Clone | GPU to CPU / GPU | 107.06 ms | 4.10 ms | 0.11 ms | 116.42 ms |
| Smudge | CPU / CPU | 6.39 ms | 3.06 ms | 0.09 ms | 16.84 ms |
| Smudge | CPU / GPU | 4.63 ms | 2.47 ms | 0.10 ms | 10.61 ms |
| Smudge | GPU / GPU | 126.45 ms | 1.03 ms | 9.74 ms | 138.94 ms |
| Smudge | GPU to CPU / GPU | 125.90 ms | 11.41 ms | 0.09 ms | 141.88 ms |

The 8K handoff itself took 2.35 ms for clone and 9.60 ms for smudge. Across both brush sizes and both atlas sizes, all CPU-brush/GPU-compositor strokes matched the reference exactly. The largest stored difference for GPU strokes was one 16-bit level for clone and two for smudge. Handoffs were exact for clone and within two levels for smudge.

Separate runs sampled the GPU driver's per-process memory counter every 10 ms. These are median observed peaks across three processes per route at 96 pixels. They include the application's display allocations. The handoff can retain the earlier GPU peak even after the stroke returns to the CPU.

| Atlas / tool | CPU brush + CPU compositor | CPU brush + GPU compositor | Previous GPU brush | Current GPU brush | GPU-to-CPU handoff |
| --- | ---: | ---: | ---: | ---: | ---: |
| 4K clone | 332 MiB | 160 MiB | 364 MiB | 284 MiB | 284 MiB |
| 4K smudge | 332 MiB | 160 MiB | 509 MiB | 437 MiB | 437 MiB |
| 8K clone | 1,228 MiB | 568 MiB | 1,196 MiB | 924 MiB | 924 MiB |
| 8K smudge | 1,228 MiB | 568 MiB | 1,757 MiB | 1,495 MiB | 1,492 MiB |

### Where a longer stroke crosses over

With the GPU compositor already active, both tools earned a CPU-brush interval of **13–193 inputs** and a GPU-brush interval of **577–1,025 inputs** on this machine. At 289 and 385 the timing margin was too small for the profile's agreement rule. Comparing a CPU brush *and CPU compositor* against an all-GPU route yielded a different boundary, with CPU supported at 13–49 and GPU at 193–1,025.

| Inputs | Clone, CPU brush | Clone, GPU brush | Smudge, CPU brush | Smudge, GPU brush |
| ---: | ---: | ---: | ---: | ---: |
| 13 | 13.5 ms | 113.8 ms | 10.6 ms | 137.4 ms |
| 49 | 39.6 ms | 127.6 ms | 37.2 ms | 149.3 ms |
| 193 | 140.0 ms | 180.5 ms | 143.7 ms | 195.7 ms |
| 289 | 205.0 ms | 214.0 ms | 211.8 ms | 226.4 ms |
| 385 | 271.2 ms | 248.2 ms | 280.0 ms | 258.4 ms |
| 577 | 403.5 ms | 319.4 ms | 416.4 ms | 318.5 ms |
| 769 | 541.1 ms | 392.3 ms | 561.2 ms | 380.0 ms |
| 1,025 | 713.1 ms | 483.3 ms | 743.8 ms | 466.3 ms |

All four columns use the GPU compositor and include the first input, each synchronized visible update and commit. Five fresh process pairs per size used the same repeated drag over the authored source. A recorded stroke can look up its known length. At pointer-down the live tool cannot know the final length, and the handoff measurements show a real cost to changing its mind. Live painting retains its eligibility and fallback policy. Measure again for the uncertain middle, unknown hardware or a workload outside the measured interval. [Calibration guide](performance-routing.md)

## Larger inputs and shared code

A single high-poly source can share its immutable geometry with the merged baker input. Multiple sources still merge material indices and submesh offsets, and partial vertex attributes still follow the normal padding path. The image adapter also sizes its first fallible output reservation from the validated row, supplied file length and packed pixel budget. It continues decoding through the pinned craft-libs PNG reader. [Bake input preparation](../../crates/engine/src/bake/bake_meshes.rs) · [PNG decoding](../../crates/formats/src/image_res.rs)

The local CLI previously held a complete encoded archive while constructing the session, then built a complete ZIP in memory again when saving. It can use the same file-backed reader and atomic writer as the desktop. The reader checks the open file's length again at completion. Confined automation continues through the authorized directory handles. Eight embedded 2K RGBA8 resources still account for 512 MiB of decoded RGBA floats in a live session, in addition to the encoded resources the document keeps for saving. [CLI project I/O](../../crates/automation/src/headless.rs) · [Archive reader](../../crates/formats/src/project_file/mod.rs) · [Image ownership](../../crates/engine/src/resource_cmds.rs)

Seven alternating release CLI pairs per workload verified the triangle count or all 22 binary archive entries. In a separate seven-pair series before the local streaming change, the archive used about 856 MiB on both builds. That earlier mesh series showed a 20.9 MiB RSS reduction. The final comparison below shows an 8.1 MiB reduction for the same mesh.

| CLI workload | Median time, before → after | Median peak RSS, before → after |
| --- | ---: | ---: |
| 524,288-triangle high-poly import | 562 → 555 ms | 146.7 → 138.6 MiB |
| 138 MiB archive open and save | 731 → 613 ms | 856.3 → 724.3 MiB |

Two series of five alternating PNG decode pairs produced identical float-pixel digests. Six independent heap profiles per build and size measured cumulative allocation. The large input was already in memory before the timer started. Peak RSS includes that input and the final image.

| RGBA16 PNG | Median decode, before → after | Cumulative allocation | Allocation count | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| 2,048² | 82.9 → 80.3 ms | 158.5 → 156.6 MiB | 34 → 25 | 96.8 → 96.9 MiB |
| 8,192² | 1.51 → 1.40 s | 2,588.6 → 2,076.7 MiB | 37 → 25 | 1,566.2 → 1,566.1 MiB |

The earlier full seven-map CPU bake grew from 43.86 to 45.84 s after correcting a shared-edge ray miss. Two isolated experiments kept the corrected intersection. One stored the leaf extent in the BVH node. The other packed each node into 32 bytes and converted the bounds for SIMD traversal. Each variant baked the same seven 512² maps in six alternating pairs with identical map digests. Median times were 3.51 → 3.56 s for the precomputed extent and 3.32 → 3.34 s for the packed node. Both experiments stayed outside the application. Recovering the full-resolution CPU time remains a TextureCraft geometry target. [Full-resolution fidelity comparison](optimization-results.md#full-resolution-bake-fidelity)

## Reproduction and verification

The refreshed bake profile contains 1,188 paired observations on one and eight CPU workers. With eight workers, resident closest-hit tracing favored the CPU at 4–2,048 rays and the GPU at 4,096–65,536 rays. When the device was ready but the scene still needed preparation, the supported GPU interval started at 393,216 rays. The cold series had no supported GPU interval on this workload. Cold 64-ray ambient occlusion on Material Ball favored the CPU at 16–128 pixels per side and the GPU at 256–512. Gaps prompt a new measurement. These intervals identify the adapter, driver, CPU affinity, worker count and executable that produced them.

Two checks exposed problems during this pass. The local CLI initially omitted the requested filename on a failed open. The shared native reader now includes the path in that error. A linked-material test also briefly held the process-wide cook reservation while an independent test tried to save. The import test now runs in the suite's existing private-process harness, which executes its original assertions and checks the child exit status. [CLI error coverage](../../apps/texturecraft-cli/tests/it/cli.rs) · [Linked-material tests](../../crates/engine/tests/it/materialcraft_link.rs)

The native benchmarks use release builds, eight pinned CPU workers and a physical RTX 3070 running Vulkan. The browser tests use Chromium with SwiftShader and, separately, WebGL on the physical GPU. The workspace gate used software Vulkan. Both browser routes use the same egui application and the pinned release fonts and translations. [Calibration contract](performance-routing.md)

| Verification | Result |
| --- | --- |
| Workspace gate | All five `cargo xtask ci` steps passed, including workspace Clippy, tests and all 11 Wasm package checks. |
| Release suites | Formats, bake, compose, engine, render, UI, automation and CLI suites passed. The final compose, engine, render and UI library binaries also passed on software Vulkan. |
| Physical Vulkan | All 22 selected renderer checks and seven UI checks passed, including packed UV coverage, clone, smudge, stencils, symmetry, failure handling and regional repaint fidelity. |
| Concurrent material tests | The release linked-material group passed 20 consecutive times with eight test threads. Optional external authoring checks require a configured MaterialCraft CLI. |
| Web distribution | 25,044,229 Wasm bytes on the performance build and 25,044,477 after the browser startup fix. The budget is 25,165,824 bytes. |
| Calibration | Seven calibration-tool tests passed. All four profiles rebuilt from their paired CSVs and environment metadata. The 34 local lookups used the recorded executable identities. |
