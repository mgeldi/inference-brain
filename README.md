# Inference Brain

A local multi-backend inference manager with a native desktop setup and control
app. Install or adopt backend runtimes, register models, manage lifecycle and
inspect local health from the GUI, CLI or terminal dashboard.

Inference Brain manages backend processes; inference is performed by the
backend you install. The repository includes no model weights or inference
runtime. Backend downloads require an explicit setup action, and a backend
install never downloads model weights. Backend-specific compatibility and
hardware requirements still apply.

**Platforms and status.** Linux is the primary platform. Windows 10 and 11
(x86-64) is a preview: an unsigned installer that has had no native acceptance
run yet (see [Install on Windows (preview)](#install-on-windows-preview)). The
project is pre-1.0. It is licensed under either the Apache License 2.0 or the
MIT license, at your option ([License](#license)). Contributions are welcome:
see [CONTRIBUTING.md](CONTRIBUTING.md).

## What it does

- Launches and supervises configured models with llama.cpp, vLLM, NInfer,
  FreeToken, Strata, and PolyStrata adapters.
- Provides a native desktop app, terminal dashboard, Linux tray app, and a local
  HTTP control API on a Unix socket. On Linux the default path is per user
  (in `XDG_RUNTIME_DIR`, else `/tmp/inference-brain-<uid>`) and the socket is
  private through file modes (directory 0700, socket 0600); on Windows the path is derived from the user's account.
  `INFERENCE_BRAIN_SOCKET` and `ib daemon --socket` choose another path.
- Tracks lifecycle, readiness, logs, and the telemetry each backend exposes.
- Coordinates temporary GPU leases with automatic model resume.
- Supports opt-in idle hibernation and native context preservation where the
  backend and launch configuration can export compatible state.

Linux and native Windows are product targets. The Windows build uses native
process supervision, private local IPC, user data paths, Credential Manager and
the desktop GUI; individual backend recipes remain platform-specific. A
cross-build is not a native Windows acceptance test. Linux tray integration
uses D-Bus and a desktop session with StatusNotifierItem support. A headless
build is available.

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
   `inference-brain-<version>-x86_64-windows-portable.zip` (`ib.exe` and `inference-brain.exe`,
   no installer) and `SHA256SUMS.txt`.
2. **Check the files** in PowerShell, in the folder you unpacked them to:
   `Get-FileHash -Algorithm SHA256 .\*.exe, .\*.zip` and compare each hash with `SHA256SUMS.txt`.
3. **Run the installer.** The installer is not code-signed, so Windows SmartScreen shows "Windows
   protected your PC": choose "More info", then "Run anyway". It installs for your own account and
   asks for no administrator rights. Windows 11 and current Windows 10 have the WebView2 runtime the
   window needs; where it is missing the installer downloads it, which needs the network.

**What it installs where.** `%LOCALAPPDATA%\Inference Brain\` holds `inference-brain.exe` (the
window and the tray icon), `ib.exe` (the daemon and the command line) and `uninstall.exe`, and the
Start menu gets an "Inference Brain" entry. The installer's last page offers to start the app and to
add a desktop shortcut. The app starts its daemon from the `ib.exe` beside it, so the two files stay
together (`INFERENCE_BRAIN_CONTROL_BIN` names another `ib`, see
[configuration](docs/configuration.md#environment-variables)). Your catalog, models, runtimes and
settings live elsewhere, in `%LOCALAPPDATA%\InferenceBrain` and `%APPDATA%\inference-brain`
([operation](docs/operation.md) has the table), and an update or an uninstall leaves them alone.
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
  llama.cpp can use CPU, Vulkan or CUDA; for an AMD card Vulkan is the default and ROCm is a
  separate choice, offered, untested (no AMD hardware). The other installers require supported NVIDIA hardware and
  a compatible driver. NInfer targets the RTX 5090. The vLLM installer uses a native community port.
  Installation checks the runtime. Model qualification is tracked separately.
  See [backend installers](docs/backend-installers.md).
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

The first launch opens the setup app with an empty catalog. Choose a backend
recipe or adopt an existing installation by its folder, then register model files from their
current location. The managed recipes cover llama.cpp on Linux (the CUDA,
Vulkan or CPU build the card and the libraries choose) and on Windows (CPU and Vulkan),
isolated Linux Python installs for vLLM and FreeToken, and Strata's
runtime and engine on Linux with an NVIDIA card (no model is downloaded or started
by any of them). NInfer and PolyStrata, and Strata elsewhere, can be adopted.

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

## Backend differences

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
Issue forms and a pull request template guide the details.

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
