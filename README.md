# Inference Brain

An inference manager for ordinary users: like LM Studio, but with all engines under the hood.

Inference Brain looks at your PC, recommends one engine and one model that fit it, and sets both up
with one button. Then it serves every model you have through one address that apps can use
(an OpenAI-compatible API), and it switches between models on the fly. A single engine cannot do
that.

**Why you would want it**

- You do not have to know which engine suits your graphics card and memory. It tells you, and says
  on what basis.
- Every app, SDK and agent tool talks to the same address, whichever engine runs the model.
- A model that is better on another engine is no longer a reason to reconfigure your tools. In an
  agent setup, the orchestrator can run on Strata while a sub-agent uses another engine for a 27B
  model, both through the same address.

**How to start.** On Windows, download the installer and run it
([Install on Windows (preview)](#install-on-windows-preview)). On Linux, unpack and install the
release package ([Install](#install)). The app opens on the setup, which leads you to a first
model.

<!-- Screenshot (hero): the setup wizard's recommendation step, with the recommended engine and model,
     its stated basis, and the one button that sets them up. -->

**Status.** Windows 10 and 11 (x86-64) with an NVIDIA card is the tested path. Linux is the primary
platform. AMD cards (the ROCm build of llama.cpp) are offered, untested (no AMD hardware). The
project is pre-1.0, and the Windows installer is an unsigned preview that was tested natively on one machine (RTX 5090 32 GB, NVIDIA driver 621.14); a native acceptance run of the installer is still to come ([details](#install-on-windows-preview)). It is licensed under either the Apache License 2.0 or the MIT license, at your option ([License](#license)). Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

## How it works

1. **It checks your PC.** The setup reads the memory of your graphics card and your system memory.
2. **It recommends.** It picks one engine and one model that fit, and lists a recommended model for
   each other engine. Each recommendation states its basis: measured on the same hardware, the
   maintainer's recommendation, or estimated. On Windows it warns when the page file is too small for a
   model even at the maximum size it is set to grow to.
3. **One button sets it up.** With your go-ahead it installs the engine, downloads the model and
   starts it. An engine install alone never downloads model weights.
4. **One address for your apps.** Chat apps, SDKs and agent tools use one OpenAI-style base URL
   (`http://<address>:<port>/v1`), by default protected by a token kept in the OS keyring. A request
   that names another registered model switches the endpoint to it: requests already running finish,
   the old server stops, the new one starts, and the request is answered when it is ready. You can
   also switch from the app, the tray, the terminal dashboard or `ib switch`. Which routes and
   request fields work is still the running engine's; see
   [client integrations](docs/integrations/README.md).

<!-- Screenshot (models screen): the Models screen with the registered models and the one that is
     running. -->

One model server runs at a time on one GPU, so models take turns and each change costs a stop and
a load. Temporary GPU leases let another program borrow the card and resume the model afterwards;
opt-in idle hibernation frees the card and, where the engine can export it, keeps the context. A
desktop app, a tray app, a terminal dashboard and the `ib` command line show lifecycle, readiness,
logs and the telemetry each engine exposes.

Inference Brain manages engine processes; inference is performed by the engine you install. The
repository includes no model weights or inference runtime. Engine downloads require an explicit
setup action. Engine-specific compatibility and hardware requirements still apply.

## The six engines

Each engine sits behind a small adapter, so adding another engine does not touch the rest of the
code.

| Engine | Good for | Linux | Windows (x86-64) | On Windows so far |
| --- | --- | --- | --- | --- |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | GGUF models on CPU, Vulkan or CUDA | installer (CPU, Vulkan, CUDA) | installer (CPU, Vulkan, CUDA; ROCm opt-in) | Natively exercised in an earlier build: install, CUDA build, a model answered. ROCm: offered, untested (no AMD hardware) |
| [vLLM](https://github.com/vllm-project/vllm) | models from a local path or a model ID | installer (isolated Python) | installer (community port, NVIDIA) | Installed natively, import check passed; no model run yet |
| [Strata](https://github.com/Niko1221/Strata) | large GGUF models with a prepared pack, using RAM beside the card | installer (NVIDIA) | installer (NVIDIA) | Natively exercised: one-button model setup, ready after 52 s, 112 to 126 tokens/s on five short prompts, without MTP |
| [PolyStrata](https://github.com/simplexai-labs/PolyStrata) | single-file GGUF models behind Strata's server | adopt an existing install | installer (NVIDIA RTX 20 to 50) | Installer checks passed natively; no model run yet |
| [NInfer](https://github.com/Neroued/ninfer) | `.ninfer` model artifacts on selected NVIDIA cards | adopt an existing install | installer (Windows 11, RTX 5090) | Installed natively and a model reached readiness; a visible answer is not yet confirmed |
| [FreeToken](https://github.com/FlashML-org/FreeToken) | models in a local directory | installer (isolated Python) | installer (NVIDIA) | Natively exercised: install, a model answered, a start refused for a model whose kernels are not shipped |

<!-- Screenshot (engines screen): the Engines screen with an installed engine, its build and its
     project link. -->

The native Windows results come from one machine (RTX 5090 32 GB, driver 621.14). An installer that
passes its checks qualifies the runtime, not a model, a driver or a speed. Windows setup installs
per user, brings each engine's own CUDA libraries and needs only the NVIDIA driver; see
[Windows CUDA policy](docs/backend-installers.md#windows-cuda-policy). Every engine, its builds and
its limits: [backend installers](docs/backend-installers.md).

## What kind of PC gets what

This is guidance, not a promise of speed. The setup decides from the real memory of your PC and
states the basis of each pick.

| Your PC | What the setup tends to offer |
| --- | --- |
| No dedicated graphics card | llama.cpp on the CPU, with a smaller GGUF model |
| AMD card | llama.cpp with Vulkan; the ROCm build is opt-in: offered, untested (no AMD hardware) |
| NVIDIA card with modest memory | llama.cpp with CUDA, with a model that fits in the card's memory |
| NVIDIA card with a lot of memory, and plenty of system memory | Larger models, for example on Strata, which uses system memory beside the card; the other NVIDIA engines where they fit |

The hardware each engine needs is in [backend installers](docs/backend-installers.md).


## Install

A release package needs no toolchain: unpack it, check it, install it for your own account, and
take it off again from the same directory.

```bash
sha256sum -c SHA256SUMS
tar xzf inference-brain-<version>-x86_64-linux.tar.gz
cd inference-brain-<version>-x86_64-linux
./install.sh --user          # --prefix /usr/local installs for every user
./uninstall.sh --user
```

`install.sh` copies the binaries, writes the launcher entries with the paths they now live at, and
records every file in a manifest that `uninstall.sh` follows; your catalog, data and models stay.
The libraries the two binaries need, with the package names of Arch and of Debian and Ubuntu, are
in [the package README](packaging/linux/README.md); the Arch recipe of the same tarball is
[packaging/aur/PKGBUILD](packaging/aur/PKGBUILD). Building and testing a package is
[development](docs/development.md#building-a-linux-release-package); the install at the machine is
[operation](docs/operation.md#install-from-the-release-package).

## Install on Windows (preview)

A GitHub Actions workflow builds a Windows installer for x86-64. It is an unsigned preview: the
local gate checks the Windows target on Linux only, and a native Windows acceptance run is still to
come. The workflow is described in [development](docs/development.md#hosted-windows-build).

1. **Get the files.** In the repository on GitHub open Actions, then "Windows build", then a
   finished run, and download the artifact `inference-brain-windows-x64` at the bottom of the page
   (kept for 30 days). A run is started there with "Run workflow", or by pushing a tag `v*`, which
   also puts the same files in a draft prerelease under Releases. The artifact is a zip with three
   files: `inference-brain-<version>-x86_64-windows-setup.exe` (the installer),
   `inference-brain-<version>-x86_64-windows-portable.zip` (`ib.exe`, `inference-brain.exe` and the two licence files,
   no installer) and `SHA256SUMS.txt`.
2. **Check the files** in PowerShell, in the folder you unpacked them to:
   `Get-FileHash -Algorithm SHA256 .\*.exe, .\*.zip` and compare each hash with `SHA256SUMS.txt`.
3. **Run the installer.** The installer is not code-signed, so Windows SmartScreen shows "Windows
   protected your PC": choose "More info", then "Run anyway". It installs for your own account and
   asks for no administrator rights. Windows 11 and current Windows 10 have the WebView2 runtime the
   window needs; where it is missing the installer downloads it, which needs the network.

**What it installs where.** `%LOCALAPPDATA%\Inference Brain\` holds `inference-brain.exe` (the
window and the tray icon), `ib.exe` (the daemon and the command line), the two licence files
`LICENSE-APACHE` and `LICENSE-MIT` (the project is `Apache-2.0 OR MIT`) and `uninstall.exe`, and the
Start menu gets an "Inference Brain" entry. The installer's last page offers to start the app and to
add a desktop shortcut. The app starts its daemon from the `ib.exe` beside it, so the two files stay
together (`INFERENCE_BRAIN_CONTROL_BIN` names another `ib`, see
[configuration](docs/configuration.md#environment-variables)). Your catalog, models, runtimes and
settings live elsewhere, in `%LOCALAPPDATA%\InferenceBrain` and `%APPDATA%\inference-brain`
([operation](docs/operation.md) has the table), and an update or an uninstall leaves them alone.
So does the bearer key of the local endpoint: it lives in Windows Credential Manager (generic
credential `InferenceBrain/gateway-token`), not in the profile, so apps you connected keep working
after a reinstall or a new profile. To retire it, regenerate it in Settings, or remove it after the
uninstall with `cmdkey /delete:InferenceBrain/gateway-token`; the next start makes a new one.
The installer hook also supplies the English caption of the install-mode page.

**First start.** Start "Inference Brain" from the Start menu. The window opens on the setup with an
empty catalog, and an icon appears in the notification area (the tray, possibly behind the `^`
arrow). Closing the window hides it there; "Quit" in the tray menu stops the daemon the app started.
"Start at login" is on until you turn it off in the tray menu or in Settings: the app then registers
itself under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (value `InferenceBrain`) and
is started at the next sign-in.

**Check that it works.** With the app running, open PowerShell in the install folder:

```powershell
cd "$env:LOCALAPPDATA\Inference Brain"
.\ib.exe status
```

`ib status` prints the daemon's status as JSON. A connection error means that no daemon answers,
usually because the app is not running.

**Uninstall.** Quit the app from the tray first, so that no daemon holds `ib.exe`. Then open
Settings, Apps, Installed apps (Apps & features on Windows 10), choose "Inference Brain" and
Uninstall, or run `uninstall.exe` in the install folder. It removes the program files, the shortcuts
and the "Start at login" entry. The box "Delete the application data" names only the folders called
`io.github.mgeldi.inference-brain`, which hold the web view's own data; the data directories above
stay until you delete them by hand. The portable zip needs no uninstall: turn "Start at login" off
in the app if you had it on, then delete the folder.

**Known limits.**

- SmartScreen warns about the unsigned installer and the unsigned `.exe` files.
- Engines offers Windows installers for llama.cpp, Strata, PolyStrata, NInfer, vLLM and FreeToken.
  llama.cpp can use CPU, Vulkan or CUDA; for an AMD card Vulkan is the default and llama.cpp's ROCm
  build is an opt-in: offered, untested (no AMD hardware). The other installers require supported
  NVIDIA hardware and a compatible driver. NInfer targets the RTX 5090. The vLLM installer uses a
  native community port. Installation checks the runtime. Model qualification is tracked
  separately; the table in [The six engines](#the-six-engines) says what has run natively.
- FreeToken starts only models whose kernels its prebuilt cache holds, unless a CUDA Toolkit and
  the C++ build tools are present; the setup installs neither, and a start that certainly cannot
  get its kernels is refused before the engine is launched.
- This is a Windows preview. Report issues with the log files in `%LOCALAPPDATA%\InferenceBrain\logs`.

### Build from source on Windows

The installer above is the way to a working copy. To build the same files yourself on Windows 10 or
11 (x86-64), install these first:

- the Microsoft C++ Build Tools (Visual Studio Build Tools, workload "Desktop development with
  C++", with the Windows SDK) and the WebView2 runtime;
- Rust through [rustup](https://rustup.rs/) (the toolchain in `rust-toolchain.toml` is fetched on
  the first build), and Git;
- Node 24 or newer and pnpm (the version in `desktop/ui/package.json`, `corepack enable` installs it).

Then, in PowerShell in the checkout:

```powershell
pnpm --dir desktop/ui install --frozen-lockfile
pnpm --dir desktop/ui run build
cargo build --locked --release --bin ib
cargo build --locked -p inference-brain-desktop --profile desktop-release --features custom-protocol
.\target\desktop-release\inference-brain.exe
```

`inference-brain.exe` looks for `ib.exe` beside itself, so copy `target\release\ib.exe` next to it
(or set `INFERENCE_BRAIN_CONTROL_BIN`). The installer itself is made by the Tauri bundler; the steps
are in [`.github/workflows/windows-build.yml`](.github/workflows/windows-build.yml).

## Build and configure

Install Rust through rustup only when building from source; the repository pins
its toolchain in `rust-toolchain.toml`. Packaged users do not need a Rust or
frontend toolchain.

```bash
pnpm --dir desktop/ui install --store-dir ~/.local/share/pnpm/store
pnpm --dir desktop/ui build
cargo run --release -p inference-brain-desktop --features custom-protocol
```

The first launch opens the setup app with an empty catalog. Choose an engine
recipe or adopt an existing installation by its folder, then register model files from their
current location or let the wizard set up a recommended model. The engines, their installers per
platform and what each needs are in [The six engines](#the-six-engines) and
[backend installers](docs/backend-installers.md); no engine installer downloads or starts a model.

Then validate the resolved configuration without loading a model:

```bash
./start-inference-brain.sh --list
./start-inference-brain.sh --doctor
```

The repository catalog contains portable examples. The desktop app keeps a
user's working catalog, runtime registrations and private paths in the
operating system's per-user data directory. Manual headless installs continue
to use the ignored `inference-brain.local.toml` overlay. Environment overrides
take precedence over the local overlay, which takes precedence over the
user catalog (`~/.config/inference-brain/catalog.toml`, optional) and the
catalog.
See [configuration](docs/configuration.md) and the
[optional backend examples](examples/README.md).

## Run

Start an idle supervisor in one terminal:

```bash
./start-inference-brain.sh daemon --idle
```

Control it from another terminal in the checkout:

```bash
./start-inference-brain.sh switch example-gguf
./start-inference-brain.sh status
./start-inference-brain.sh tui
```

Replace `example-gguf` with your catalog key. A successful switch means the
replacement process has been spawned. Wait for `startup.state` to become
`ready` before sending inference requests. Native cache restoration, when
available, finishes before this readiness barrier is released.

To unload without starting the fallback, or to shut down the supervisor:

```bash
target/release/ib unload
target/release/ib shutdown
```

The source installer builds and installs the Linux tray app for the current user:

```bash
scripts/install-app.sh
~/.local/bin/ib app
```

The tray app starts its supervisor idle. The installer also builds the desktop window
(it needs node, pnpm and the WebKitGTK development files; `--no-desktop` skips it, `--dry-run`
only prints the plan), and the tray's first menu entry, "Open Inference Brain", opens it on the
tray's daemon (`~/.local/bin/inference-brain`; the installer also takes away the window's older
name, `~/.local/bin/inference-brain-desktop`, when it finds one). Use the desktop app for guided
setup and model controls. See
[operation](docs/operation.md) for ownership, recovery, leases, and headless use.

The control API runs on a private local socket: on Linux a Unix socket in `XDG_RUNTIME_DIR`
(else `/tmp/inference-brain-<uid>`, directory 0700, socket 0600), on Windows a path derived from
the user's account. `INFERENCE_BRAIN_SOCKET` and `ib daemon --socket` choose another path. Linux
tray integration uses D-Bus and a desktop session with StatusNotifierItem support; a headless build
is available.

## How it works inside

A daemon supervises the model servers, one at a time on a GPU. The gateway is the public endpoint clients use; it
reads the model a request names and, when that model is not the one loaded, asks the supervisor to
switch. The supervisor starts and stops engine processes, holds GPU leases and waits for readiness;
an adapter per engine turns a catalog row into that engine's launch command and says how to tell it
is ready. The desktop app, tray, terminal dashboard and `ib` talk to the daemon over the control
API. To find your way in the code, start with
[The idea in five minutes](docs/architecture.md#the-idea-in-five-minutes).

### Backend differences

| Adapter | Model input | Native context export through this adapter | Telemetry |
| --- | --- | --- | --- |
| llama.cpp | Local GGUF | Slot state; hybrid/recurrent prefix reuse may require the supplied compatibility patch | Metrics and slots |
| vLLM | Local model path or backend-resolved model ID | No | Lifecycle and health; no backend rate collector |
| NInfer | Local backend artifact | No | Request log |
| FreeToken | Local model directory | No | `/v1/stats`; cumulative timing depends on backend support |
| Strata | Local GGUF plus prepared pack, MTP artifacts, and runtime checkout | Native state with a compatible engine and export configuration | `/metrics` |
| PolyStrata | Local single-file GGUF (split shards allowed), tokenizer directory, and runtime checkout | No | `/metrics` through Strata's server |

An adapter does not imply support for every model or quantization in its
backend. Native snapshots need matching launch identity and a safe slot mapping;
they do not make process-local session IDs persistent. Backends without native
export reload and prefill normally, or stay loaded according to hibernation
policy. See [hibernation and cache limits](docs/hibernation.md) and
[external patches](patches/README.md).

## Documentation

- [Product requirements and planned GUI/Windows scope](docs/requirements.md)
- [Configuration and paths](docs/configuration.md)
- [Desktop and headless operation](docs/operation.md)
- [Control API](docs/control-api.md)
- [Client integrations](docs/integrations/README.md): a chat client and an agent harness on
  the public inference port
- [Architecture and decision records](docs/architecture.md)
- [Backend install recipes and platform limits](docs/backend-installers.md)
- [Hibernation and context cache](docs/hibernation.md)
- [Development and release preparation](docs/development.md)

Logs and native snapshots can contain private prompts or inference state. Keep
machine configuration, runtime data, and captured logs outside version control.

## Contributing

Bug reports, fixes and documentation corrections are welcome. How to build, run
the local gate (`scripts/check.sh`), follow the style rules, update the docs
with a behaviour change and word a commit is in [CONTRIBUTING.md](CONTRIBUTING.md).
Issue forms and a pull request template guide the details. For the code's shape and where
to start, read [The idea in five minutes](docs/architecture.md#the-idea-in-five-minutes).

## Security

Report a vulnerability privately through GitHub's "Report a vulnerability" on
the repository's Security tab, not in a public issue. Supported versions, what to
include and what is in scope are in [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or
  <http://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

See [CONTRIBUTING.md](CONTRIBUTING.md#licence-of-contributions).
