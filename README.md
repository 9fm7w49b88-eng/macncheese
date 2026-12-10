# MacBox GDK

Clean-room Xbox Series X|S (GDK) compatibility layer for Apple Silicon Macs and Windows. Combines a PE32+ loader, console runtime libraries (`xgameruntime`, `d3d12_xs`, `dstorage`, `GameInput`, `XMem`, `XAudio2`/`XMA`), an RDNA2-to-DXIL shader recompiler, and a native Apple Metal backend (`MACBOX_GPU=metal`).

User-supplied, unencrypted executables only. This repository contains no game files, keys, screenshots, title-specific patches, or DRM bypasses.

**No Xbox game is included.** You must supply your own compatible, unencrypted Xbox game outside the source tree. No game executables, packages, textures, audio, video, saves, or game-download service are provided. Apple's toolkit is also obtained separately by the user. Compatibility is experimental and is not guaranteed for arbitrary Xbox titles.

## Install and Run (macOS Apple Silicon)

Requires an Apple Silicon Mac on macOS 15+, Rosetta 2, Xcode Command Line Tools, Homebrew, and Apple's [Game Porting Toolkit](https://developer.apple.com/download/all/?q=game%20porting%20toolkit). The toolkit supplies `D3DMetal.framework` and `libmetalirconverter.dylib`; these Apple binaries are not distributed here. Allow at least 15 GB for the initial toolchain build, plus separate space for your own game and runtime caches. The recorded gameplay test used 48 GB of memory; lower-memory configurations have not been validated by that test.

### 1. Install prerequisites

If needed, install Rosetta 2 and Xcode Command Line Tools:

```bash
softwareupdate --install-rosetta
xcode-select --install
```

Install Homebrew from [brew.sh](https://brew.sh), and download the Game Porting Toolkit disk image from Apple using your own Apple account. Keep the disk image in `~/Downloads`, or supply its full path in the setup command below.

### 2. Clone the port source

```bash
git clone https://github.com/9fm7w49b88-eng/macncheese.git
cd macncheese
```

This downloads the port source only. It does not download or install an Xbox game.

### 3. Build the runtime and toolchain

```bash
GPTK_DMG=/path/to/Game_Porting_Toolkit.dmg ./setup.sh
```

Installs Rust (`x86_64-pc-windows-gnullvm`), builds patched x86_64 CrossOver Wine, extracts `D3DMetal.framework` / `libmetalirconverter.dylib` (auto-detected from `~/Downloads` if `GPTK_DMG` is omitted), compiles the native Metal bridge (`target/metal`), and builds `gdk-run.exe`.

Replace the example disk-image path with your actual download. Setup installs missing Homebrew build dependencies and can take about an hour on the first run. Rerunning `./setup.sh` reuses completed stages. Generated tools and binaries stay in ignored build directories.

### 4. Supply your own game and check the configuration

Place your own compatible, unencrypted Xbox game in a separate directory, for example `$HOME/XboxGames/MyGame`. Do not copy game files into this checkout. The executable must remain alongside the supporting files required by that game; a single executable alone may not be sufficient.

Check the external game directory through the launcher:

```bash
MACBOX_GAME_DIR="$HOME/XboxGames/MyGame" tools/macos/run.sh config
```

For persistent path settings, copy `macbox.example.toml` to `macbox.toml` if setup has not already created it. Edit `[paths].game_dir` to the absolute path of your own game. You may also set external cache and save directories there. `macbox.toml` is ignored by Git and must not be published with personal paths.

### 5. Start the game

Always launch through `tools/macos/run.sh` rather than invoking `gdk-run.exe` directly. It selects the native Metal backend, Wine synchronization, the Series S profile, macOS-dependent memory-tracking defaults, compute compatibility switches, and DirectStorage settings, and converts POSIX paths to Wine `Z:\` paths. Visual compatibility still depends on the supplied game and host; see the issues below.

```bash
MACBOX_FIDELITYFX_METALFX=temporal \
  tools/macos/run.sh run --execute "$HOME/XboxGames/MyGame/executable.exe"
```

Replace `executable.exe` with your own game's actual executable filename. The runtime frame clock is uncapped by default (`MACBOX_FRAME_HZ=0`). Higher rates may still affect simulation speed in the tested game; use `MACBOX_FRAME_HZ=30` before the command to request 30 Hz pacing while that issue remains unresolved.

Keep title packages, caches, and save data outside this repository (the runtime rejects paths inside the source tree). The first launch compiles shaders and populates the on-disk DXIL and Metal binary archive caches, so frame times settle once the cache is warm.

### 6. Reproduce the recorded display configuration

The recorded test used temporal upscaling with 1080p game output scaled to a 1440p drawable. To request those display settings:

```bash
MACBOX_DXGI_MODE=1920x1080 \
MACBOX_FIDELITYFX_METALFX=temporal \
MACBOX_METAL_OUTPUT=2560x1440 \
MACBOX_METAL_OUTPUT_SPATIAL=1 \
  tools/macos/run.sh run --execute "$HOME/XboxGames/MyGame/executable.exe"
```

This is upscaled output, not native 1440p rendering. The historical benchmark also used local performance overrides; display settings alone do not reproduce its full configuration or guarantee its frame rate.

### 7. Controllers, logs, and quitting

Connect the controller before starting. The tested Bluetooth/DS4 setup needed this setting in the same Wine prefix used by the launcher, with the game closed:

```bash
WINEMSYNC=1 \
WINEPREFIX="$HOME/Library/Caches/macbox-gdk/wineprefix" \
  target/wine-cx/bin/wine reg add \
  'HKLM\System\CurrentControlSet\Services\WineBus' \
  /v DisableHidraw /t REG_DWORD /d 1 /f
```

Restart the Wine environment after changing controller settings; see [controller details](docs/macos.md). If you override `WINEPREFIX`, use that same prefix for the registry command.

Quit through the game menu or press Control-C in the launching Terminal. To keep a diagnostic log outside the checkout:

```bash
mkdir -p "$HOME/Library/Logs/macncheese"
MACBOX_LOG=info MACBOX_METAL_STATS=1 \
  tools/macos/run.sh run --execute "$HOME/XboxGames/MyGame/executable.exe" \
  > "$HOME/Library/Logs/macncheese/session.log" 2>&1
```

Logs can contain private paths and runtime details. Review them before sharing; do not attach game files, captures, shader dumps, or saves to this source repository.

Useful overrides (prefix the command above):

```bash
# Store caches and saves in custom directories
MACBOX_CACHE_DIR=/path/to/cache \
MACBOX_DATA_DIR=/path/to/saves \
MACBOX_METAL_CACHE=/path/to/metal-cache \
  tools/macos/run.sh run --execute /path/to/your/title/executable.exe

# Common tuning / debug switches
MACBOX_METAL_FPS_OVERLAY=0               # hide the FPS overlay
MACBOX_WINDOW_MAX=1280x720               # cap window size
MACBOX_FIDELITYFX_METALFX=spatial        # temporal (default), spatial, or bilinear
MACBOX_LOG=info MACBOX_METAL_STATS=1     # print per-frame GPU/CPU/memory stats
MACBOX_FRAME_HZ=0                      # uncapped runtime frame clock (launcher default)
MACBOX_FRAME_HZ=30                     # optional 30 Hz pacing
```

Add `--console series-x` after the executable path to report Series X instead of the default Series S profile (Series S is recommended for lower memory and GPU load). See [docs/macos.md](docs/macos.md) for the full list of switches and keyboard/controller mappings.

## Testing

```bash
cargo test --workspace        # host unit tests
cargo xtask policy            # clean-room asset and compliance checks
tools/macos/test-metal.sh     # synthetic Metal GPU tests under Wine
```

## Current status and known issues (2026-12-11)

- **Frame rate:** the launcher defaults to `MACBOX_FRAME_HZ=0`, which removes the runtime's display-clock wait. This does not bypass GPU backpressure, display synchronization, or a game's own limit. Positive values request that rate. Invoking the runtime directly without this variable follows the interval requested by the game.
- **Simulation speed:** speeds above 30 FPS have changed the tested game's simulation speed. Removing the frame limit does not fix that coupling; correct simulation timing at higher rates remains unresolved.
- **Intro: improvement found, not a stable fix.** Startup videos played correctly with `MACBOX_FAULT_TRACKING=1 MACBOX_NMT_PAGES=0 MACBOX_PATCH_MASKED=all`, but the supplied game subsequently crashed. That run logged a Rosetta `EmulateForward` error on a synchronous exception. The combination has been removed from the local normal profile; intro flickering can therefore recur. The earlier presentation-queue change and disabling shader optimizations did not resolve it. Individual effects of the three memory settings have not been isolated. The general launcher retains its macOS-dependent tracking defaults because guarded stores have had Rosetta compatibility problems.
- **Intermittent blur:** blocky or localized blur can appear during motion and sometimes while stationary. The cause remains unresolved.
- **Lighting and distant geometry:** interior overexposure and distant objects or textures flickering/disappearing have been reported. Their current resolution is unconfirmed.
- **Crashes:** access violations have occurred; the responsible component has not been established. No claim of crash-free play is made.
- **Controllers:** the tested controller works in Bluetooth/DS4 mode with Wine's `DisableHidraw=1`, after restarting the Wine environment. Controller compatibility depends on device, mode, and prefix configuration.
- **Cold caches:** the first launch or a shader-setting change can cause long shader preparation and stutters. Warm-cache results must not be presented as first-launch performance.
- **Static analysis:** strict Clippy currently reports an existing `chunks_exact_to_as_chunks` warning in the separate `gdk-texture-native` utility.

## Recorded test results

These are local observations using one user-supplied Xbox game on an Apple Silicon Mac with 48 GB unified memory. They are not a compatibility guarantee or a prediction for other games. No game content or captures are included with these results.

### Warm-cache stationary scene, 2026-12-10

The tester confirmed the gameplay scene before measurement: 30 seconds warm-up, followed by approximately 90 seconds of measurement. The report contains 17 complete intervals and 2,592 frame-time samples. Series S profile, MetalFX temporal, 1920×1080 game output spatially scaled to 2560×1440; the frame clock was configured at 60 Hz. This is a historical run before the current uncapped configuration, not a driving benchmark, an uncapped benchmark, or validation of simulation speed.

| Metric | Recorded result |
|---|---:|
| Median interval FPS | 30.57 |
| Median reported frame time | 32.7 ms |
| Median GPU time | 31.4 ms |
| Median texture-upload time | 3.0 ms |
| Frame samples above 50 ms | 0.81% |
| Frame samples above 100 ms | 0.039% |
| Worst sampled frame | 108.83 ms |
| Reported GPU errors | 0 |
| Crash detected in the measurement window | No |

### Synthetic verification

On 2026-12-11, **1,035 host tests passed**, including a new uncapped-clock test that checks consecutive independent event ticks with zero display wait, including zero-timeout requests and interval-change continuity. The release executable built successfully and the asset-policy check passed for 442 files. The preceding synthetic Metal run passed **94 tests** under Wine, with two manual measurement cases intentionally ignored; the Metal bridge built successfully. The GPU suite predates the uncapped-clock change, which was checked by host tests and a Windows release build. These checks do not establish visual correctness, uncapped gameplay performance, or long-session stability.

## Changelog

### 2026-12-02
- `67beea2` — Isolated MetalFX temporal/spatial encoding in dedicated retained command buffers with synchronous initialization, input usage checks, and transient `MTLCompilerService` XPC retries (`66/66` Metal tests).
- `f816a81` — Defaulted `MACBOX_FAULT_TRACKING` off below macOS 27 in `tools/macos/run.sh` and fixed `docs/macos.md` env documentation.
- `6ec2754` — Refreshed `tools/macos/patches/wineserver-view-tree.patch` against CrossOver 26.3.0 so `./setup.sh` applies cleanly.
- `9aae538` — Aligned `tools/macos/run.sh` defaults (`WINEMSYNC=1`, `MACBOX_DSTORAGE_WORKERS=6`, `MACBOX_SCREEN_PASS_WAIT=15`, `MACBOX_PRESENT_COMPOSITE=1`).
- `60c3ac4` — Cut streaming write-watch, texture upload, descriptor-heap sync, and segment-resolution CPU overhead (`MACBOX_HOT_OPEN=4` Metal default, frame-windowed `take_many` streaks, `PAGE_SCRATCH` direct-reservation hashing, `WRAPS`-backed descriptor sync, `REMOVED_RING`/`GROW_RING` validation, `MACBOX_METAL_STATS=1` CPU breakdown; `65/65` Metal tests).
- `6a23247` — Defaulted `MACBOX_UAV_SIZE_LEVEL0` and `MACBOX_CODE_TABLE_LOADS` on native Metal.

### 2026-12-01
- `7a267fd` — Cut moving memory footprint, lock contention, and compile stalls (console-RAM-bounded texture eviction, lock-light wrapping, coalesced physical spans, `WrapCacheGuard`, live compute/graphics pipeline wait budgets; `64/64` Metal tests).
- `f1bae74` — Added native MetalFX temporal upscaling (`MTLFXTemporalScaler`), `RGB9E5` packing, linear aspect-preserving presentation, and exact client-ratio window sizing.
- `bf16169` — Enabled pipeline-ordered concurrent Metal compute (`MACBOX_METAL_SERIAL_COMPUTE=pipeline`) and `MACBOX_METAL_FAST_IR=1` (`60/60` Metal tests).
- `25076a8` — Sized Metal texture eviction to host working set and reduced write-watch contention.
- `42d0a52` — Translated AMD `clzero` clear loops on non-CLZERO / Rosetta hosts.
- `3dbfac8` — Enabled generic shader clarity and compute defaults in `tools/macos/run.sh`.
- `4a83a22` / `ca7d552` — Added GitHub Actions CI (`policy`, host tests, Windows non-GPU tests, Clippy correctness).
- `414e2db` — Bundled BCPack format constant tables by default.
- `1c39214` — Streamlined the native Metal macOS launcher, setup script, and docs (`59/59` Metal tests).
- `f59bbea` — Initial clean-room MacBox GDK repository with native Metal backend (`58/58` Metal tests).

## Roadmap

- [ ] Cut remaining CPU time spent scanning and mirroring large shader-visible descriptor heaps during heavy multi-zone streaming.
- [ ] Cap long-session Metal texture/heap/staging allocations so extended runs stay flat on unified memory.
- [ ] Expand exact wave64-to-SIMD32 cross-half LDS/UAV ordering (`MACBOX_HALVES_ORDER`, `MACBOX_HALVES_LDS_ORDER`, `MACBOX_HALVES_ACROSS`) with minimal barrier cost.
- [ ] Reduce per-frame `gpu_ms` through tighter encoder batching, IR lowering cleanup, and redundant barrier elimination.
- [ ] Grow synthetic test coverage in `tests/fixtures/hle-probe` and `tools/macos/test-metal.sh`.

## Docs & Contributing

- [docs/macos.md](docs/macos.md) — macOS Metal backend, environment switches, and controls
- [docs/architecture.md](docs/architecture.md) — crate layout and runtime data flow
- [docs/replay.md](docs/replay.md) — single-frame GPU capture and offline replay
- [docs/asset-policy.md](docs/asset-policy.md) — clean-room and static policy rules
- [CONTRIBUTING.md](CONTRIBUTING.md) / [DEVELOPING.md](DEVELOPING.md) — workflow and PR guidelines

Bug reports and PRs are welcome on [GitHub](https://github.com/0xjohnnydev/macbox-gdk/issues). Include your Apple Silicon model, commit hash, exact command, and relevant `MACBOX_LOG=info` / `MACBOX_METAL_STATS=1` output — keep everything clean-room (no proprietary binaries, assets, screenshots, or hashes).

## License

Declared GPL-3.0-or-later; see [LICENSE](LICENSE) and [docs/provenance.md](docs/provenance.md).

This port builds on [MacBox GDK](https://github.com/0xjohnnydev/macbox-gdk), with local runtime and GPU changes. Existing contributor credits and third-party license notices are preserved. The provenance document records outstanding questions about inherited source; passing the asset-policy check is not a license or provenance audit.
