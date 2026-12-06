# Linux acceptance after the Windows round

Most of what changed on Windows is not Windows-specific: the setup, the Strata draft layers (MTP),
the memory display, the sleep of an idle model, the gateway's guard and the speed figures live in
shared code. This is the checklist for the first run on a Linux machine (CachyOS, RTX 5090 with
32 GB, CUDA 13) after that round. It is a walk-through by hand, not a gate: the gate is
[Checks](../development.md#checks). Nothing here deletes a model unless a step says so.

## 1. Get the state

```bash
git fetch
git checkout main
git pull
git config core.hooksPath .githooks        # once per clone
```

## 2. Run the gate once

```bash
scripts/check.sh
```

About 37 test files that are Unix-only (`#[cfg(all(test, unix))]` or a single `#[cfg(unix)]` test)
were touched during the Windows work. They were compiled by a cross-check, never run. A red test
among them is an expected candidate, not a surprise: report each with its full output (the
test path, the assertion, the log) and do not fix the test to match first; the product line under
test may be what is wrong. Also run the headless build once, `cargo test --locked
--no-default-features`, and the desktop gate, `scripts/check-desktop.sh`
([Unix gating](../development.md#unix-gating)).

## 3. Build, start, doctor

Either way of the docs works; try the one you have not used:

- From source: `scripts/install-app.sh` ([tray app](../operation.md#tray-app)), or the build in
  [README.md](../../README.md#build-from-source).
- The Linux package: `scripts/package-linux.sh`, then `./install.sh --user` in the unpacked
  directory ([install from the release package](../operation.md#install-from-the-release-package)).

Then, from the checkout:

```bash
cargo run --locked --bin ib -- doctor --inventory
```

Expect the catalog to validate and one inventory line per model. Note every `note:` line.

## 4. End-to-end checks

Start with an empty data root if you want the first run (`ib uninstall-data` below, after the
rest), or with what is there. For each check: what to do, what to expect.

| Check | Do | Expect |
| --- | --- | --- |
| First run and one-button setup | Start the app, take the recommendation, press the one button ([first run](../operation.md#the-first-run), [recommended setup](../operation.md#the-recommended-setup)) | Engine and model download, the progress moves, a step that fetches nothing says it is preparing and shows no frozen download, the model answers in the Test |
| Swift 1.5 IQ3_S on Strata | Set it up on Strata | The start line carries none of the seven `STRATA_*` kernel switches that were forced off before, and loads the draft layers. Setup fetches about 4.9 GB. The engine log has `strata mtp: draft layer loaded` |
| Upgrade of an existing setup | With the model set up earlier without MTP, open its card or page | The offer "Make it faster (load MTP · 4.9 GB)", progress of the fetch, then a restart of the running model; the page says MTP only when the running line has it |
| Speed | Ask for long answers (about 1000 tokens) at temperature 0, several runs; not one-word prompts | Roughly 190 to 245 tokens/s on this card (the Windows measurement: 201 to 245, against 106 to 131 before). The first run after the engine starts is 15 to 25 % slower while the expert cache warms |
| Memory display | Load a model, watch the memory bar on Home | The loaded model's share is in the model's colour with a real figure, not zero or a dash |
| Sleep when idle | llama.cpp, one slot (`-np 1`), idle timeout reached ([hibernation](../hibernation.md)) | The model saves its cache and sleeps, or sleeps cold when the save fails; the next request wakes it. Never a 409 afterwards. The hint names the model and gives no `-np 1` advice for one slot |
| Gateway on the LAN | Give the model's raw arguments `--host 0.0.0.0` ([guarding the port](../operation.md#guarding-the-public-port-the-token-the-host-and-an-explicit-lan)); get the key with `ib gateway token`; from this machine and a second device call the port by LAN address and by host name | 200 with the key, 401 without it, 403 `host_forbidden` for a `Host` that is not this machine's. `GET /gateway` says `lan_exposed` |
| Switch chain | Switch across every installed engine in turn and back (`ib switch <key>`, or the window) | Each engine reaches ready, the previous one is gone, no leftover process, no stuck lease; `ib status` agrees with the window |
| Stop during a switch | Start a switch and stop it (`ib stop`, or the window) before the new model is ready | The switch ends, the state is `stopped` or the fallback, and a new start works |
| Speed figures | Compare Home and Activity with the engine's own log or `ib stats` | They agree with the engine; an answer under 256 tokens shows a dash, not a figure |
| FreeToken text | Open the FreeToken card or page on a machine or with the card listed | The text says it needs an NVIDIA card |
| Removing the data | `ib uninstall-data` (read the folders it prints), then `ib uninstall-data --yes` | Without `--yes` it only prints the data root, the settings folder and the catalog's folder. **With `--yes` it deletes them with everything in them: models, engines, logs and settings.** Quit the app first; the gateway key in the keyring and a model file added from another folder stay |

Run the last row last, and only on a machine whose models you can fetch again
([`ib uninstall-data`](../operation.md#commands)).

## 5. What to report back

- The failing tests with their names and full output, from every command above.
- The engine logs of every check that did not behave, from the log folder (`ib logs`, or the files
  under `$XDG_STATE_HOME/inference-brain/logs`).
- The speed table, in the form the repository publishes measurements: the hardware (card, driver,
  CUDA, RAM), the backend revision, the configuration (the model, the start line, the context, the
  temperature) and the method (prompt, tokens asked, runs, warm or first). Keep it separate from
  the synthetic gate, which is not a native qualification
  ([Tests](../../AGENTS.md#tests)).

## Edge0 on Linux

Edge0 145B Q3_K on this PC, measured on 2026-11-16 in the form the repository publishes measurements.
The figure the setup reads is the tuning recipe
[`pairs/measured/edge0-145b-q3k-rtx5090-edge0-0.2.0-cuda13.toml`](../../pairs/measured/edge0-145b-q3k-rtx5090-edge0-0.2.0-cuda13.toml);
this is its full record. It is a measurement of the engine, not an acceptance of the product's setup:
the engine was started by a script with `edge0-infer serve` and asked directly, not through the
public endpoint or the one-button setup. The product's own install, setup and gateway on the same PC are
recorded under [Engines built from source](#engines-built-from-source).

- **Hardware:** RTX 5090 (32 GiB), driver 620.70.06, Ryzen 7 9800X3D (16 threads), 92 GiB of system
  memory, CachyOS, CUDA Toolkit 13.4, GCC 16.2.1.
- **Backend revision:** Edge0 0.2.0 built from source at commit `3203c398` (edge0-strata engine
  0.1.55); model folder `Edge0/Edge0-145B-q3k` at revision `00f91ca2`.
- **Configuration:** the shipped row, `--model-option du=q8 --model-option ple-io=direct --strata-arg
  --vram-reserve-mib --strata-arg 4096`, with context 131072 unless a line says otherwise. The launch
  template of `edge0-infer` supplies the draft layers (MTP) and the rest of the engine's tuning, and
  `serve` refuses a row that overrides them.
- **Method:** per configuration one server start, a warm-up, then streamed answers of up to the
  stated tokens at temperature 0 with thinking off. Decode rate = completion tokens / time after the
  first token. Prefill rate = prompt tokens / time to the first token of one 16,800-token prompt.
  Peak card memory from `nvidia-smi` (the whole card, including about 1.4 GB the desktop holds) and
  peak resident memory of the process tree.

| Configuration | Decode tokens/s | Note |
| --- | --- | --- |
| Engine defaults (no reserve) | fails | "verify: instantiate: out of memory" on every answer; the card full at 31,905 MiB |
| The shipped row, 5 answers of up to 2000 tokens, two starts | 138.3 and 137.9 (135 to 141) | prefill 4,068 and 4,048 tokens/s; card 29,007 MiB; resident 45,470 and 45,525 MiB; ready in 12 to 14 s with the files cached |
| `du=q4`, the same, two starts | 144.1 and 145.4 (140 to 148) | +4.8 %; resident 43,979 and 43,855 MiB; prefill 4,189 and 4,211 |
| Reserve 3000, 2048, 1500 MiB (3 answers of 1000 tokens) | 136 to 145 | no gain; the card at 30,103, 31,055 and 31,603 MiB |
| `--pool-workers` 8, 12, 16 (3 x 1000) | 108 to 139, 130 to 139, 107 to 120 | worse than the engine's own choice |
| `--pcie-mode dma --pcie-frac 0.1` | 131 | worse |
| `--kv-resident 32768` | 130 to 139 | no gain, 1.7 GB more resident memory |
| `--context 262144` | 130 to 134 | about 3 % lower |

The engine's draft window and acceptance threshold are fixed by upstream's launch template and
`edge0-infer` rejects overriding them, so they were tried with copies of the template and are not
something Inference Brain can set: window 3 gave +3 %, 6 and 8 clearly less, a threshold of 0.7 +2 %.
Without the draft layer the engine does not start.

**Quality** ranks the two configurations of this one model; it is not a benchmark of the model.
Two sets of exact-check items at temperature 0 unless stated, each cell run twice or three times
because decoding is not repeatable: 14 arithmetic and logic items with 12 small Python functions run
against tests (set 1), and 12 counting and number-theory items with 10 harder Python tasks (set 2).

| | `du=q8` | `du=q4` |
| --- | --- | --- |
| Set 1, thinking on | 26/26, 26/26 | 26/26, 26/26 |
| Set 1, thinking off | 20/26, 20/26 | 19/26, 18/26 |
| Set 2, thinking on | 18/22, 20/22 | 20/22, 18/22 |
| Set 2, thinking on, the server's own sampling | 20/22 | 20/22 |

**Verdict.** The shipped row is within 5 % of the best configuration found, so its arguments stay:
`du=q8`, `ple-io=direct` and a 4096 MiB reserve. The reserve is required, not tuning: without one the
engine fails on a 32 GiB card that also draws a desktop.

`du=q4` is the one real speed option (+4.8 % decode, about 1.5 GB less resident memory) and lost
nothing measurable with thinking on (58/66 against 58/66 over the three runs of set 2); with
thinking off it scored 37/52 against 40/52, which 52 items cannot call a difference.

Thinking is the lever that matters for quality; the sampling made no measurable difference.

Not measured: the NVFP4 folder, the 120B model, context above 131072 in real use, concurrent
requests and long sessions.

### Edge0 145B NVFP4, added from the Hugging Face tab

Native run, 2026-11-16, same PC (RTX 5090 32 GiB, driver 620.70.06, CUDA Toolkit 13.4, Edge0 `0.2.0`
built by the installer): the folder `Edge0/Edge0-145B-NVFP4` (20 files, 106 GB on disk) was downloaded
and added through "Add a model", "Hugging Face", "Download and set up" in the real window on a scratch
home. Every file was verified, the row was added without arguments and the model started.

From the click to "Ready": about 22 minutes at about 117 MB/s. Through the gateway, 5 answers of 2000
tokens at temperature 0: 122.3, 113.2, 118.4, 112.8, 118.1 tokens/s (wall time after the first token),
with 29,061 MiB on the card including about 1.4 GB of desktop. The Q3_K folder decodes 138 tokens/s on
the same card and settings.

Answer quality of the two formats was not compared, and the folder's fit shown before the download is
an estimate, not a measurement.

## Engines built from source

The Linux source-build installers for Edge0, PolyStrata and NInfer
([Engines built from source on Linux](../backend-installers.md#engines-built-from-source-on-linux)),
run through the product on 2026-11-16 and recorded in the form the repository publishes measurements.
This is a native qualification of the installers on one PC. The unit tests behind them use synthetic
archives and fake tools and say nothing about a real compiler.

- **Hardware and system:** RTX 5090 (32 GiB), driver 620.70.06, Ryzen 7 9800X3D (16 threads), CachyOS,
  CUDA Toolkit 13.4 at `/opt/cuda`, GCC 16.2.1, CMake 4.5, Ninja.
- **Backend revisions:** Edge0 0.2.0 (commit `3203c398`), PolyStrata 0.1.45-poly.9 (`83a7a33`), NInfer
  `64d10fb`, each as pinned by the recipe.
- **Method:** a fresh home, the Linux package of this tree installed into it, and every step taken
  through the real window on a private display. The CUDA toolkit's `bin` folder was deliberately not on
  the window's `PATH`, as for an app started from the desktop. Wall time runs from the click to the
  published runtime (download, build and checks).

| Engine | Install, click to published runtime | Published runtime | Build steps alone (earlier builds by hand, same steps) |
| --- | --- | --- | --- |
| Edge0 0.2.0 | 256 s (staging peaked at about 0.65 GB) | 476 MB | engine 160 s, `edge0-infer` 21 s |
| PolyStrata 0.1.45-poly.9 | 158 s | 424 MB | 105 s |
| NInfer 64d10fb | 213 s | 286 MB | 235 s |

- **Toolchain.** `nvcc` was found in `/opt/cuda/bin` although it was not on the `PATH`, and that
  folder was put first on the `PATH` of the build steps; the job log says so. Edge0's engine was built
  with `-DCMAKE_CUDA_ARCHITECTURES=120` (the card list, not `native`).
- **Log and checks.** The job log kept the whole compiler output and the check lines: `edge0-infer
  serve --help`, `strata` reporting 0.1.55, the PolyStrata Python check and `ninfer-serve --help`. After
  each install the staging folder was empty and no compiler process was left.
- **Cancel.** During NInfer's build, with 35 compiler processes running, a cancel ended all of them within
  2 s, left the staging folder empty and published no runtime folder.
- **Reinstall.** "Reinstall the tested version" of PolyStrata while another model was serving rebuilt it
  in place, and that model started afterwards.
- **Models answered through the gateway on every built engine.** Edge0 145B Q3_K: the one-button setup
  found the engine "already installed", the product downloaded the 98 GB model folder, the model loaded in
  21 s, and three answers of 1000 tokens decoded at 139, 147 and 149 tokens/s. A 27B `.ninfer` version 3
  artifact on NInfer. A GLM 5.3 Flash GGUF on PolyStrata. Strata's bundled Python, with pillow 13.0.0
  where both upstreams pin 12.3.0, started both Python servers.
- **Switching.** After the unpatched NInfer stopped, the next start was refused for about a minute
  ("127.0.0.1:<port> is unavailable: Address already in use"), because its server listens with
  `SO_REUSEPORT` only. That was fixed in the same change by settling the engine's port after each stop
  (`backend_port`; see [Operation](../operation.md#lifecycle-and-readiness) and the changelog). With it,
  eight back-to-back switches NInfer, PolyStrata, NInfer, Edge0, NInfer, NInfer, PolyStrata, Edge0 were
  ready in 4 to 16 s each and all answered.
- **Edge0 0.3.0, 2026-11-17.** After the pin moved to `v0.3.0` (commit `bc2dc409`), the same PC (driver
  620.70.06, CUDA Toolkit 13.5) installed it through the Engines screen of the real window, in a fresh
  home on a private display: 356 s from the click to the published runtime (482 MB), while a Swift 1.5
  model was loaded and answering on Strata. So the time is not comparable with the 256 s above.
  - The job log has the three checks passing (`strata` reporting 0.1.55).
  - PolyStrata (185 s) and NInfer (240 s) were installed in the same session under the same load, as
    were llama.cpp, Strata, vLLM and FreeToken: all seven engines read "Tested, pinned".
  - No model was started on Edge0 0.3.0.

**Not verified:** a PC without the toolchain or with an old CMake or toolkit (unit tests with fake tools
only); a driver as old as 580.65; a PC with several cards (the list of capabilities such as `86;120`
was not built); any of this on another distribution; the Windows behaviour of the port settling.
