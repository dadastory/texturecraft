# Reviewing the TextureCraft optimization refactor

For a new optimization pass here or in another repository, start with the [project-wide optimization playbook](../optimization-playbook/README.md).

The refactor was developed on `perf/optimization-refactor` from `40f898b2438bb3560edc77484cedc5c46c346d3f`. The first report measures changes against that commit. Later reports compare successive working-tree versions. The performance tables record Linux measurements and identify the hardware, workload and timing boundary. The raw runs and scratch tools live in the author’s gitignored `plans/` notebook.

## Prompt for a reviewer

> Review the TextureCraft optimization refactor in this checkout. Start with `docs/optimization-refactor/README.md`. Compare the implementation, including new source files, with `40f898b2438bb3560edc77484cedc5c46c346d3f`. Use the linked reports to check the performance claims.
>
> Look for regressions in painting, undo, baking, rendering and project round trips. Check CPU fallback, GPU startup and transfer costs, peak memory, and which routing thresholds actually run in the application. Review duplicate-code removal, `CODE_STYLE.md` and the behavior covered by the tests. Check that the refactor kept the existing UI framework and craft-libs revision, and flag any added dependency.
>
> Report findings in severity order with a file and line, the user-visible or performance impact, and the evidence. Identify claims that still need measurements on physical Windows DX12 or macOS Metal hardware. Keep this a read-only review of the code and recorded results.

## Reading order

| Review question | Documents |
| --- | --- |
| What was the intended scope, and which behavior had to survive? | [Plan](optimization-refactor.md) · [Workstreams](optimization-workstreams.md) · [Verification criteria](optimization-verification.md) |
| What changed against the original baseline? | [Implementation, benchmark tables and regressions](optimization-results.md) · [Physical Mac verification](optimization-results.md#macos-verification-on-apple-m5-max) |
| How did the authors account for GPU startup, scene residency and CPU fallback? | [Initial crossover measurements](routing-results.md) · [Routing method](performance-routing.md) · [Follow-through on actual interactions](optimization-followthrough.md) |
| What did the style and test audit cover? | [Audit and remaining work](optimization-style-audit.md) · [Code style](../../CODE_STYLE.md) · [Repository test rules](../../AGENTS.md#tests) |
| Which targets improved, and what became slower? | [Interactive results](optimization-performance-targets.md) · [WebGL opening and viewport timings](optimization-performance-targets.md#webgl-detail-uploads-in-the-split-viewport) · [Desktop checks on DX12 and Metal](windows.md#low-memory-desktop-replay-on-dx12-and-metal) |
| Which proposals belong in craft-libs? | [Ownership and upstream candidates](craft-libs-optimization.md) |

On software WebGL, skipping intermediate redraws in the stationary split viewport brought Material Ball to full detail in 16.51 s, down from 18.13 s in five paired runs (8.9%). On the RTX 3070 the medians were 10.21 → 10.30 s, with overlapping ranges. The updated build completed an early Ctrl+S in 2.29 s on SwiftShader and 0.79 s on the RTX. The archived blocking build had taken 9.25 and 7.38 s to save, and reached full detail sooner on both adapters. [WebGL measurements and replay](optimization-performance-targets.md#webgl-detail-uploads-in-the-split-viewport)

Brush crossover depended on stroke length and an already-active GPU compositor. Separately, correcting missed shared-edge ray hits raised the full seven-map CPU bake from 43.86 to 45.84 s (4.5%). [Brush crossover](optimization-performance-targets.md#where-a-longer-stroke-crosses-over) · [Bake fidelity](optimization-results.md#full-resolution-bake-fidelity)
