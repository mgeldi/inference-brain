<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-header-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/readme-header-light.png">
  <img src="docs/images/readme-header-light.png" alt="Inference Brain: eight engines, one address." width="1440">
</picture>

A local inference manager for one PC. It installs and supervises eight inference engines:
**llama.cpp**, **Strata**, **Edge0**, **vLLM**, **FreeToken**, **PolyStrata**, **NInfer** and
**Basalt**. It recommends a model and an engine that fit your hardware, and puts every model
behind one OpenAI-compatible address, `http://127.0.0.1:8081/v1`, with one key. Name another
model in a request and it switches.

It runs no model itself and ships no engine and no weights. It is the layer between your apps and
the engines: engines come from their publishers and models from Hugging Face, both downloaded and
checked when you ask.

- **Who it is for:** people who run several local engines or models and want one address for their
  apps, SDKs and agent tools. An agent harness can give its orchestrator and its sub-agents
  different models through the same endpoint.
- **Engines:** four are Core (set up with a model by one button, started and measured), four are
  Preview (they run, are less tested and mostly need a model of your own). The table
  [below](#the-eight-engines) says what each is good for.
- **What you get:** a desktop window, a tray app, the `ib` command line and a background daemon.
- **Where it runs:** Windows 11 with an NVIDIA card (tested on one RTX 5090) and Linux x86-64.
  AMD cards and CPU-only PCs work through llama.cpp and are untested.
- **State:** pre-1.0, built for a machine you own. Read [Honest caveats](#honest-caveats) before
  you rely on it.
- **Licence:** Apache-2.0 or MIT.

## Honest caveats

- **Most of this code was written by AI coding agents** (in the current jargon: vibe-coded). The
  maintainer decides what is built and tests the result on real hardware. There is a strict local
  gate (formatting, lints, thousands of tests). It catches regressions; it is not a review by
  someone who did not write the code.
- **No independent security review has happened yet.** The design is careful for a single machine:
  the control API is a private socket, the inference port stays on the loopback behind a key from
  the operating system's keyring, and downloads are checked against pinned SHA-256 sums
  ([SECURITY.md](SECURITY.md)). None of that has been audited by someone else. Please do not run it
  on security-critical systems, and do not open its port to a network, until it has been.
- **"Good enough" is the goal.** It is meant to be a dependable local inference manager, not a
  hardened product. Expect rough edges; [Status](#status) says what has and has not been tested.

## What it does

**Eight engines, one manager.** Each engine is a program of its own, with its own installation, its
own server and, often, its own interface. Running more than one by hand means installing each,
keeping each alive and re-pointing your tools whenever you change engine or model. Inference Brain
takes that part over: it installs and supervises the engines, starts and stops them, and keeps your
models in one catalog. The engines still come from their publishers, and the app checks what it
downloads against pinned SHA-256 sums.

**One endpoint for all of them.** Every model, whichever engine serves it, answers on one
OpenAI-compatible address with one key. Your app or agent connects once. After that you change
model and engine by naming another model in the request, and the gateway does the switch behind it:
the running engine stops, the right one starts, and the request is answered when the model is ready.
[One address for every model](#one-address-for-every-model) shows it.

**An API for the manager itself.** The daemon answers a local control API over a private Unix
socket, so a script or an agent can drive Inference Brain directly:

- switch the running model on the fly, or put it into another runtime mode;
- give each kind of work its own role, so that a request names the role instead of a model: an
  orchestrator on one model, an implementer on another, each with its runtime mode, declared once
  in the catalog;
- borrow the graphics card with a GPU lease: Inference Brain unloads the model, a training run or
  another job that needs the memory gets the card, and the model loads again when the last lease
  ends.

## The desktop app in use

**The setup suggests, you press one button.** It reads your graphics card and memory and shows one
top pick, a "Faster" and a "Better answers" alternative, and one suggestion per engine. Each
suggestion says what it is based on: measured on the same hardware, the maintainer's
recommendation, or estimated. Which PC gets which kind of pick is in
[what kind of PC gets what](docs/operation.md#what-kind-of-pc-gets-what).

![The setup recommends a model and an engine for this PC, with the basis of the pick and one button that sets both up](docs/images/setup-recommendation.png)

**Start shows the running model and the address for your apps.** The address, the model name and
the key are there to copy. Models lists what is on this PC and what else would fit, with a bar
that shows how much of a model sits on the graphics card and how much in system memory. Engines
shows every engine in one place: which are installed, which version the app installs, and a link
to each project. A model has its own page with the memory it needs and the context length you can
choose. The table [below](#the-eight-engines) lists the engines; more pictures are under
[Screens](#screens).

![The Start screen with a running model, its speed, and the address, model name and key that apps use](docs/images/home-running-model.png)

## Documentation

The [user manual](docs/user/README.md), in [English](docs/user/en/README.md) and
[German](docs/user/de/README.md), walks through install, setup, every screen and troubleshooting.
An AI agent that uses a running Inference Brain as its model provider reads
[for agents](docs/integrations/for-agents.md); `llms.txt` indexes both. The operator and developer
reference is listed under [Contributing](#contributing).

## Install on Windows (preview)

Windows 11 on x86-64 (Windows 10 has not been tried). The installer is an unsigned preview; it installs for your own account
and asks for no administrator rights.

1. **Download.** Take the files of a published release from the
   [Releases](https://github.com/mgeldi/inference-brain/releases) page. They are built by the
   "Windows build" workflow. There are three files: `inference-brain-<version>-x86_64-windows-setup.exe` (the
   installer), `inference-brain-<version>-x86_64-windows-portable.zip` (the two programs, the licence
   files and the third-party notices, without an installer) and `SHA256SUMS.txt`.
2. **Check.** In PowerShell, in the folder with the files, run
   `Get-FileHash -Algorithm SHA256 .\*.exe, .\*.zip` and compare each hash with `SHA256SUMS.txt`.
3. **Run the installer.** Windows SmartScreen shows "Windows protected your PC", because the file
   is not code-signed: choose "More info", then "Run anyway". Where the WebView2 runtime is missing,
   the installer downloads it. The installer speaks German on a German Windows and English
   otherwise.
4. **Start "Inference Brain"** from the Start menu. The window opens on the setup, and an icon
   appears in the notification area. Closing the window hides it there; "Quit" in the icon's menu
   stops everything.

**Update.** The app tells you when a new version is out and installs it on one click: it downloads the
installer, compares its SHA-256 with the release's `SHA256SUMS.txt`, closes, installs and starts again. The
installer is not signed, so this shows that the file is the one the release page offers and no more.

**What it puts where.** The programs (`inference-brain.exe`, `ib.exe`, the two licence files, the
third-party notices and `uninstall.exe`) go to `%LOCALAPPDATA%\Inference Brain\`, with a Start menu entry. Your models,
engines, logs and downloads live apart from them, in `%LOCALAPPDATA%\InferenceBrain`; your settings
(`app.toml`, `ui.toml`) and the catalog the app keeps (`inference-brain.models.toml`) are in
`%LOCALAPPDATA%\inference-brain`. A catalog of
your own, if you write one, goes in `%APPDATA%\inference-brain\catalog.toml`
([paths](docs/configuration.md#user-catalog)). "Start at login" is on until you turn it off in Settings or in the
tray menu.

**Uninstall.** Quit the app from the tray icon first. Then remove "Inference Brain" under Settings,
Apps, Installed apps, or run `uninstall.exe` in the install folder. This removes the programs, the
shortcuts and the "Start at login" entry. Everything else stays, as the uninstaller's page says:

- your models, engines, logs, settings and catalog in `%LOCALAPPDATA%\InferenceBrain`,
  `%LOCALAPPDATA%\inference-brain` and `%APPDATA%\inference-brain`;
- the folder of the app's control socket in `%ProgramData%` (`IB-` and a code of your account);
- the window's own web data (`%LOCALAPPDATA%\io.github.mgeldi.inference-brain`);
- model files you added from another folder, which stay where they are;
- the keys the app stored in the Windows Credential Manager (entries named `InferenceBrain/...`;
  remove them there by hand).

The uninstaller's box "Also delete models, engines and settings" deletes the first three of these
and nothing else. It is off by default, and a silent uninstall (`uninstall.exe /S`) never deletes
them. A later install finds and uses what stayed, and says so. To start fresh, tick the box, or
quit the app and run `ib.exe uninstall-data` (it lists the folders, `--yes` deletes them).

The portable zip needs no uninstall: turn "Start at login" off, then delete the folder.

**Known limits.** Inference Brain sets up every engine except llama.cpp on NVIDIA cards only and
refuses the install on a PC without a supported card ([hardware](#hardware)). The engines
themselves are not limited to NVIDIA: Strata, for example, also runs on AMD and Intel cards.
FreeToken starts only models whose kernels it ships prebuilt, unless a
CUDA Toolkit and the C++ build tools are present. An engine install checks the engine, not every
model. Please report problems with the log files in `%LOCALAPPDATA%\InferenceBrain\logs`. How the
installer is built is in [development](docs/development.md#hosted-packages); building the app
yourself is under [build from source](#build-from-source).

## Install on Linux

x86-64. The release carries `inference-brain-<version>-x86_64-linux.tar.gz`; the checksums of the
files of the release are in its `SHA256SUMS.txt`.
Unpack it, run `./install.sh --user`, and `./uninstall.sh --user` takes it off again; nothing is
compiled. The libraries it needs are listed in
[the package README](packaging/linux/README.md), the steps in
[install from the release package](docs/operation.md#install-from-the-release-package).

From a checkout, `scripts/install-app.sh` builds and installs `ib` and the window for your account
([tray app](docs/operation.md#tray-app)).

The Windows-era changes of this version have not been verified on Linux again yet. The package of
this release was built by the hosted workflow, and it was installed, run and removed in Arch and
Ubuntu containers, without a GPU (see [Status](#status)).

## One address for every model

Apps, SDKs and agent tools use one base URL, `http://127.0.0.1:8081/v1` by default, and one key.
The Start screen shows both; `ib gateway token` prints the key in a terminal. The key is kept in
the keyring of the operating system.

```bash
curl -sS http://127.0.0.1:8081/v1/chat/completions \
  -H "Authorization: Bearer $INFERENCE_BRAIN_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"model":"strata-swift-1-5-iq3-s","messages":[{"role":"user","content":"Hello"}]}'
```

To switch models, name another one in `model`. Requests that are running finish, the old engine
stops, the new one starts, and your request is answered when the model is ready. In an agent
harness, the orchestrator can use a model on Strata while a sub-agent uses a 27B model on NInfer,
both through the same address.

One model runs at a time on one graphics card, so models take turns and a switch costs a load of
tens of seconds. Which request fields and routes work beyond chat completions depends on the engine
that runs. More: [client integrations](docs/integrations/README.md) and
[the routed switch](docs/operation.md#the-routed-switch-on-the-public-inference-port).

## The eight engines

| Engine | Tier | Good for | On Windows with an NVIDIA card | On Linux, the app installs it as |
| --- | --- | --- | --- | --- |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | Core | GGUF models on any PC: CPU, Vulkan or NVIDIA (CUDA) | Installed, started, answered | Release binary |
| [Strata](https://github.com/Niko1221/Strata) | Core | Very large models that use system memory beside the graphics card | Installed, started, answered; speed measured (see [Status](#status)) | Release archives |
| [Edge0](https://github.com/Edge0-AI/Edge0) | Core | The released Edge0 145B folder on its own engine (a Strata fork behind `edge0-infer`) | Installed, started, answered; speed measured on an RTX 5090; elsewhere the vendor's figures | Built on the PC from pinned source |
| [vLLM](https://github.com/vllm-project/vllm) | Preview | Many parallel requests on an NVIDIA card | Installed (community port), started, answered | Pinned packages in its own Python environment |
| [FreeToken](https://github.com/FlashML-org/FreeToken) | Preview | Small, frugal models from a local folder | Installed, started, answered | Pinned packages in its own Python environment |
| [PolyStrata](https://github.com/simplexai-labs/PolyStrata) | Preview | Single-file GGUF models behind Strata's server | Installed, started, answered | Release archive with the CUDA 13 runtime libraries on the PC |
| [NInfer](https://github.com/Neroued/ninfer) | Preview | Its own `.ninfer` model format on selected NVIDIA cards | Installed (community port, RTX 5090 only), started, answered | Built on the PC from pinned source (RTX 5090 only) |
| [Basalt](https://github.com/jesdga95/basalt) | Core | One `.basalt` pack per model on an NVIDIA Blackwell card, experts in system memory | Installed, updated, started, answered with text and images | Release archives and NVIDIA's CUDA 13 libraries (Blackwell card needed) |

Core engines are set up with a model by one button, started and measured. Preview engines ("Vorschau"
in the German window) run, are less tested and mostly need a model of your own; the app tags them
and hides none.

All eight were set up through the app and answered through the endpoint on one Windows 11
PC with an NVIDIA RTX 5090. Basalt's current recipe installs 0.11.0; its 0.9.0 release added the Mistral 5 Nano Preview pack. Its 0.4.1 Linux test on an
RTX 5090 on 2026-11-18 covered chat, streaming, the Anthropic route, images, model switching and
unloading. Strata's current release is
0.2.41 with Control 0.1.93 and the Qwen engine at 0.1.93 on Linux and Windows. AMD cards: llama.cpp uses Vulkan by default, and its ROCm build is offered,
untested (no AMD hardware).

On Linux all eight engines install from the app. llama.cpp, Strata, PolyStrata, vLLM, FreeToken and Basalt come
from their makers' releases or pinned packages; Edge0 and NInfer are built
on the PC from a source pinned by SHA-256, with the PC's own CUDA Toolkit, CMake, Ninja and compiler.
The app installs none of those tools, and an install on a PC without them is refused before anything is
downloaded ([how](docs/backend-installers.md#engines-built-from-source-on-linux)). The table's Windows
column does not apply there, and the Linux re-check is pending (see [Status](#status)).

### Engines and models come from their publishers

Neither the repository nor the installer contains an engine or model weights. When you press
install, the app downloads the engine from its publisher's release page and checks it against the
SHA-256 the app pins. For vLLM and NInfer on Windows it takes a community port of the project.

On Linux the three engines that publish no Linux binary are an exception in kind only: the app
downloads their source at a pinned commit, checks it the same way and builds it on the PC.

Models are downloaded from Hugging Face. The app shows a model's licence before the download and
refuses one whose card records no licence.

Each engine and each model stays under its own licence, which you accept with its publisher, not
with this project; some model licences limit commercial use. The sources of every build are listed
in [backend installers](docs/backend-installers.md), model downloads in
[operation](docs/operation.md#model-downloads-from-hugging-face). How the
engines differ for a client is in
[adapter differences](docs/configuration.md#adapter-differences).

### Hardware

- **NVIDIA:** Inference Brain sets up every engine except llama.cpp on NVIDIA cards only, on
  Windows and on Linux, and refuses an engine install whose driver floor this PC does not meet.
  NInfer's Windows port targets the RTX 5090. Very large models (Strata, PolyStrata) keep part of
  the model in system memory, so RAM matters as much as the card.
- **AMD or no GPU:** llama.cpp runs on the CPU or through Vulkan; its ROCm build is offered,
  untested. No other engine is set up on these PCs, although several of them run on AMD cards
  themselves.
- The setup reads the card, its memory and the system memory and only recommends what fits; which
  PC gets which kind of pick is in [what kind of PC gets what](docs/operation.md#what-kind-of-pc-gets-what).

## Status

The project is pre-1.0.

- **Windows 11 with an NVIDIA card: tested** on one machine (RTX 5090 with 32 GB, driver 621.14,
  about 94 GiB of RAM): all seven engines were set up, started and answered natively. The installer is
  an unsigned preview.
- **AMD cards: offered, untested (no AMD hardware).** This covers llama.cpp with Vulkan and its
  opt-in ROCm build.
- **Linux:** the code targets it and a release package and a source install exist. The release
  package of 0.5.0 was built by the hosted workflow and installed, run and removed in Arch and
  Ubuntu containers, without a GPU. The changes made for Windows have not been verified on Linux
  again yet.

Measured on that machine (RTX 5090 32 GB) with Strata 0.1.57 (cuda13), through the product's
endpoint, warm, as the mean of 15 short prompts at temperature 0.7, before the draft layers (MTP) and
the engine's own kernel choice shipped (2026-11-12): Swift 1.5 IQ3_S 117.7 tokens per
second, Swift 1.5 IQ3_XXS 128.7, Unsloth UD-IQ4_XS 106.2. The measurement files are in
[pairs/measured](pairs/measured/); the IQ3_S file now carries the figure with MTP of the table below
(183.1, 2026-11-14), which the setup shows for that model. The method is in
[operation](docs/operation.md#the-engine-the-setup-installs). Other hardware gives other numbers.

One model per engine on the same machine (Windows 11 Pro, RTX 5090 32 GB, driver 621.14, 93.6 GiB
RAM, 16 threads), nothing else running. Method: through the product's endpoint with the key. Per
model one cold request (a switch from the previous model) and one warm-up, then 15 different
streamed prompts at temperature 0.7 and `max_tokens` 300; every answer reached 300 tokens, and
reasoning text counts.

Decode speed is (completion tokens - 1) / (time from the first to the last token); the figure is
the median, with the range in brackets. Context 32768 for every row; the other launch arguments are
the ones the app chose. The GPU ran at its full memory clock (13801 MHz) in every run of
2026-11-14.

Four rows were measured on 2026-11-14 with the release candidate rc7. The PolyStrata and NInfer
rows are from 2026-11-13 (an earlier release candidate, same method), as neither engine has a
model the app sets up by itself.

| Engine (build) | Model | Launch arguments the app set | Decode tokens/s | First token | Measured |
| --- | --- | --- | --- | --- | --- |
| llama.cpp b11960 (CUDA 13.4) | gpt-oss 20B MXFP4, 11.3 GB | `-c 32768 --metrics` | 359.5 (356.1-363.4) | 0.064 s | 2026-11-14 |
| Strata 0.1.57 (cuda13), draft layers (MTP) | Swift 1.5 IQ3_S, 78 GB, card and RAM | `--expert-cache auto --prefill auto --spec 4 --spec-min-p 0.5 --mtp <work>/mtp/rt --kv int8 --vram-reserve-mib 2037`; the engine chooses its kernels | 183.1 (155.5-217.3), warm: the third pass of the run; the first pass after a fresh start read 138.7 | 0.207 s | 2026-11-14 |
| PolyStrata 0.1.45-poly.7 | Qwen3.6 35B-A3B UD-IQ4_XS, 16.5 GB | `--expert-profile` (app-managed) | 245.1 (232.1-256.4) | 0.100 s | 2026-11-13 |
| NInfer 0.9.1 (CUDA 13.1, Windows port) | qwen3_8_27b, 19.0 GB | `--kv-capacity 32768` | 81.4 (81.3-81.6) | 0.086 s | 2026-11-13 |
| vLLM 0.29.0 (Windows CUDA port) | Qwen3 4B BF16, 7.5 GB | `serve <folder> --max-model-len 32768` | 160.8 (160.6-161.1) | 0.030 s | 2026-11-14 |
| FreeToken 0.2.2+g9866a699f | Qwen3 4B, 7.5 GB | `serve --num-tokens 32768` | 171.7 (171.4-172.1) | 0.035 s | 2026-11-14 |

Swift with MTP gains more on long answers than on these short, reasoning-heavy ones: at temperature
0, warm, in 300- and 1000-token answers, it decoded 201 to 245 tokens per second (median per class,
drafts accepted about 69 %), against 106 to 131 without the draft layers on the same day.

These figures show that each engine ran through the one endpoint on this PC; they are not a
comparison of the engines, since every row runs a different model.

## Screens

| | |
| --- | --- |
| ![The setup downloads and checks the model while the engine is already installed](docs/images/setup-progress.png) | ![The Models screen with the installed model and a list of further models that suit this PC](docs/images/models.png) |
| ![The Engines screen with the eight engines, their builds and versions](docs/images/engines.png) | ![A model's page with the context length and the memory it needs](docs/images/model-detail.png) |

## Build from source

You need Rust through [rustup](https://rustup.rs/) (`rust-toolchain.toml` pins the version), Node
24 or newer with pnpm 12.23.0, and Git; on Windows also the Microsoft C++ Build Tools and the
WebView2 runtime, on Linux the WebKitGTK 4.1 development files.

```bash
pnpm --dir desktop/ui install --frozen-lockfile
pnpm --dir desktop/ui run build
cargo build --locked --release --bin ib
cargo build --locked -p inference-brain-desktop --profile desktop-release --features custom-protocol
```

Copy `ib` beside `inference-brain` in `target/desktop-release/` and start the window. The full
steps are in [building on Windows](docs/development.md#building-on-windows) and, for Linux,
`scripts/install-app.sh` ([tray app](docs/operation.md#tray-app)). `ib` alone is the daemon and
command line; `cargo build --locked --release --no-default-features --bin ib` builds it without the
GUI, tray or D-Bus parts for a headless machine ([terminal and headless
use](docs/operation.md#terminal-and-headless-use)).

## Contributing

Bug reports, fixes, documentation corrections and new engine adapters are welcome; start with
[CONTRIBUTING.md](CONTRIBUTING.md). To add an engine you write one adapter: the adapter is the
communication layer between that engine and Inference Brain, and the rest of the code does not
change. [The idea in five minutes](docs/architecture.md#the-idea-in-five-minutes) explains the
design, and [Add a backend](docs/architecture.md#add-a-backend) lists the steps. The working rules
are in [AGENTS.md](AGENTS.md). There is one gate, and it runs locally: `scripts/check.sh`
([development](docs/development.md)).

Further reading: [operation](docs/operation.md) (desktop, tray, terminal and headless use),
[configuration](docs/configuration.md), the [control API](docs/control-api.md),
[hibernation and the context cache](docs/hibernation.md) and
[requirements](docs/requirements.md).

Report a vulnerability privately, as [SECURITY.md](SECURITY.md) describes. Logs and saved model
state can contain private prompts, so keep them out of version control. What changed between
versions is in [CHANGELOG.md](CHANGELOG.md).

## License

Licensed under the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>).

The packages also ship `THIRD-PARTY-NOTICES.txt`: the licences and copyright notices of the
Rust crates, npm packages and fonts the programs include. It is generated by
`scripts/generate-third-party-notices.py` ([Third-party notices](docs/development.md#third-party-notices)).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions. See [CONTRIBUTING.md](CONTRIBUTING.md#licence-of-contributions).
