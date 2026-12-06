# What still needs Windows evidence

The performance timings in these reports came from Linux. A contributor also checked the packaged application and selected renderer and engine behavior on a physical Mac. The following questions remain for a contributor who measures the Windows application. [Mac hardware results](optimization-results.md#macos-verification-on-apple-m5-max)

| Area | Question for a Windows run |
| --- | --- |
| CPU and GPU routing | At what workload sizes does the physical adapter win on DX12 or Vulkan once device setup, upload, synchronization and readback are included? Record the adapter, driver, worker count and whether the scene was resident. [Routing method](performance-routing.md) |
| Brush feedback | Compare first visible feedback, drag P95 and commit for CPU brush, CPU brush with GPU display, and GPU brush. Verify the final painted pixels on the same workload. [Clone and smudge results](optimization-performance-targets.md#clone-and-smudge) |
| Browser project open | Measure input responsiveness and time to full detail separately. Identify the actual WebGPU or WebGL adapter, check for context loss and verify that the saved Material Ball project reopens with the same payloads. [Browser results](optimization-performance-targets.md#browser-project-opening) |
| Memory and fidelity | Compare peak process working set and GPU residency within the same Windows configuration. Check archive payloads, decoded PNG pixels and baked maps before attributing a timing change to the refactor. [Large-input results](optimization-performance-targets.md#larger-inputs-and-shared-code) · [Map fidelity](optimization-results.md#full-resolution-bake-fidelity) |

The repository’s DX12/FXC parity check uses the Microsoft Basic Render Driver. It can verify shader output on a software adapter. A hardware crossover claim needs paired timings on the named physical adapter. [Parity check](../../.github/scripts/gpu-parity.sh) · [Repository checks](../testing-ci.md)

## Low-memory desktop replay on DX12 and Metal

These low-memory scenarios still need physical Windows DX12 and macOS Metal runs. On the M5 Max, five live compositor cases hit a shader compilation error at `42b4e84f` and on its base. The Mac verification notes include a focused retest for the updated shader. If compilation interrupts a low-memory replay, record the affected step and the route the application reports. [Mac compositor results](optimization-results.md#macos-verification-on-apple-m5-max)

Use the PR head being reviewed and record its commit, active backend, adapter, driver and display resolution. Enable **Low-resolution material preview**. Under **GPU memory budget**, disable **Auto** and enter **64 MB** for the cold-open and set-switch scenarios. This limits cached layer inputs. Record the actual composition route for each set, including any CPU fallback. [Settings](../../crates/ui-egui/src/settings_window.rs)

| Scenario | What to record |
| --- | --- |
| Cold project open | Use two 4K texture sets with distinct triplanar fills. Time the first visible material frame that responds to a camera move, then the frame when both sets display full detail. Compare each final material with the same set opened alone. |
| Switch sets during upload | Switch to the other set while the first overview is visible. Check that the selected material finishes, then return to the first set. Record any stale or neutral frames that persist, or a reported fallback. |
| Material and mask recovery | Run the renderer regressions below and identify the adapter they used. They inject an allocation failure, recover the material and mask over several updates, compare both outputs with uninterrupted draws, and check how a second failure is reported. Record GPU recovery, a visible fallback or an error for each preview. |

```sh
cargo test --release --locked -p texturecraft-render --lib viewport_composite_tests -- --test-threads=1 --nocapture
```

Set `WGPU_BACKEND` to `dx12` on Windows or `metal` on macOS when running the regressions. The tests print the adapter name, the updates when each material completed, and the recovered upload sizes. Record a skipped GPU assertion as unverified. [Regression fixtures](../../crates/render/src/renderer/viewport_composite_tests.rs)
