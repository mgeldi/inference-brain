# Inference Brain

Inference Brain is an inference manager: like LM Studio, but with six engines under the hood
instead of one. It looks at your PC, recommends a model and an engine that fit it, and one button
downloads, installs and starts both. Every model you have is then reachable through one
OpenAI-compatible address that switches models on the fly, which a single engine cannot do.

![The setup recommends a model and an engine for this PC, with the basis of the pick and one button that sets both up](docs/images/setup-recommendation.png)

Inference Brain does not run models itself. It is the layer between your apps and the engines:
it installs an engine, starts it, watches it, and sends each request to the model it names.

## What it feels like

**The setup suggests, you press one button.** It reads your graphics card and memory and shows one
top pick, a "Faster" and a "Better answers" alternative, and one suggestion per engine. Each
suggestion says what it is based on: measured on the same hardware, the maintainer's
recommendation, or estimated. The picture above is this step. Which PC gets which kind of pick is in
[what kind of PC gets what](docs/operation.md#what-kind-of-pc-gets-what).

![The setup downloads and checks the model while the engine is already installed](docs/images/setup-progress.png)

**Start shows the running model and the address for your apps.** The address, the model name and
the key are there to copy.

![The Start screen with a running model, its speed, and the address, model name and key that apps use](docs/images/home-running-model.png)

**Models lists what is on this PC and what else would fit.** A bar shows how much of a model sits
on the graphics card and how much in system memory.

![The Models screen with one installed model and a list of further models that suit this PC](docs/images/models.png)

**Engines shows all six engines in one place:** which are installed, which version the app would
install, and a link to each project. Engines are installed one by one and only when you ask; in
this picture two of them are not installed yet. The table [below](#the-six-engines) has the same
overview.

![The Engines screen with six engines, their builds and the version the app would install](docs/images/engines.png)

**A model has its own page.** It shows the memory the model needs on the graphics card and in
system memory, and the context length you can choose.

![A model's page with the context length and the memory it needs](docs/images/model-detail.png)

## Install on Windows (preview)

Windows 10 or 11 on x86-64. The installer is an unsigned preview; it installs for your own account
and asks for no administrator rights.

1. **Download.** The files come from the "Windows build" workflow: on GitHub open Actions, "Windows
   build", a finished run, and download the artifact `inference-brain-windows-x64`. A version tag
   also puts the same files in a draft prerelease under Releases. The zip holds
   `inference-brain-<version>-x86_64-windows-setup.exe` (the installer),
   `inference-brain-<version>-x86_64-windows-portable.zip` (the two programs without an installer)
   and `SHA256SUMS.txt`.
2. **Check.** In PowerShell, in the folder with the files, run
   `Get-FileHash -Algorithm SHA256 .\*.exe, .\*.zip` and compare each hash with `SHA256SUMS.txt`.
3. **Run the installer.** Windows SmartScreen shows "Windows protected your PC", because the file
   is not code-signed: choose "More info", then "Run anyway". Where the WebView2 runtime is missing,
   the installer downloads it. The installer speaks German on a German Windows and English
   otherwise.
4. **Start "Inference Brain"** from the Start menu. The window opens on the setup, and an icon
   appears in the notification area. Closing the window hides it there; "Quit" in the icon's menu
   stops everything.

**What it puts where.** The programs (`inference-brain.exe`, `ib.exe`, the two licence files and
`uninstall.exe`) go to `%LOCALAPPDATA%\Inference Brain\`, with a Start menu entry. Your models,
engines, logs and downloads live apart from them, in `%LOCALAPPDATA%\InferenceBrain`; your settings
(`app.toml`, `ui.toml`) and the catalog the app keeps (`inference-brain.models.toml`) are in
`%LOCALAPPDATA%\inference-brain`. A catalog of
your own, if you write one, goes in `%APPDATA%\inference-brain\catalog.toml`
([paths](docs/configuration.md#user-catalog)). "Start at login" is on until you turn it off in Settings or in the
tray menu.

**Uninstall.** Quit the app from the tray icon first. Then remove "Inference Brain" under Settings,
Apps, Installed apps, or run `uninstall.exe` in the install folder. This removes the programs, the
shortcuts and the "Start at login" entry. Your models, engines, logs, settings and
catalog in `%LOCALAPPDATA%\InferenceBrain`, `%LOCALAPPDATA%\inference-brain` and
`%APPDATA%\inference-brain` stay, as the uninstaller's page says, unless you tick its box "Also
delete models, engines and settings": that deletes those three folders and the window's own web data
(`%LOCALAPPDATA%\io.github.mgeldi.inference-brain`), nothing else. Model files you added from
another folder stay where they are, and so do the keys the app stored in the Windows Credential
Manager (entries named `InferenceBrain/...`; remove them there by hand). The box is off by default,
and a silent uninstall (`uninstall.exe /S`) never deletes them. The portable zip needs no uninstall: turn "Start at login" off, then
delete the folder.

**Known limits.** Every engine except llama.cpp needs a supported NVIDIA card and a current driver;
NInfer targets the RTX 5090. FreeToken starts only models whose kernels it ships prebuilt, unless a
CUDA Toolkit and the C++ build tools are present. An engine install checks the engine, not every
model. Please report problems with the log files in `%LOCALAPPDATA%\InferenceBrain\logs`. How the
installer is built is in [development](docs/development.md#hosted-windows-build); building the app
yourself on Windows is in [building on Windows](docs/development.md#building-on-windows).

**Linux.** The code targets Linux; the Windows-era changes of this version have not been verified
there again yet. The release package is `inference-brain-<version>-x86_64-linux.tar.gz` with a
`SHA256SUMS` file to check it against. Unpack it and run `./install.sh --user`; `./uninstall.sh
--user` takes it off again. The steps and the libraries it needs are in
[install from the release package](docs/operation.md#install-from-the-release-package) and
[the package README](packaging/linux/README.md).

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

## The six engines

| Engine | Good for | On Windows with an NVIDIA card |
| --- | --- | --- |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | GGUF models on any PC: CPU, Vulkan or NVIDIA (CUDA) | Installed, started, answered |
| [Strata](https://github.com/Niko1221/Strata) | Very large models that use system memory beside the graphics card | Installed, started, answered; speed measured (see [Status](#status)) |
| [PolyStrata](https://github.com/simplexai-labs/PolyStrata) | Single-file GGUF models behind Strata's server | Installed, started, answered |
| [NInfer](https://github.com/Neroued/ninfer) | Its own `.ninfer` model format on selected NVIDIA cards | Installed, started, answered |
| [vLLM](https://github.com/vllm-project/vllm) | Many parallel requests on an NVIDIA card | Installed (community port), started, answered |
| [FreeToken](https://github.com/FlashML-org/FreeToken) | Small, frugal models from a local folder | Installed, started, answered |

All six were set up through the app and answered through the endpoint on one Windows 11 PC with an
NVIDIA RTX 5090. AMD cards: llama.cpp uses Vulkan by default, and its ROCm build is offered,
untested (no AMD hardware).

The repository contains no model weights and no engine. Engines are downloaded only when you ask
for it. What each engine needs, and the builds the app installs, are in
[backend installers](docs/backend-installers.md); how the engines differ for a client is in
[adapter differences](docs/configuration.md#adapter-differences).

## Status

The project is pre-1.0.

- **Windows 11 with an NVIDIA card: tested** on one machine (RTX 5090 with 32 GB, driver 621.14,
  about 94 GiB of RAM): all six engines were set up, started and answered natively. The installer is
  an unsigned preview.
- **AMD cards: offered, untested (no AMD hardware).** This covers llama.cpp with Vulkan and its
  opt-in ROCm build.
- **Linux:** the code targets it and a release package and a source install exist. The changes made
  for Windows have not been verified on Linux again yet.

Measured on that machine (RTX 5090 32 GB) with Strata 0.1.57 (cuda13), through the product's
endpoint, warm, as the mean of 15 short prompts at temperature 0.7: Swift 1.5 IQ3_S 117.7 tokens per
second, Swift 1.5 IQ3_XXS 128.7, Unsloth UD-IQ4_XS 106.2. The measurement files are in
[pairs/measured](pairs/measured/), and the method is in
[operation](docs/operation.md#the-engine-the-setup-installs). Other hardware gives other numbers.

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
state can contain private prompts, so keep them out of version control.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or
  <http://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions. See [CONTRIBUTING.md](CONTRIBUTING.md#licence-of-contributions).
