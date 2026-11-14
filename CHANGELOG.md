# Changelog

All notable changes of Inference Brain are listed here, newest first. The project is pre-1.0:
a minor version may change the catalog format, the control API or the command line, and the
release notes say so.

## 0.1.0 (unreleased draft)

The first public version.

### What it does

- One OpenAI-compatible address (`http://127.0.0.1:8081/v1` by default) for every model, guarded by
  a bearer token kept in the operating system's keyring (`ib gateway token` prints it). Naming
  another model in a request switches the running engine.
- Seven engine adapters: llama.cpp, Strata, PolyStrata, NInfer, vLLM, FreeToken and Edge0 (its
  `edge0-infer serve` in front of edge0-strata, for the released Edge0 145B folder). Engines are
  downloaded from their publishers only on request, checked against a pinned SHA-256 and kept in
  the app's own folder.
- A setup that reads the graphics card and memory, recommends a model and an engine for this PC
  with the basis of the pick (measured, maintainer's recommendation or estimated), and installs and
  starts both with one button.
- A desktop app (Tauri) with Start, Models, Engines, Activity, Energy and Settings screens, a tray
  icon and "Start at login"; a daemon and command line `ib`; a terminal dashboard; a local control
  API on a private socket.
- Model downloads from Hugging Face with the licence shown before the download, GPU memory
  preflight, GPU leases, hibernation of an idle model and a context cache.
- Strata runs with its own choice of kernels per card and, for Swift 1.5 IQ3_S, with its draft layers
  (MTP), which the one-button setup fetches (about 5 GB, checked against the digests Strata pins) and
  builds. Measured on one RTX 5090 with 94 GiB of RAM: 201 to 245 tokens/s in long answers at
  temperature 0, against 106 to 131 before. The draft layers are optional: a setup that cannot fetch
  them leaves the model ready without them and says why, a start never fails for an incomplete
  folder, and a model set up earlier gets them through "Make it faster (load MTP · 4.9 GB)" on its
  card or page, which fetches only the draft layers and shows their progress.

### Platforms

- Windows 11 x64 with an NVIDIA card: all six engines were installed, started and answered through
  the endpoint on one PC (RTX 5090, driver 621.14). The NSIS installer is per-user, English and
  German, and not code-signed: SmartScreen warns.
- AMD cards: llama.cpp with Vulkan, and its ROCm build, are offered and untested (no AMD hardware).
- Linux: the original platform, with a source install and a release package script. The changes
  made for Windows in this version have not been re-verified on Linux.

### Known issues

- The installer and the portable zip are not code-signed.
- No Linux package is published; build it with `scripts/package-linux.sh`.
- FreeToken starts only models whose kernels it ships prebuilt unless a CUDA Toolkit and the C++
  build tools are present.
