# MacBox GDK on Apple Silicon macOS

MacBox GDK runs Xbox Series X|S (GDK) executables on Apple Silicon Macs under Rosetta 2 + patched x86_64 CrossOver Wine, translating D3D12.X directly to **Apple Metal** (`MACBOX_GPU=metal`) or via Apple's D3DMetal (`MACBOX_GPU=d3d12`).

## Setup

Run `./setup.sh` from the repository root on macOS 15+ (Apple Silicon):
1. Installs required build tools via Homebrew (`rustup`, `llvm`, `lld`, `mingw-w64`, `bison`, `flex`, `pkgconf`).
2. Installs the pinned Rust toolchain and `x86_64-pc-windows-gnullvm` target.
3. Builds x86_64 dependencies (`tools/macos/build-deps.sh`) and patched CrossOver Wine (`tools/macos/build-crossover-wine.sh`) with SDL2 controller support and the compatibility patches in `tools/macos/patches/` (virtual-memory fixes, `NtQueryDirectoryObject` restart-byte fix, skipping the WASAPI CoreAudio event timer for polling streams, and following the macOS default audio output device on live device switches).
4. Extracts `D3DMetal.framework` (and `libmetalirconverter.dylib`) from Apple's Game Porting Toolkit `.dmg`.
5. Signs Wine's loader (`bin/wine` and `lib/wine/x86_64-unix/wine`) ad hoc, because MetalFX temporal upscaling needs a process with a valid code signature.
6. Builds `gdk-run.exe`.

To verify the CoreAudio timer patch, run `tools/macos/tests/coreaudio-event-timer.sh`
with MinGW-w64 installed and a default audio output device available. Set
`WINE` to test a specific CrossOver executable. Pass `--expect-unpatched` to
check the original timer counts on an unpatched CrossOver 26.3.0 runtime.

## Running a GDK Executable

`tools/macos/run.sh` defaults to `MACBOX_GPU=metal`, builds `target/metal` automatically if missing or outdated, wires `MACBOX_METAL_DLL`, `MACBOX_MSC_LIB`, `WINEDLLPATH`, and `MACBOX_METAL_CACHE`, sets Apple Silicon RDNA2/D3D12.X compatibility defaults, keeps the default Wine prefix outside the repository (`~/Library/Caches/macbox-gdk/wineprefix`), and converts POSIX `/...` paths in arguments and `MACBOX_*` variables to Wine `Z:\...` paths:

On the native Metal path, MacBox reports a single 1920x1080 DXGI mode by default so titles that honor the mode list render fewer pixels internally. Set `MACBOX_DXGI_MODE=2560x1440` or `MACBOX_DXGI_MODE=3840x2160` to trade frame rate for a sharper image. The launcher also defaults the Metal layer to scale 1 (`MACBOX_METAL_RETINA=0`), reducing the presentation drawable versus 2x Retina output; this is separate from the internal mode. Set `MACBOX_METAL_RETINA=1` to restore full Retina output.

```bash
# Default (Series S profile, native Metal)
tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe

# Series X profile
tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe --console series-x
```

Untracked texture content checks are batched by exact memory range. Equal
address/length aliases share a checksum only within that batch; subsequent
submissions check again. Batches of at least 1 MiB use a dedicated pool of up to
twelve workers, leaving two logical CPUs for Wine's frame and title threads.
Pinned direct Metal reservations are hashed in place while their
lifetime guard is held; other memory keeps safe kernel copies in bounded 1 MiB scratch buffers. Small batches
stay serial. No sampling, deferred uploads, or cross-frame content cache is used.
The macOS launcher enables the `rosetta` build feature: BLAKE3 keeps its full
digest and runtime AVX2 dispatch, while AVX-512 code is excluded because Rosetta
cannot execute it. The launcher advertises AVX to the guest. This SIMD change
does not invalidate content or shader caches; other hosts retain their normal
runtime CPU detection. The Wine test wrapper enables the same feature.

With `MACBOX_METAL_STATS=1`, the CPU breakdown includes checksum time, checked
MiB and shared checks, including uploads triggered mid-frame.

With `MACBOX_METAL_ASYNC_UPLOAD=1`, texture staging runs on a persistent preparation worker, overlapping
command-list collection with checks and detiling. The title waits for the staging
snapshot before the dependent draw batch is queued; uploads and late descriptor
updates remain ordered on the Metal queue. `up_wait` in the CPU phase statistics
reports the residual wait. Synchronous preparation is the default.

For a native preparation window with progress, use:

```bash
tools/macos/loading-screen.sh prepare --launch /path/to/your/title.exe
```

The window shows completed/known pipeline counts and percentages, waits for cache
writes to finish, and hands over to the game. It does not estimate future game
streaming requests. Duplicate launch attempts are blocked while a session is
active. Output is retained in `~/Library/Caches/macbox-gdk/logs`.

Untracked textures now become dirty through actual write notifications or when
returning after leaving the viewed set. An unchanged descriptor lookup/rebind no
longer forces another full memory copy and checksum. Adjacent write notifications
are merged before the fragmentation limit, so a contiguous stream does not
invalidate unrelated textures.

The recommended launcher uses an explicit before-step:

```bash
# Prepare known shaders/pipelines, finish cache writes, then start the title.
# The title window and title code start only after preparation completes.
tools/macos/run.sh prepare --launch /path/to/your/gdk-title/your_title.exe

# Or run preparation alone (the game is not started):
tools/macos/run.sh prepare /path/to/your/gdk-title/your_title.exe
# Add --scan to also scan the title folder for standalone shader containers.
```

`prepare --launch` retains the compiled pipeline objects in the same process,
so launching does not repeat the pipeline warmup. Standalone `prepare` finishes
Metal binary archive writes before exiting; a later `run --execute` restores
objects from those archives. Preparation stops on known compilation or archive
write failures. With no recorded descriptions yet, it reports that a first
play session is needed to discover runtime combinations.

Metal's current writer uses fresh, stage-separated archive shards. Older shards
remain readable for cache hits but are never appended to: some older archives
load successfully yet cannot be serialized after a new addition. Converted IR
and useful older binaries remain reusable.

`run --execute` automatically restores previously used pipeline descriptions,
compiles them in parallel, and prints `pipeline warmup: completed/total` before
executing title code. It retains the resulting live Metal/D3D12 objects so the
title reuses them at creation. Descriptions and content-addressed shader
containers are stored outside the repository in a per-executable
`pipeline-startup/<content-key>` cache. A changed translator still re-translates
containers through the normal versioned shader cache. Missing or corrupt entries
are ignored and compiled on first use.

On a cold first run there is no history of runtime pipeline combinations.
Necessary draws and dispatches now wait for their pipeline instead of being
dropped after a frame budget: losing a one-shot initialisation pass can leave
textures or lighting wrong for the entire session. Cold compiles can therefore
pause that first run. Subsequent runs move known compiles into startup warmup.
`MACBOX_PIPELINE_PREWARM=all` additionally starts compiling descriptions when the
title creates them; it can compile many unused combinations and consume more
memory. It is not required for startup replay.

Optionally, `tools/macos/run.sh preload /path/to/your/gdk-title` scans standalone
DXBC/DXIL containers into the translated-shader cache; it cannot discover all
runtime pipeline combinations. Keep the shader, pipeline-startup and Metal
binary archive caches between runs. `MACBOX_PIPELINE_STARTUP=0` disables startup
replay/recording. `MACBOX_PIPELINE_WAIT=budgeted` restores the old lossy wait
policy for diagnostics; it can lose one-shot passes and damage the picture.

Known runtime memory writes (including DirectStorage) now invalidate bound
CPU-fed textures for upload before the next submission, even without fault
tracking. Untracked fallback checks compare all bytes, including short tails;
they no longer sample one word every 256 bytes. Arbitrary CPU writes without
notifications still use the periodic fallback scan. Future assets remain the
title's streaming responsibility; startup replay does not prefetch unknown
textures or promise a hitch-free cold run.

To rebuild the native Metal bridge manually:

```bash
sh tools/macos/metal-bridge.sh target/metal tools/macos/gnullvm-cc.sh
```

This builds `target/metal/x86_64-unix/macbox_metal.so` and `target/metal/x86_64-windows/macbox_metal.dll`. If you invoke `gdk-run.exe` directly under Wine without `tools/macos/run.sh`, set `MACBOX_GPU=metal`, `WINEDLLPATH=/path/to/target/metal`, `MACBOX_METAL_DLL=Z:\path\to\target\metal\x86_64-windows\macbox_metal.dll`, and `MACBOX_MSC_LIB=/path/to/libmetalirconverter.dylib`.

## Key Environment Variables

| Variable | Effect |
|---|---|
| `MACBOX_GPU=metal` | Use the native Metal backend (`tools/macos/run.sh` default; set `d3d12` for D3DMetal) |
| `MACBOX_BCPACK_TABLES=<file>` | Optional override path for BCPack constant tables (defaults to bundled format tables) |
| `MACBOX_CACHE_DIR=<dir>` | Override shader/pipeline cache directory (must be outside this repository) |
| `MACBOX_SKIP_PIPELINES=<hash,...>` | Leave out pipelines that use these shaders (16-digit hashes), e.g. to drop an effect that renders wrongly. A workaround, not a fix |
| `MACBOX_DATA_DIR=<dir>` | Override persistent save-data directory (must be outside this repository) |
| `MACBOX_FAULT_TRACKING=0\|1` | Write-watch page tracking (`tools/macos/run.sh` defaults to `1` on macOS 27+ and `0` on macOS 26.x, where Rosetta cannot resume cross-page 32-byte AVX stores) |
| `MACBOX_NMT_PAGES=<rules>` | Fewer guarded pages via staged copy tracking: `count`, `copies`, `views`, `heaps` (picture risk), or `1` = `count,copies,views`. `tools/macos/run.sh` defaults to `1` with fault tracking on (macOS 27+) and the Metal backend; `0`/`off` guards everything as before |
| `MACBOX_FIDELITYFX_SPATIAL=0` | Disable the native MetalFX stand-in and run the title's own FidelityFX binaries (`DeserializeComputePipelineStateX` currently returns `E_NOTIMPL`; use `MACBOX_FIDELITYFX_METALFX` to choose the upscaler mode) |
| `MACBOX_FIDELITYFX_METALFX=temporal\|spatial\|bilinear` | Select the MetalFX upscaler backend (`temporal` default: `MTLFXTemporalScaler` with Halton jitter; `spatial`: `MTLFXSpatialScaler`; `bilinear`: compute fallback). Temporal needs Wine's loader to have a valid code signature, which `setup.sh` gives it. Without one the bridge uses the spatial scaler and says why, but the title still jitters its frames for temporal, so the image shimmers until `./setup.sh` is run or `spatial` is set |
| `MACBOX_METALFX_SHARPNESS=<0..1>` | Optional perceptual RCAS post-upscale sharpening strength (default `0`, or title-requested sharpness when non-zero) |
| `MACBOX_PIPELINE_PREWARM=all` | Start compiling each graphics/compute pipeline as soon as the title creates its description, including pipelines not seen in earlier runs. This overlaps compilation with loading and other work; a pipeline first created at the moment it is drawn may still need to wait. Metal archives retain successful pipeline binaries for later runs |
| `MACBOX_METAL_STRETCH=1` | Stretch presented frame to fill the drawable instead of aspect-preserving letterboxing |
| `MACBOX_METAL_OUTPUT_SPATIAL=1` | Optional MetalFX spatial upscale of the scene to the host output; HUD stays separate. Falls back to linear filtering when unsupported or when frame generation is enabled. |
| `MACBOX_METAL_OUTPUT=<WxH>` | Set the final Metal drawable size independently of guest resolution (e.g. `2560x1440`); the existing presentation pass scales the picture and overlay. Unset follows the window. |
| `MACBOX_METAL_RETINA=0` | Keep the Metal layer at scale 1 instead of the window's screen scale (by default the drawable matches the window's pixels on Retina displays, so the picture is not upscaled again by the system) |
| `MACBOX_COMPUTE_BUDGET_MS=<ms>` | Live-gameplay per-frame wait budget for newly compiled compute pipelines (adaptive default: `100` ms on first use when `<= 8` pipelines are queued, dropping to `20` ms during bursts or on repeat frames; setting this fixes an exact budget) |
| `MACBOX_GRAPHICS_BUDGET_MS=<ms>` | Live-gameplay per-frame wait budget for newly compiled graphics pipelines (adaptive default: `80` ms on first use when `<= 8` pipelines are queued, dropping to `12` ms during bursts or on repeat frames; setting this fixes an exact budget) |
| `MACBOX_WINDOW_MAX=<WxH>` | Maximum initial window size (e.g. `1280x720`) |
| `MACBOX_PRESENT_PLANE=<n>` | Override presented swapchain plane index (Series S multi-plane defaults to plane `0`) |
| `MACBOX_PRESENT_COMPOSITE=0\|1` | Force overlay plane compositing off or on (Series S defaults to `1`) |
| `MACBOX_SCREEN_PASS_WAIT=<sec>` | Wait budget in seconds for full-screen pipelines (default `15`, `0` disables) |
| `MACBOX_BVH_BUILDER=0\|1` | Toggle ray-tracing BVH builder execution (`tools/macos/run.sh` defaults to `1`) |
| `MACBOX_METAL_STATS=1\|2\|3` | Hardware Metal profiler (`1`: counters, `2`: GPU pass timings, `3`: per-pipeline compute timing) |
| `MACBOX_METAL_FPS_OVERLAY=0` | Disable the Metal present FPS HUD overlay |
| `MACBOX_METAL_CACHE=<dir>` | Override sharded `MTLBinaryArchive` cache directory |
| `MACBOX_METAL_NO_CACHE=1` | Disable `MTLBinaryArchive` persistence |
| `MACBOX_METAL_SERIAL_COMPUTE=pipeline\|direct\|1\|0` | Compute encoder sync mode (default `pipeline`: concurrent within same pipeline, barrier on pipeline switch; `direct`: automatic barriers on direct dispatch pipeline switches only; `1`: strict serial; `0`: concurrent) |
| `MACBOX_METAL_PER_CB_RESIDENCY=0` | Attach `MTLResidencySet` to `MTLCommandQueue` instead of per command buffer via `useResidencySet:` (default per-CB) |
| `MACBOX_METAL_RT_COMPRESS=1` | Omit speculative `MTLTextureUsageShaderWrite` on pure render targets so Apple7–9 GPUs retain lossless TBDR render-target compression |
| `MACBOX_METAL_FAST_IR=0\|1\|2` | Metal Shader Converter instrumentation level (`tools/macos/run.sh` defaults to `1`: drops loop-yield / redundant bounds checks while keeping LOD clamps, position invariance, and coherent views) |
| `MACBOX_TRANSLATE_CLZERO=0\|1` | Toggle PE load-time translation of AMD `clzero` clear loops on hosts without `CLZERO` (auto-enabled on Rosetta / non-AMD hosts) |
| `MACBOX_REWRITE_TRAPS=0` | Keep emulating trapped AMD-only instructions instead of rewriting each site at its first trap (`monitorx`, `mwaitx`, `rdpru`, single `clwb`, `insertq`; default on) |
| `MACBOX_FAST_MATH=0\|1` | Toggle fast-math lowering in `gdk-shader` (`tools/macos/run.sh` defaults to `1`) |
| `MACBOX_FAST_FLUSH=0\|1` | Skip redundant 32-bit denormal flushes in `gdk-shader` (`tools/macos/run.sh` defaults to `1`) |
| `MACBOX_SHADER_CLEAN=0\|1` | Toggle IR cleanup passes in `gdk-shader` (`tools/macos/run.sh` defaults to `1`) |
| `MACBOX_UAV_SIZE_LEVEL0=0\|1` | Query mip level 0 for writable image dimensions on Metal (`tools/macos/run.sh` defaults to `1`) |
| `MACBOX_AUDIO_FOLLOW_DEFAULT=0` | Pin CoreAudio render streams to the startup `AudioDeviceID` (`kAudioUnitSubType_HALOutput`) instead of following macOS default output changes (`kAudioUnitSubType_DefaultOutput`) |
| `MACBOX_KEYS=<spec>` | Timed key presses (`<sec>:<Key>[:<hold_sec>],...`, e.g. `16:Enter:0.4`) |
| `MACBOX_LOG=<level>` | Log verbosity (`warn`, `info`, `debug`) |
| `MACBOX_DIAGNOSTICS=1` | Build `tools/macos/run.sh` with the `diagnostics` Cargo feature |

## Controllers

Wine is built with SDL2 (`tools/macos/build-deps.sh`). Wireless Xbox controllers work out of the box. For DualShock 4 / DualSense controllers, if HID input conflicts with SDL2, disable hidraw in the Wine prefix registry (`HKLM\System\CurrentControlSet\Services\WineBus` → `DisableHidraw = 1`).

## Running Tests Under Wine

```bash
# Host-native unit tests and static asset/compliance policy
cargo test --workspace
cargo xtask policy

# Synthetic Metal GPU backend tests under Wine
tools/macos/test-metal.sh
```

The Metal test runner requires the local bridge, Wine, a shader compiler and Apple's Metal Shader Converter. It checks the full test count and reports missing hardware cases as failures. Set `WINE` for a custom Wine build; its `lib/wine/x86_64-unix/wine` loader must have a valid code signature (an ad hoc one, `codesign -f -s -`, is enough), or the runner stops. For a separately installed toolkit, set `DXC_LIB` and `MACBOX_MSC_LIB` to its compiler and converter libraries.

To check Wine's NT object-directory enumeration under Rosetta, run the synthetic probe:

```bash
tools/macos/tests/query-directory.sh
```

The probe checks continuation, end-of-directory, and restart when the Windows x64 caller leaves a nonzero padding byte next to the restart flag.

### Experimental native texture processing

Set `MACBOX_NATIVE_TEXTURE=1` when running `tools/macos/run.sh` to build and launch
a native ARM64 detiling and BLAKE3 checksum helper. The helper uses the same format implementation
as the Wine runtime and accepts only local authenticated requests. Large
complete single-slice 2D subresources with bounded input size are eligible; other textures or
failed requests use the existing local path. The helper does not persist texture
data. Large pinned memory checks also use the helper, returning the same full
BLAKE3 digest. With `MACBOX_METAL_STATS=1`, `native_calls`, `native_mib`,
`native_ms`, `native_hash_calls`, `native_hash_mib`, `native_hash_ms` and
`native_fallback` report throughput and round-trip costs. This prototype uses
loopback transfer, which can erase the gain of native execution; it is opt-in
until a measured benefit is demonstrated.

`MACBOX_METAL_PERIODIC_CHECK_MIB` defaults to 32 MiB per frame for periodic checks
of already uploaded untracked textures. Explicit write notifications, first
uploads and mip changes are not limited. One oversized texture can exceed the
budget to ensure progress. Set `0` for the previous count-only limit. Lower
budgets may increase the delay in detecting writes without notifications.

`MACBOX_GPU_TUNING=1` enables the experimental `direct` compute scheduling
profile for comparisons. Explicit stream barriers remain intact. Check output
correctness before adopting this profile; implicit barriers can compensate for
missing guest synchronization. Direct uncounted single-record compute commands
now avoid reserving unused clamp scratch, independently of the profile.

Known completed write notifications now retain their intersecting byte ranges
for untracked textures. Already uploaded textures can check only intersecting
subresources without a full-content checksum on that submission; a subsequent
periodic full check re-establishes the digest, and continuously changed textures
receive a full check at least every 120 frame tokens when selected. Newly
uploaded textures and newly viewed mips retain the full check. `range` in the
CPU breakdown reports partial update counts and notified bytes per frame.
Set `MACBOX_METAL_RANGE_CHECKS=0` to compare with the previous full-check path.

Range V2 also uses the tiled layout's row-band walker for narrow completed writes
to already uploaded, single-depth subresources. It uploads only affected row
bands when they cover less than half of the subresource; broad writes, unsupported
layouts and never-uploaded subresources retain the full path. `bands` and `saved`
report planned partial upload counts and linear bytes per frame. Set
`MACBOX_METAL_RANGE_ROWS=0` to retain Range V1 behavior.

Descriptor V1 deduplicates pending texture upload requests until the queue is
drained, while retaining the required late descriptor publication. `queue_dedup`
counts avoided duplicate enqueues per frame. Single-slot buffer descriptor writes
use the existing inline CBV/placed-buffer path, also used by batched writes.

Compute V1: `MACBOX_METAL_COMPUTE_PROFILE=1` together with stats level 2 logs
the most frequently dispatched pipelines as `compute_work/frame` without
changing encoder boundaries. `d`, `i`, and `g` are direct dispatches, indirect
records and known direct threadgroups per frame; they are not GPU timings.
Level 3 still separates compute pipelines for intrusive timing. Exact identical
small compute argument blocks within an encoder can reuse their existing TLAB
location; `args_reused` reports avoided copies and binding calls.

### Compute V2 (experimental)

`MACBOX_METAL_COMPUTE_V2=1` fuses a compute barrier with the existing full encoder fence when the next command is a verified immediate blit boundary or the end of the stream. Unknown commands retain their barriers. The stats field `barriers_fused` counts skipped barrier calls per frame. This does not infer resource independence from bindless pipeline identities.

### Apple GPU shader V1

`MACBOX_METAL_SHADER_V1=1` marks only the read-only root argument binding (buffer 2) immutable in the Metal compute pipeline descriptor, allowing compiler optimizations without changing threadgroup dimensions or writable resources. With `MACBOX_METAL_COMPUTE_PROFILE=1`, the compute census reports actual Metal SIMD width, theoretical lane fill for the declared group size, static threadgroup memory and pipeline thread limit. These are not measured occupancy or register counts.

`MACBOX_METAL_SHADER_V2=1` applies the same buffer-2 hint to vertex,
fragment, mesh and geometry-emulation object stages. Root argument bytes
are copied into disjoint slices (or `setBytes` storage), so draws can bind
different values within one pass. Descriptor heaps, vertex data and resources
referenced by the arguments retain their existing mutability. Native vertex
and mesh tests check two argument values in one pass against pixel readback.

Use `MACBOX_METAL_STATS=1` for gameplay with CPU and command-buffer timing
statistics. Level 2 additionally samples encoder/stage GPU timestamps and
resolves them in completion callbacks. The ignored native
`metal::tests::gpu_counter_overhead_measurement` benchmark compares the same
synthetic compute/render work at the two levels in separate processes.

### Dispatch V1

`MACBOX_METAL_DISPATCH_V1=1` interns exact small compute root argument payloads within a submission, including nonconsecutive dispatches; `args_interned` counts reuse beyond the immediate binding cache. Dispatches, resource bindings and barriers retain their original order. No shader invocations are fused.

### Texture Streaming V2

`MACBOX_METAL_STREAMING_V2=1` balances mid-frame texture detiling batches by estimated changed bytes, rather than round-robin texture count. No upload is deferred. `mid_detile` reports the elapsed mid-frame preparation time and texture count per frame.

### Texture Checksum V3

`MACBOX_METAL_CHECKSUM_V3=1` uses bounded 4 MiB kernel-copy chunks instead of 1 MiB, schedules large checks first and parallelizes batches from 256 KiB. All bytes are still hashed with BLAKE3, and unknown pointers retain safe kernel reads. Diagnostic fields distinguish pinned and kernel-read bytes, kernel calls and cumulative worker time (not elapsed frame time).

### Texture Checksum V4

`MACBOX_METAL_CHECKSUM_V4=1` experiments with the existing full-byte noncryptographic subresource hash, combined over fixed 4 MiB chunks. Direct and kernel reads use identical chunk boundaries. This is not XXH3 or native ARM64; the code runs in the existing process under Rosetta, with no IPC. The default remains BLAKE3. A noncryptographic checksum has collision risk and should be validated before enabling permanently.

### GPU Profiler V2

With stats level 2, `MACBOX_METAL_PROFILER_V2=16` isolates compute pipeline switches in approximately one in sixteen submissions. `gpu_isolated` reports cumulative sampled encoder time and mean time per encoder, excluding mixed/auxiliary encoders; not representative frame time. It lists supported hardware counter sets at startup. Register pressure and occupancy are not inferred from timing counters. Disable the switch for clean performance comparisons.

### Scheduling V3

`MACBOX_METAL_SCHEDULING_V3=1` permits up to 80k words when joining already queued batches without CPU completion effects and permits pure texture upload streams between two such batches. All boundaries retain explicit ordering barriers; signals, present and sync jobs are never crossed. No additional wait is introduced. `merge`, `merge_up` and `merge_ext` report merged jobs per frame.

### Dynamic atlas correctness

Small uncompressed single-level 2D mask/color textures receive an additional bounded 8 MiB periodic check budget and full-subresource updates instead of partial-row updates. A directly readable physical reservation is not treated as zero solely because it has no GPU wrap for these textures. Disable this targeted path with `MACBOX_METAL_ATLAS_FIX=0`. Failed texture uploads retain retry state rather than being treated as complete.

### Descriptor V2

`MACBOX_METAL_DESCRIPTOR_V2=1` batches changed descriptors during the untracked-heap full scan (up to 4096 slots), preserving mapped-region checks and locked revalidation. Adjacent inline buffer bindings reuse a pending wrap registration within the same batch. `fullscan` reports elapsed ms/scanned slots/changed slots per frame for both modes.

### Texture Streaming V3

`MACBOX_METAL_STREAMING_V3=1` remembers up to 16 successfully uploaded row bands per untracked texture and skips an identical subsequent band after hashing all its tiled source bytes. Overlapping updates, full uploads and failures invalidate affected entries; atlas candidates are excluded. `band_skip` reports avoided bands/linear MiB per frame.

### Texture Streaming V4

`MACBOX_METAL_STREAMING_V4=1` indexes the page ranges of CPU-fed viewed
textures. Completed CPU writes look up overlapping textures instead of
walking every viewed texture on each submission. The index stores addresses
only: content checks, same-frame invalidations, upload ordering and mip
selection remain unchanged. Appended views are checked in a tail scan;
compaction invalidates the index. A subtree-maximum interval tree handles a
fragmented notification batch in one traversal, including long/nested
aliases; global writes still invalidate all overlapping views.
`notify=ms/candidates/total` reports time,
examined candidates and the full-list count that would otherwise be visited
per frame. `notify_lookup=ms/batches/ranges` separates lookup time from
invalidation and queueing, and counts notification batches and coalesced
ranges per frame. Set the switch to `0` for a controlled comparison.

### Compute V3 (experimental)

`MACBOX_METAL_COMPUTE_V3=1` narrows explicit guest barriers already
classified by the recorder as texture-only to Metal's texture scope. Pending
buffer work stays dirty, so subsequent implicit pipeline-switch barriers and
encoder fences still cover it. Unknown, global, aliasing and buffer barriers
retain the full scope. Dispatch order and resource residency are unchanged.
`texture_barriers` and `redundant_texture_barriers` report scoped and skipped
texture barriers per frame. This does not prove independence of arbitrary
bindless dispatches or authorize removing their implicit barriers.

### Optimization maintenance

- Keep the range/row checks, bounded atlas checks, descriptor batching and
  row-band cache distinct: they optimize different work. Shader argument
  immutability and dispatch argument interning are also distinct.
- Checksum V4 supersedes the digest algorithm, not the scheduling and
  parallelism from V3. Keep both toggles independent for A/B comparisons.
- The unrestricted per-submission atlas scan experiment was removed after
  excessive hashing overhead; its old environment variable has no effect.
  Bounded atlas checks remain enabled.
- Native texture IPC, asynchronous uploads and isolated shader profiling are
  optional diagnostic/experimental paths, not required for the normal
  performance profile. Keep profiling separate from clean benchmarks.
- Do not remove compatibility workarounds based only on FPS measurements.
  Test readback, UI rendering, resource aliases, and indirect dispatch
  correctness before promoting experimental synchronization changes.

### Code organization

Texture checksums, safe memory reads and their worker pool live in
`crates/gdk-gpu/src/metal/texture/checksum.rs`. Full-frame and mid-frame
uploads share a staging implementation, specialized at compile time so
mid-frame uploads do not collect full-frame counters. Each path retains its
original batch-weight estimate. The bridge shares compute root-argument
binding code across direct and both indirect dispatch paths; resource
barriers and dispatch order stay separate. No launch defaults were changed.

### Frame pacing

With Metal timing stats enabled, each five-second report also includes
`metal frame pacing`: median, p95 and p99 present-to-present intervals,
the exact worst interval, and counts exceeding 33.33, 50 and 100 ms.
Percentiles are rounded up to 1 ms and capped at 511 ms (overflow bin);
the worst interval is not capped. These are title presentation intervals,
not physical display scanout times. No per-frame allocation or GPU
synchronization is added.

### Temporal reconstruction diagnostics

The bridge reports the actual upscaler backend on transitions. If a temporal
dispatch falls back to spatial or bilinear, the next successful temporal
dispatch resets history instead of reusing a nonconsecutive previous image.
For a controlled comparison, `MACBOX_FIDELITYFX_METALFX=spatial` also disables
the FidelityFX jitter sequence; keep resolution and other settings unchanged.

### Intermediate images on native Metal

Diagnostic builds can opt into `MACBOX_METAL_PASS_CAPTURE=1` with an external `MACBOX_CAPTURE` directory. F8 (or a `trigger` file in that directory) selects one frame. Direct and indirect compute table SRV/UAV images and render attachments are copied at pass boundaries. PNG previews, exact padded bytes (`.bin`), and format/size/pitch metadata (`.json`) are saved off the GPU completion thread. Captures add synchronization and may suppress timing-dependent artifacts. Normal builds compile the hooks out.

Only single-sample, non-array 2D GPU targets are captured. Descriptor-table entries are captured at their declared base mip; dynamically indexed ranges, root views, other mips selected by sampling, arrays, 3D images and MSAA images are not fully traced. Each frame has a conservative 512 MiB/512-image recording limit. This is diagnostic evidence, not a rendering fix.

Set `MACBOX_METAL_PASS_CAPTURE_PHASE=upscale` to reserve the capture budget for the upscaler input, output and subsequent passes. Earlier geometry/shadow passes are omitted in this mode. This avoids spending the entire budget before post-processing is reached; if the upscaler input is already corrupted, an earlier capture phase is required.

### Parallel full-heap descriptor scans

`MACBOX_METAL_HEAP_SCAN_PARALLEL=1` validates readable descriptor memory by region and distributes full-heap comparisons and changed-entry updates across up to six existing Rayon workers. Small heaps retain the serial path. All readable descriptor headers are compared on each full scan; no textures, shader precision, rendering passes or resource barriers are skipped. The previous scan is available with `0`.

The synthetic `parallel_full_heap_scan_matches_serial_with_changes_and_unreadable_pages` test compares keys and entries after replacement, clearing and forgotten slots, including an inaccessible page. A boundary test verifies only the twelve-byte header is read. Run the ignored `full_heap_scan_parallel_measurement` test in release mode for interleaved clean/dirty scan timings; these timings are not application FPS measurements.
