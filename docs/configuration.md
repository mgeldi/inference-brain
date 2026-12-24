# Configuration

## Catalog and local overlay

| File | Contents | Version control |
| --- | --- | --- |
| `inference-brain.models.toml` | Model keys, metadata, backend kinds, contexts, presets, launch arguments | Portable examples may be committed |
| `inference-brain.local.toml` | Model/cache directories, paths for declared backend runtimes and host settings (the GPU, the llama.cpp thread counts) | Keep private; ignored by Git |
| `inference-brain/catalog.toml` in the user's configuration directory | A [user catalog](#user-catalog): the user's own rows, presets, runtimes and roles, layered over the catalog | Keep private; outside the checkout |
| `inference-brain.local.toml.example` | A portable starting overlay | Committed |

Effective precedence is environment, then local overlay, then [user
catalog](#user-catalog), then catalog. An overlay changes directories and paths for runtimes already declared in the catalogs and names the
settings of this machine; it does not add models, backends, or launch arguments of its own. The
one exception is a host setting that an adapter turns into the option it stands for (`gpu` becomes
FreeToken's `--gpu`, `threads` and `threads_batch` llama.cpp's `-t` and `-tb`), and only where the
launch carries none.

```bash
cp inference-brain.local.toml.example inference-brain.local.toml
```

Every key of the catalog and the overlay is listed in the
[Catalog reference](#catalog-reference), the keys of `app.toml`, `ui.toml`
and `tui.toml` in
[Tray app and dashboard settings](#tray-app-and-dashboard-settings), and the keys of
a tuning recipe in [Tuning recipes](#tuning-recipes).

Set `[settings].model_dir` and `[backends.<runtime-id>].program` in the copy.
Private cache locations can use `[settings].prompt_cache_dir` and
`prompt_cache_stage_dir`.
Strata and PolyStrata also need `[backends.<runtime-id>].runtime_dir`, separate
from their Python interpreter. The default overlay lives beside the selected catalog.
`INFERENCE_BRAIN_LOCAL_CONFIG` selects another overlay; an explicitly selected
file must exist.

### User catalog

A catalog file in the user's configuration directory layers over the catalog that is selected, so
a person's own models, presets and roles need no edit of the shared file. The file is
`$XDG_CONFIG_HOME/inference-brain/catalog.toml`, else
`~/.config/inference-brain/catalog.toml`, and on Windows
`%APPDATA%\inference-brain\catalog.toml`. A variable that is empty or not an absolute path counts as
unset: the file is never looked for beside the directory the program was started in. It is
optional: without it nothing changes, and a catalog that is itself this file is not layered over
itself.

Like the overlay, and more so, the user catalog is the user's own: it names programs the daemon
runs, and unlike the overlay it may add models, runtimes and launch arguments of its own. Keep it
private, and treat a copy from elsewhere as you would a script.

The desktop app writes this file and only this file. A role is set by replacing the one entry of
that name, or adding one, and the comments, the quoting, the blank lines and the file's own line
endings around it are left exactly as they are; a file that is not there is made private (0600).
The write is one atomic replace, the candidate is loaded and checked first exactly as the daemon
loads it, and the daemon takes the change up on its next catalog reload: no model is stopped for
it. A role the shared catalog states is never moved, rewritten or removed from here — that would be
an edit of the machine's file, so the app refuses and says so. The one exception is the removal of its model.

It has the tables of the catalog and each is optional: a user catalog can be one `[roles]`
table or one row. It follows the same schema rules as the catalog, so a profile needs
`schema = 2` there too, and a model key twice in it is refused as it is in the catalog.

Layering replaces **whole values by key** and never merges fields:

- a `[[models]]` row, a `[presets.<name>]` table, a `[backends.<id>]` table and a
  `[roles.<name>]` table of the user catalog replace the catalog's of the same key, and a
  key the catalog lacks is added;
- a `[runtime_mode_profiles.<name>]` table of the user catalog is added, never replaced: a
  name the shared catalog declares is refused, so a user profile overrides no profile of
  the catalog, and a row of the user catalog may name a profile of the shared one;
- a `[settings]` table replaces the catalog's as a whole, so a setting it leaves out is
  the default, not the catalog's value.

Paths in the file resolve beside the file, and `${config_dir}` in its rows is that
directory. The machine overlay and the environment come after the user catalog, and may
set the paths of a runtime it declares.

The merged catalog is validated as one. A user row that takes another row's alias, or a
user `[settings]` whose `default_model` is not a row, is refused naming the file, and so
is a role that the user catalog broke (its own, or one of the catalog's whose model it
replaced).

Every name a client can send for a model reaches one model:

- a key, an alias and a role name are unique across the catalog;
- none of them may equal the `served_model_id` of a **different** row — a name of those
  kinds that two rows claim is refused naming both of them, because a name read in tiers
  by the public inference port has to reach one model;
- the one exception is an **alias** of a shared id by a row that carries it, which is
  allowed, at most once, and names the family's preferred member (see the row below).

A `served_model_id` is the name that **may** be shared: carried by several rows it is a
family name, not one model's (see the row below). A role named after the model it names
is the same model twice and is allowed.

The file is read whenever the catalog is loaded, and the daemon's reload watches it with the
catalog and the overlay: a user catalog that appears, changes or goes away is reloaded like a
change to either of them. Applying a context-probe recommendation edits the catalog that is
selected, so it is refused, naming the model, when the user catalog defines the same row and
would win.

## Paths

- Absolute paths are used as supplied.
- `~/` uses the current user's home; another user's `~name/` is rejected.
- Catalog model, executable, runtime-checkout, and staging paths resolve beside
  the catalog. Relative overlay paths resolve beside the overlay. Relative
  environment path overrides resolve beside the catalog. Set the native cache
  path through the overlay or its environment override for consistent resolution.
- An explicit program is a path, including a bare name such as `python`; it is
  not searched on `PATH`.
- Model arguments can use `${model_dir}` and `${config_dir}`. Other `${...}`
  text is left unchanged.

Portable `models/` and `runtimes/` paths describe locations, not installations.
Inference Brain does not populate them. Choose your own private overlay instead
of committing local absolute paths.

The desktop setup does install a llama.cpp build into its own data directory, chosen for the PC
([which build](backend-installers.md#which-build-is-installed)). A CUDA build finds the CUDA
libraries it needs (`libcudart`, `libcublas`) through the dynamic linker of the daemon
(`LD_LIBRARY_PATH` or `ld.so.conf`), not through the catalog.

It also installs vLLM and FreeToken, each as an isolated Python environment in
`runtimes/<engine>/<version>/` of that directory. The versions and every package of an
environment come from hash locks that are part of the source tree:

- `python-locks/spec.toml` chooses the versions;
- `scripts/generate-python-locks.py` writes the uv lockfiles
  (`python-locks/<engine>/<platform>/uv.lock`) and the `requirements.txt` files the
  installer gives to `pip install --require-hashes --no-deps`;
- the gate checks them.

The managed install uses these locks and nothing else, so a version that is not locked
cannot be installed from the window; an engine installed some other way is
[adopted](backend-installers.md#adopt-only-adapters).

A `[backends.<id>]` block you wrote yourself (in the catalog, or its `program` set in
the local overlay) counts as an installed engine on the Engines screen, "from your
configuration", with its version read from its files and its program named when it is
gone. The app never changes such a block, its `program`, its files or its version, and
installs nothing over it. What it does on request is take the **entry** out:
*Remove from configuration…* on the Engines screen removes the `[backends.<id>]` block
of the catalog the app edits, never the files
([operation](operation.md#removing-an-engine-the-catalog-configures)).

A block of the *user* catalog, and the `[backends.<id>]` entry of this local overlay,
are yours to edit: a removal that would leave one naming a runtime the catalogs no
longer declare is refused and says which file to change first.

See [Pinned Python recipes](backend-installers.md#pinned-python-recipes) for what the
install runs, where it keeps its log (`logs/jobs/`) and how it words a failure.

## Environment variables

An environment variable wins over the local overlay, which wins over the
[user catalog](#user-catalog) and the catalog. The path variables of the first table follow [Paths](#paths): a
relative value resolves beside the catalog. The other path variables are used
as given, so set them to absolute paths. To switch a variable off, unset it;
programs read an empty value differently, see [Empty values](#empty-values).

### Catalog, overlay and runtimes

| Variable | Effect |
| --- | --- |
| `INFERENCE_BRAIN_LOCAL_CONFIG` | Overlay file to use instead of `inference-brain.local.toml` beside the catalog. The file must exist. |
| `INFERENCE_BRAIN_MODEL_DIR` | Replaces `[settings].model_dir`, the root for model files. |
| `INFERENCE_BRAIN_PROMPT_CACHE_DIR` | Replaces `[settings].prompt_cache_dir`, the native prompt-cache directory. |
| `INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR` | Replaces `[settings].prompt_cache_stage_dir`, the cache staging directory. |
| `INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM` | Executable of the declared runtime `<ID>`. `<ID>` is the runtime ID uppercased, with every non-alphanumeric character replaced by `_`: `llama-cpp` becomes `LLAMA_CPP`. |
| `INFERENCE_BRAIN_BACKEND_<ID>_RUNTIME_DIR` | Runtime checkout of `<ID>`, for runtimes that need one (Strata, PolyStrata). |

### Launcher, control socket and state

| Variable | Read by | Effect |
| --- | --- | --- |
| `INFERENCE_BRAIN_CONFIG` | launcher, `ib` | Catalog to load. Detail below |
| `INFERENCE_BRAIN_CONTROL_BIN` | launcher, desktop app | The `ib` executable. The launcher defaults to `target/release/ib`, then `target/debug/ib` in the checkout, and runs `cargo run` when it finds neither. The desktop app (`inference-brain`, the Tauri shell) defaults to the `ib` next to its own executable, and `ib` for the path to find when there is none. |
| `INFERENCE_BRAIN_DESKTOP_BIN` | tray app (`ib app`) | The desktop window's executable (`inference-brain`), which the tray's "Open Inference Brain" starts. The tray looks in this order: this variable, the `inference-brain` next to the running `ib`, then the directories of `PATH`. A variable that is set is the whole answer: a value that names no file leaves the entry disabled as "not installed" and no other program is tried; an empty value is unset. See [Tray app](operation.md#tray-app). |
| `INFERENCE_BRAIN_SOCKET` | `ib` (every command), launcher, `scripts/install-app.sh` | Control socket. Detail below |
| `INFERENCE_BRAIN_STATE_DIR` | launcher | State directory. Default: `$XDG_STATE_HOME/inference-brain`, else `~/.local/state/inference-brain`. |
| `INFERENCE_BRAIN_CACHE_DIR` | launcher | Cache directory. Default: `$XDG_CACHE_HOME/inference-brain`, else `~/.cache/inference-brain`. |
| `INFERENCE_BRAIN_LOG_DIR` | launcher, `ib daemon`, Strata and PolyStrata adapters | Log directory. The launcher defaults to `logs/` in the state directory; `ib daemon` without `--log-dir` defaults to `$XDG_STATE_HOME/inference-brain/logs`. The daemon passes the directory it uses to the adapters. |
| `INFERENCE_BRAIN_LAST_MODEL_FILE` | launcher, `ib`, tray app (`ib app`), desktop GUI | File that remembers the last model key. Default: `last-model` in the cache directory. The tray app and the desktop GUI read it as the default of the `last_model_file` key of `app.toml`. |
| `INFERENCE_BRAIN_HIBERNATION_FILE` | daemon, hibernation editor | Hibernation preferences file. Default: `hibernation.json` beside [`app.toml`](#apptoml) (`$XDG_CONFIG_HOME/inference-brain/hibernation.json`, default `~/.config/inference-brain/hibernation.json`; Windows `%LOCALAPPDATA%\inference-brain\hibernation.json`). See [hibernation](hibernation.md). |
| `INFERENCE_BRAIN_HOME` | `scripts/install-app.sh` | Checkout whose catalog and overlay the installed tray app uses; the installer writes it into `app.toml` when it creates that file. Default: the checkout that holds the script. |
| `INFERENCE_BRAIN_SYSTEMD_SCOPES` | daemon, tray app (`ib app`), desktop window | `0`, `off`, `false` or `no` (any case) keeps every backend and the daemon the app starts in the control group they start in (a backend records one `info` event saying so; the app's daemon says nothing); anything else, or unset, runs them in transient systemd user scopes on Linux with a user manager. See [Backends in their own systemd scope](operation.md#backends-in-their-own-systemd-scope). |

Detail of the longer `Effect` cells, one per row:

- `INFERENCE_BRAIN_CONFIG`:
  - The launcher's default is `inference-brain.models.toml` beside the launcher script,
    and it reads a relative value from the checkout.
  - `ib` reads it when it has no `--config PATH`, before the current directory's catalog
    and the catalog `app.toml` pins, with a relative value taken from the current
    directory; an empty value is unset.
  - The tray app and the desktop window do not read it, on purpose: they work on the
    catalog of the daemon they start or attach to, which is the `config` of `app.toml`
    (or the catalog a running daemon names), so that an edit in the window lands in the
    catalog the daemon runs; set `config` in [`app.toml`](#apptoml) to move them.
  - See [Which catalog a command reads](operation.md#which-catalog-a-command-reads).
- `INFERENCE_BRAIN_SOCKET`:
  - Default on Linux: `$XDG_RUNTIME_DIR/inference-brain/control.sock` when
    `XDG_RUNTIME_DIR` is an absolute directory (not a link, also when the value ends in
    a slash) that this user owns and that neither the group nor others can write to.
  - Else the same under `/run/user/<uid>` when that directory passes the same test (a
    shell without `XDG_RUNTIME_DIR`, such as ssh without a login session, cron or `su`,
    still meets the daemon of the login session).
  - Else `/tmp/inference-brain-<uid>/control.sock`.
  - On Windows `%ProgramData%\IB-<24 hex characters of a SHA-256 of the account
    SID>\control.sock`, or, when `ProgramData` is unusable,
    `%WINDIR%\Temp\IB-<the same hex>\control.sock`.
  - The launcher computes the same default; `ib print-env` prints the socket in use.
  - The older shared default `/tmp/inference-brain/control.sock` counts as unset (the
    default is used and one notice is logged; see
    [operation](operation.md#runtime-data)).
  - A path you name is used as written, but the directory it lies in must be one you own
    (or root's), not writable by the group or others unless sticky.
  - `scripts/install-app.sh` writes it into `app.toml` only when it is set.
  - The tray app takes its socket from `app.toml` and sets this variable for the
    terminals it opens.

### Behavior switches

| Variable | Read by | Effect |
| --- | --- | --- |
| `INFERENCE_BRAIN_GPU_BACKEND` | GPU observation | `nvidia-smi` skips NVML and reads the GPU through `nvidia-smi`. Without the variable `nvidia-smi` is asked only where NVML is missing or fails. Any other value is ignored. |
| `INFERENCE_BRAIN_TUI_COLORS` | terminal dashboard | `semantic`, `accent` or `mono` (any case) fixes the color mode, ahead of terminal detection, `NO_COLOR` and the dashboard's own settings. Any other value is ignored. |
| `NO_COLOR` | terminal dashboard | Standard variable. When set and not empty the dashboard starts monochrome. A mode chosen in the dashboard settings or by `INFERENCE_BRAIN_TUI_COLORS` overrides it. |
| `TERMINAL` | tray app | Terminal emulator for the windows the tray opens (dashboard, settings editor), started as `$TERMINAL -e ...`. It overrides `terminal` in `app.toml`. |
| `INFERENCE_BRAIN_TIMING` | desktop shell | `1` switches on the shell's timing probes. Detail below |
| `INFERENCE_BRAIN_DESKTOP_SAFE_RENDER` | desktop shell | `1` forces the webview's safe render path whatever the session and the driver say: both of the next two rows are set. Any other value is ignored. The escape hatch for a session the probe reads wrong: a blank window with no way to see why. |
| `WEBKIT_DISABLE_COMPOSITING_MODE` | WebKitGTK, set by the desktop shell | The windowing toolkit's own variable: a value already in the environment is never overwritten, and `WEBKIT_DISABLE_COMPOSITING_MODE=0` asks for the GPU back. Detail below |
| `WEBKIT_DISABLE_DMABUF_RENDERER` | WebKitGTK, set by the desktop shell | The windowing toolkit's own variable. Detail below |

Detail of the longer `Effect` cells, one per row:

- `INFERENCE_BRAIN_TIMING`:
  - `1` switches on the shell's timing probes: the time of every command of the
    window, of every event the shell sends it (with the size of its payload), of each
    part of a turn of the poller, of a page's paint, and the start-up timeline. They
    are said to `desktop.log` as `timing ...` lines when the window is closed and when
    the shell leaves.
  - Any other value, or none, leaves them off, and an off probe costs one atomic load.
  - The variable is read once, at the start of the process. The daemon has no probe.
  - See [Measuring the window](development.md#measuring-the-window).
- `WEBKIT_DISABLE_COMPOSITING_MODE`:
  - `1` composites the page on the CPU, so the window needs less GPU memory than a
    GL-composited one; how much it still takes from the card (the process keeps its graphics
    libraries loaded) is not measured.
  - The shell sets it to `1` at its startup, before any thread exists, whenever the
    proprietary NVIDIA driver is loaded, in any session; another driver is left to the
    toolkit's default. The card of this product
    belongs to the model (30.6 of 32.6 GB on the machine it was measured on, with
    1.1 GB free), and a window that composites on the GPU asks that last gigabyte for
    a few hundred megabytes (a GL client of the desktop held 142 to 299 MiB there) and
    glitched under the pressure.
  - It is a default and not a reading of the free memory at the start, because the
    shell lives in the tray from the start of the session, when the card is idle, and
    WebKit reads the variable once, when its web process starts.
  - The shell logs the decision in one line on standard error (`render: ...`).
- `WEBKIT_DISABLE_DMABUF_RENDERER`:
  - The windowing toolkit's own variable. The shell sets it to `1` at its startup —
    before any thread exists, and refuses to set it once one does — whenever the
    proprietary NVIDIA driver is loaded, in every session type. With that driver the
    window stays blank without it, under XWayland (the spike's finding) and on a
    native Wayland session, where `WEBKIT_DISABLE_COMPOSITING_MODE` made no
    difference.
  - `GDK_BACKEND` and the session do not enter into it. Another driver is left to the
    toolkit's default, which keeps the compositor's fast path. A value already in the
    environment is never overwritten. The shell logs the decision in one line on
    standard error (`render: ...`).
  - The fact it reads is that the driver is loaded, not which GPU draws the screen: a
    hybrid laptop with the NVIDIA module loaded and the integrated GPU on the display
    loses the DMABUF renderer and GPU compositing too, and a `0` in the environment
    (`WEBKIT_DISABLE_DMABUF_RENDERER=0`, `WEBKIT_DISABLE_COMPOSITING_MODE=0`) is the
    way back to the toolkit's defaults.

### Vendor locations the desktop scan reads

The setup wizard asks what the machine **already** holds: an LM Studio install, a
Hugging Face cache, a `llama-server` on `PATH` (`desktop::scan`). The scan reads
and never writes, and the places in the table are the only ones it may look at,
in that order. A value that is empty or relative counts as unset, and a layout
with no home names no vendor folder. Nothing outside a root is read: a symbolic
link whose target leaves the root it was found in is ignored, and a directory is
entered once per scan. No model file is opened: a model is a name that ends in
`.gguf`, counted and sized by the `stat` of that name. What is found is adopted
**in place** (`AdoptRuntime`, `RegisterModel`), so these variables change only
what the wizard offers — never where the product's own files live.

| Variable | Read by | Effect |
| --- | --- | --- |
| `HF_HUB_CACHE` | desktop shell's scan | The Hugging Face hub cache: the folder whose `models--<org>--<repo>` trees hold that library's downloads. |
| `HUGGINGFACE_HUB_CACHE` | desktop shell's scan | The older name of the same folder, used when `HF_HUB_CACHE` is unset. |
| `HF_HOME` | desktop shell's scan | The vendor's own home: the hub cache is `hub` below it, when neither name above is set. |
| `XDG_CACHE_HOME` | desktop shell's scan | The base of the default folders when nothing above is set: `huggingface/hub` and `lm-studio/models` below it. On Windows the scan uses `%USERPROFILE%\.cache`, where this variable has no meaning. |
| `HOME` (Windows: `USERPROFILE`) | desktop shell's scan | The user's home: `.lmstudio/models`, and below `.lmstudio` the folders `server-builds`, `extensions/llama` and `bin`, are built below it, and `.cache` is its default cache directory. |
| `PATH` | desktop shell's scan | The program directories, split by the host's own separator, each read for one file only: `llama-server`, and `llama-server.exe` on Windows. |

These are the variables of other programs, not settings of Inference Brain: the
product's own paths stay the tables above, and no scan reads them.

### Empty values

Unset a variable to switch it off; do not export it empty. Who treats an empty
value as unset differs:

- Treated as unset: `INFERENCE_BRAIN_LOG_DIR` and
  `INFERENCE_BRAIN_HIBERNATION_FILE` (by every program that reads them),
  `TERMINAL`, `NO_COLOR` and `INFERENCE_BRAIN_HOME`, `ib`'s and the launcher's
  reading of `INFERENCE_BRAIN_CONFIG`, `ib`'s reading of
  `INFERENCE_BRAIN_LAST_MODEL_FILE`, and the launcher's own reading of `_CONTROL_BIN`,
  `_SOCKET`, `_STATE_DIR`, `_CACHE_DIR` and `_LAST_MODEL_FILE`.
- Ignored as no valid value: `INFERENCE_BRAIN_GPU_BACKEND`,
  `INFERENCE_BRAIN_TUI_COLORS` and `INFERENCE_BRAIN_SYSTEMD_SCOPES` (an empty value
  does not switch the scopes off).
- Taken as an empty path: the variables of the first table (an empty path
  resolves to the catalog directory), and in `ib` also `INFERENCE_BRAIN_SOCKET`,
  and `INFERENCE_BRAIN_CONTROL_BIN` in the desktop app.

### Command-line options

`ib` takes `--config PATH` before or after the command to choose the catalog.
Without it the catalog is, in this order:

- `INFERENCE_BRAIN_CONFIG`;
- `inference-brain.models.toml` in the current directory when it is there;
- the `config` that [`app.toml`](#apptoml) pins;
- and, for a command that only reads, the catalog the running daemon names
  ([which catalog a command reads](operation.md#which-catalog-a-command-reads)).

A command that writes a catalog or starts something prints the catalog it resolved
before it acts, unless the path came from `--config`. `--verbose`, as the first
argument after any `--config`, prints on stderr which of them was read.

`performance-run` is the exception: it reads no catalog and must be the first
argument, so `ib --config PATH performance-run` is refused.

Only `ib daemon` takes `--socket PATH`, `--last-model-file PATH`, `--log-dir PATH`
and `--release-stderr` (the app that starts it passes the last: see
[operation](operation.md)). Control commands such as `status`, `switch` and `stop`
have no `--socket` option: they connect to `INFERENCE_BRAIN_SOCKET`, or to the
default path when it is unset. To control a daemon started with `--socket`, export
the same path.

## Models and presets

A model row selects its adapter with `backend_kind` (`llama-cpp`, `vllm`,
`ninfer`, `freetoken`, `strata`, `polystrata`, `edge0`, or `basalt`) and its declared runtime with
`backend_runtime`. The runtime ID names a `[backends.<id>]` entry; its `kind`
must match the model's `backend_kind`.

When `backend_kind` is present, `backend` is only a display label. When it is
absent, the adapter is inferred from that label: a label containing `vllm` (any
case) selects vLLM and every other label selects llama.cpp. The other adapters
therefore need `backend_kind`. Set `backend_kind` and `backend_runtime` on every
row, as the starter catalog does; without `backend_runtime` the adapter's
default runtime ID applies.

`file` is relative to `model_dir`; vLLM can instead use `model_ref`. Use exact
model keys in scripts. Aliases and artifact shortcuts are accepted when they
resolve unambiguously. `runtime_mode_profile` names the argument tables `ib mode`
applies on a llama.cpp row: a built-in profile (`qwen`, `qwen38` or `qwen40b`), or the name of a
profile the catalog declares as data
([`[runtime_mode_profiles.<name>]`](#runtime_mode_profilesname)).
FreeToken 0.2.5 accepts an HF or FTW folder and GGUF weights for architectures in its
registry, including Gemma 4, Flint, Ripple and DeepSeek V4.1. The catalog names the first
shard of a split GGUF. FreeToken reads the remaining shards beside it. A converted FTW
folder that contains `source_metadata.gguf` is passed as a folder.


Presets are named arrays of backend arguments. A preset appropriate for
llama.cpp may be invalid for another adapter, and vLLM ignores a preset's
arguments except a context option (see [Adapter
differences](#adapter-differences)). Keep backend-specific arguments on the
appropriate model row or in a compatible preset. `/switch` accepts
`model`, `preset`, and `port`; launch flags belong in the catalog.

Examples for the optional adapters live in [examples/](../examples/README.md).
They are templates, not promises that an arbitrary artifact will work.

### Strata models

A prepared Inkling 2 Mini row includes `--inkling`. Its native engine receives the model file
with `--native` and the row's context in tokens. A managed add installs the dedicated
engine and tokenizer. GGUF rows also carry their extracted tokenizer in
`--inkling-tokenizer <folder>`. These rows serve text with drafting off.
[Inkling and Groot model files](backend-installers.md#inkling-and-groot-model-files).

A Qwen Strata row names its split GGUF in `file` and states the pack directory (`--pack`) and,
optionally, the MTP directory (`--mtp`) in `args`; without `--mtp` the adapter leaves out
`--spec-min-p` as well, as upstream does. An absolute `--mtp` folder that does not hold all
four files (`dense.txt`, `dense.bin`, `experts.bin`, `draft_vocab.bin`, none empty) never fails
a start: the launch leaves `--mtp` and `--spec-min-p` out and the model runs without the draft
layers, which makes it slower.

It says so:

- one `draft_layers_unavailable` warning in the event log (`ib events`, `GET /events`),
  naming the model, the folder and the file that is missing or empty;

- said once per daemon run for each model, folder and problem (a model that sleeps and wakes
  does not repeat it), and the same sentence as a `note:` line of `ib doctor` for each launch
  it validates.

Only the row's own `--mtp` is read for this. The pack holds `index.txt`, `dense.bin` and either
`native_experts.txt` or `experts.bin`.

For a split GGUF with its PLE table (`per_layer_token_embd.weight`) in a later shard, such as
the original Flash-Next Q2_0 or Unsloth's UD-IQ4_XS, the launch reads the shards' tensor names
and passes that shard itself. A split none of whose shards holds the table is refused.

`--ple-shard` names the shard by hand and wins over the lookup; the coder profile leaves the
choice to the engine. For a ready-made pack with separate table and embedding files, use
`--ple-file` and `--embd-file` together.

A row with vision needs `mmproj` and states `--image-max-tokens` and `--vram-reserve-mib`; the
window's "Understand images" switch writes `mmproj`, `--vision` and those two options (and
takes only `--vision` out to switch images off), see [Images on a model
row](operation.md#images-on-a-model-row).

The runtime entry needs `program` (the Python interpreter) and `runtime_dir` (the Strata
checkout). A Strata that Inference Brain installed on Linux ([Strata on
Linux](backend-installers.md#strata-on-linux-with-an-nvidia-card)) is registered that way by
the install itself: `runtime_dir` is its folder (`runtimes/strata/0.1.93-cuda13` below the data
folder) and `program` is `python/bin/python3` below it, the interpreter of the runtime's own
Python; the engine is `engine/strata` from the Strata v0.2.41 feed.

A Qwen row names its prepared pack and, when using MTP, the draft-layer folder. A shipped pair
prepares these from its model files. The base managed recipe installs the Qwen engine.
Selecting a supported Inkling 2 Mini model adds its own component. Upstream Hy4 also needs a
separate engine and a matching Engram file.

For a supported custom two-shard Qwen4 GGUF, registration writes `--qwen4-gguf <prepared-directory>`. The engine uses the converted trunk and tokenizer in that directory and reads the PLE tensor from the original second shard. A native `.strata` Qwen4 row can name its lookup table with `--ple-file`. Local registration recognizes a renamed Compact, Balanced or Ultra pack from its length and header. A file with a released name is verified against the publisher's SHA-256; an edited pack has no such digest and is accepted on its length and header.

A Muse 1.5 Glimmer row on Strata carries `--glimmer-tokenizer <folder>`, which registration writes. It selects the separate Muse engine; the row may state `--temperature`, `--top-p`, `--top-k`, `--default-max-tokens`, `--reasoning-effort`, `--slots`, `--vision`, `--image-max-tokens` and `--vram-reserve-mib`, and any other engine option is refused.

A model that the installed Strata set up itself carries `--strata-setup <file>`, which registration writes: the start configuration Strata's own `setup.py` made for it. The row's context, sampling and name apply over that configuration; every engine option comes from Strata's setup.

Only the options below are accepted in `args`, in a preset, or in a launch
request, and each value is judged by the rule shown. Any other option is
refused, and so is a flag written as `--flag=value`. The options the adapter
sets itself (`--model`, `--tokenizer`, `--max-context`, `--host`, `--port`,
`--slot-save-path`, `--expert-profile` and the other runtime paths) come from
the row and are refused in every source.

| Option | Value |
| --- | --- |
| `--pack`, `--mtp`, `--ple-file`, `--embd-file`, `--ple-shard` | a path |
| `--expert-profile-kind` | `standard` or `coder` |
| `--expert-cache`, `--prefill` | `auto`, or a whole number of at least 1 |
| `--ple-io` | `direct`, `mmap` or `ram` |
| `--spec` | a whole number; the engine drafts from 2 on |
| `--spec-min-p` | 0 to 1 |
| `--kv` | `int8` (the engine's `fp16` is refused here, as every other word is; the estimate sizes `int8` as the engine lays it out, 64 codes and a half-float scale in 66 bytes, and `fp16` at 2, and a row that states no `--kv` caches at f16) |
| `--kv-resident` | 1 to `context` |
| `--rope-scaling` | `none`, `linear` or `yarn` |
| `--rope-scale` | at least 1 |
| `--yarn-orig-ctx` | a whole number of at least 1 |
| `--vram-reserve-mib` | a whole number |
| `--image-max-tokens` | 1 to 1024 |
| `--temperature` | 0 to 2 |
| `--top-p` | above 0, at most 1 |
| `--top-k` | 1 to 64 |
| `--reasoning-effort` | `none`, `low`, `medium`, `high` or `xhigh` |
| `--default-max-tokens` | 1 to below `context` |
| `--session-min-free-mib` | a whole number of MiB |
| `--batch`, `--slots` | 0 to 8, see below |
| `--vision`, `--mmap-experts`, `--resident-experts` | none: flags |

`--ple-io` is where the engine reads the per-layer token-embedding table (tens of GiB). Strata
(0.1.57, and 0.1.59 by its own strings) takes `ram` by itself on a PC with RAM to spare when a row names none, and locks the whole
table there: an own Q2_0 row took the engine to 61.9 GB against the 34 GB its card promised. Every
Strata launch therefore carries `STRATA_PLE_AUTO_RAM=0` (the engine's switch that keeps the direct
reads from the SSD, upstream's own choice on Windows), unless the row's `env` sets it; a row that
states `--ple-io ram` keeps it, and the model list then counts the table in system memory.

`--vram-reserve-mib` is the device memory the engine leaves free. The setup writes the larger
of 2717 MiB and a twelfth of the card (2717 MiB on a 32607 MiB card, and on every smaller card)
for the desktop and the browser. What they need does not shrink with the card, and a twelfth of
a 24 GB card is 2047 MiB, the value that flickered on the 32 GB card.

A row that states none (a row of an older build, a hand-written row, an own file added while
the card was unknown) launches with 2717 MiB all the same: the adapter adds it, and the fit
counts it. The engine spends about 600 MiB of its reserve once it has sized its cache, and a
sixteenth (2037 MiB) left only 1.4 to 1.75 GiB free, too little for a desktop with a browser
and chat apps open.

Every Basalt launch leaves the same 2717 MiB unless its row states a reserve:
`vram-reserve-mib` is what the engine leaves for itself (700 MiB by default), and the desktop
and the browser are not the engine.

Every Edge0 launch leaves 4096 MiB unless its row states a reserve: at 2717 its engine still
filled the card to 97.1 % while it answered (31.7 of 31.8 GiB, RTX 5090, 2026-11-14), and 4096
cost no measured speed. On Linux (2026-11-16) the engine's own defaults, with no reserve,
failed on every answer with "verify: instantiate: out of memory" and reserves of 3000, 2048 and
1500 MiB were no faster than 4096 ([record](development/linux-acceptance.md#edge0-on-linux)).

The floor of the notice below stays the larger of 1024 MiB and a sixteenth. A row that states
less still launches: the model screen judges it by the free memory the card has, and a row that
fits carries a notice with both figures (`fit.reserve_short`, see the [control
API](control-api.md)). Nothing is refused or raised.

`--batch N` (or `--slots N`, the same option; the last one stated counts) is how many requests
the engine decodes together. Each of them gets the full `context`, so the KV memory grows with
`N`. 0 and 1 both mean one request at a time; the adapter passes the engine `--batch` from 2 on
and never the server's own `--parallel`, which the server refuses next to an explicit batch. A
count above 8 is refused, where the engine would lower it and say so.

The engine turns MTP drafting off in batch slots, and the server cannot save one slot's state
while several run, so a launch that states more than one slot has no slot-save prompt cache
(Inference Brain neither saves nor restores one, and does not stage one) and is not snapshotted
when it is switched away (see [hibernation](hibernation.md)). A count of 0 or 1, or none, is a
single slot for both. `parallel_slots` follows the count (see [Model rows and parallel
slots](control-api.md#model-rows-and-parallel-slots)).

The embedded adapter script changed with this option, so the prompt-cache
fingerprint and the speed-history profile of every Strata row changed once: a
conversation saved, and a speed history taken, before the change are not matched
to the launches after it.

### PolyStrata models

A PolyStrata row names its single-file GGUF in `file` (a split GGUF needs every shard) and sets
`--tokenizer` to the directory holding `vocab.json`, `merges.txt`, `token_type.json` and
`chat_template.jinja`: the folder the runtime's `tools/strata_tokenizer.py --gguf <model> --out
<folder>` writes out of the GGUF, which is `<folder>/tokenizer`. The tokenizer folder of a hub
repository has no `token_type.json`, and the engine does not start with it.

A PolyStrata GGUF added through the product (`RegisterModel`: "Add model" with a file) whose
arguments name no `--tokenizer` gets one: the product runs that tool with the runtime's Python
with `--out <models>/<key>.prepared`, which writes `<models>/<key>.prepared/tokenizer`, and
writes the argument into the row, so nobody has to run it by hand.

`--expert-profile-seed` is optional; a relative seed resolves inside the runtime checkout and
only seeds the first start. The adapter keeps its learned expert counts in a private copy under
`prompt_cache_dir/expert-profiles` and never edits the checkout's file.

The runtime entry needs `program` (the Python interpreter) and `runtime_dir` (the PolyStrata
runtime root). In 0.2.20-poly.17 the server, tokenizer tool and bundled seeds live under
`terminal/` inside that root. The engine executable stays in `engine-poly/`.

Only a fixed set of engine options is accepted in `args`, in a preset, or in a launch request:

- `--tokenizer`, `--expert-profile-seed`, `--draft-model`, `--threads`, `--prompt-batch`,
  `--vram-reserve-mib`, `--stage-mib`, `--stage-ahead`, `--cpu-share`, `--expert-swaps` (at
  most 64, the engine's own limit);

- `--window`, `--lookup`, `--prompt-cache`, `--prompt-cache-every`, the
  `--conversation-cache-*` options, `--temperature`, `--top-p`, `--top-k`, `--min-p`,
  `--reasoning-effort`, `--default-max-tokens`, `--batch` (or its twin `--slots`);

- the flags `--no-draft`, `--any-node`, and `--no-graphs`.

`--skip-weight` and `--tail-skip` are refused because they leave experts out and change
answers. The model and server options (`--model`, `--max-context`, `--port`, ...) come from the
row.

Options the engine has but the list leaves out are refused too, so a row runs with the engine's
own default for them. Two of those defaults changed with 0.1.45-poly.8 (the pinned Windows
engine is 0.2.20-poly.17):

- `--threads` left out now takes 70 % of the processors, where it took all of them
  (`--threads N` sets the count);

- `--ram-experts-mib` left out keeps every expert outside VRAM in RAM only while they fit
  in the free RAM with 4 GiB to spare, and otherwise holds the most used ones in a budget of
  the free RAM less 4 GiB and reads the rest from the SSD.

The opt-in options of poly.8 and poly.9 (`--lock-experts`, `--kv`, `--vram-pool`,
`--batch-mtp`, `--ram-experts-mib`) are not in the list.

`--batch N` is how many requests the engine decodes together, from 0 to 8 (0 is one at a time).
Each of them gets the whole `context`, so the KV memory grows with `N`, and answers can differ
from a single run unless `--expert-swaps 0`, `--cpu-share 0` and `--window 1` are set: a
parallel profile trades determinism for throughput. The adapter forwards the option as written.

The engine reads `--batch N` as two arguments and refuses an option it does not know (it prints
its usage and exits), but the server of the PolyStrata revision this adapter was written
against splits an argument written as `--batch=N` into `--batch` and `N` before the engine sees
it, so both spellings reach the engine as `--batch N`. A server without that step would hand
the engine `--batch=N` and the engine would refuse it.

`--batch N` is the spelling that does not depend on the server. `parallel_slots`, `slot_context`
and `slot_policy` follow the count (see [Model rows and parallel
slots](control-api.md#model-rows-and-parallel-slots)). The adapter keeps no conversation
snapshots for hibernation; a switch reloads and prefills.

### Edge0 models

An Edge0 row runs `edge0-infer serve` (the runtime's `program` is `edge0-infer`, or
`edge0-infer.exe` on Windows), which starts Edge0's own engine `edge0-strata` on a loopback
port of its own and forwards the OpenAI and Anthropic requests to it.

`file` names the released model folder as provided, the one that holds `model.json` (for
example `Edge0-145B-q3k`). The files every configuration needs are checked before a start
(`model.json`, `experts.bin`, `labels.bin`, `dense.bin`, `index.txt`, `native_experts.txt`,
`model-skeleton.gguf`, `ple-fp8.gguf`, `profile.bin`, the `mtp/` draft layer and the
`tokenizer/` folder). And then the engine's own `edge0-infer inspect --model <folder> --json`,
with the row's `--model-option` words, says whether the folder is complete for them (the D/U
file of `du=q8` or `du=q4`, the `scales/` of a Q3_K folder).

A report that names a missing file refuses the start with `member_missing` before the running
model is stopped. A check that cannot run lets the start go on.

The adapter writes `--model`, `--alias` (the row's served id, `edge0_145b` in the examples),
`--host 127.0.0.1`, `--port` (the port Inference Brain assigns, never the engine's default
8000) and `--context` (the row's context, which `serve` passes on as the engine's
`--max-context`), and `--device cuda:<n>` from the host's `gpu` when no source names
`--device`. These, `--api-key-file` and `--prefill-device` are refused in `args`, a preset and
a request. Everything else is written as `edge0-infer` spells it and passed on in order.

Before the row's arguments the adapter writes the settings that keep a full card steady, each
only when no source states it (the row wins): `--model-option du=q8`, `--model-option
ple-io=direct` and `--strata-arg --vram-reserve-mib --strata-arg 4096`. In 0.1.0 only the
released model's row stated them, so a row of an own folder ran without them.

The typed profile of an Edge0 row has two knobs, and the window's model page offers both.

- `context_per_slot` is the row's context, which the adapter writes as `--context` (the
  option stays refused in every source). The Memory slider moves it up to the length the
  header of the folder's `model-skeleton.gguf` states (262,144 tokens for Edge0 145B),
  `serve` takes any positive whole number of at most nine digits, and a running model
  restarts for a new figure.

- `reasoning.mode` is the level of thinking for the requests that name none (an app asks for
  its own in each request, and that wins): `off`, `low`, `medium` or `high`, where the page's
  highest level, `xhigh`, is written as the engine's `high`; `on` and `auto` name no level
  and are refused.
  - `serve` rejects its own `--thinking` for a delegated model ("is not available for a
    delegated model"), so the level goes where the engine reads it, as one more word of its
    command line: `--strata-arg --reasoning-effort --strata-arg low`, which edge0-strata's
    server takes out of its arguments into the `reasoning_effort` of its configuration
    (`lift_reasoning_effort_arg` of `serve/server.py`).

A row that states the level in `args` in that form holds the control, as a raw
`--reasoning-effort` holds Strata's, and an edit moves it into the profile.

An Edge0 row reads images when its `args` state the engine's own word behind the wrapper,
`--strata-arg --vision` or inline `--strata-arg=--vision` (a bare `--vision` is `serve`'s,
which has none, and states nothing), and the row's `mmproj` names the reader file
(`Edge0-145B-q3k/mmproj-BF16.gguf`, in the model folder: the file the one-button pair and the
Hugging Face folder carry). A row that states the word without `mmproj` is refused when the
command is built. `edge0-infer serve` takes no word for pictures: its engine reads one only
when the engine's launch template (`edge0-strata/edge0/models/edge0-145b.json` and
`edge0-120b.json` of the runtime) holds a `vision` object, so the launcher writes it right
before the start.

For a launch that states images each template that exists gets `"vision": {"exe":
<runtime>/edge0-strata/build/strata-vision, "mmproj": <the row's file>, "model": <model
folder>/model-skeleton.gguf, "gpu": false, "max_tokens": 1024}` with absolute paths
(`strata-vision.exe` on Windows), and a launch that states none gets no `vision` key.

The managed Edge0 install uses Strata's CPU reader (0.1.84 on Linux and Windows). The reader
runs on the processor, so enabling images adds no GPU memory to the placement estimate. The
previous 0.1.59 reader held about 1 GB of system memory while the model ran.

The command also carries `--max-body-bytes 268435456` (the engine's own limit; `serve` stops a
body at 16 MiB otherwise) unless a source states that option. The other keys of a template stay
as they are, in their order, and a template that is as wanted is not written.

The write happens only for an install the product made (its program sits below the product's
`runtimes` folder) and a launch that states no `--strata-dir`. An adopted install is the
person's own, and images there work for a person who put the `vision` object into their own
template (a start that states images on such an install says in one line on standard error that
it left the template alone, and why). A start that states images is refused before the running
model stops when the reader program or the `mmproj` file is not there, and the words name the
fix (an install made before this release has no reader program: "Reinstall the tested version"
of the Engines page brings it, or switch images off).

The same check, for an install the product made, reads and parses the templates the start will
edit, so a template that cannot be read or parsed refuses the start there too and not after the
running model has stopped. A template that is not there is skipped. `/models` states `vision:
true` for a launch that states images and `false` for one that does not. A raw `--mmproj` in
`args` is refused (the key is the row's way).

The model page's switch writes and takes out the pair and the key, and the gateway turns a
picture sent to a row that does not state images away in its own words.

- `--model-option du=q8` or `du=q4`: the D/U projection file (Q8 is upstream's default on Linux and
  Windows);
- `--model-option ple-io=direct` or `ple-io=ram`: the FP8 per-layer embedding table (about 51 GB)
  read from the disk as needed, or loaded into system memory;
- `--strata-arg <word>`, once per word of the engine's own command line, for its tuning:
  `--strata-arg --vram-reserve-mib --strata-arg 2048`, `--strata-arg --pool-workers --strata-arg
  12`. Options the engine's launch template sets (`--kv`, `--pack`, `--spec`, `--mtp`,
  `--expert-cache`, `--prefill`) and `--max-context` are refused by `serve` before it starts
  anything;
- `--strata-ready-timeout <seconds>` (default 1800), `--strata-dir` and `--strata-python`, which
  the release layout does not need: `serve` finds `edge0-strata/` beside an ancestor of its own
  program. A launch that states `--strata-dir` has an engine directory of its own, and the launcher
  leaves its launch template alone;
- `--max-body-bytes <bytes>`: the largest request body `serve` takes (16 MiB by default); a launch that
  reads images carries `268435456` unless a source states it.

edge0-strata is Strata 0.1.55 underneath, so an Edge0 row is judged by the Pack rule over the
folder's files (`launcher/fit/folder.rs`):

- the skeleton, `dense.bin`, the D/U file `du=` picks and the MTP head on the card;

- the routed experts in the template's `--expert-cache auto` and in the engine's resident
  arena (all of `experts.bin` in RAM, about 37 GiB);

- the FP8 table read from the disk (`ple-io=direct`) or locked in RAM (`ple-io=ram`, about 48
  GiB more);

- the int8 KV of the context;

- the reserve, read out of `--strata-arg --vram-reserve-mib`.

Measured on an RTX 5090 with 94 GiB of RAM (start profile, context 65,536): 29 GB of the card,
about 45 GB of RAM. On Linux (RTX 5090 with 92 GiB of RAM, Edge0 0.2.0 built from source, the
same arguments, context 131,072, 2026-11-16) the card held 29,007 MiB and the process tree
45,470 MiB, and the row decoded 138 tokens per second
([record](development/linux-acceptance.md#edge0-on-linux)).

The one-button pair asks 50 GiB of system memory and 66 GiB of card and system memory together
(upstream's 16 + 20 GiB do not hold the arena), and a folder already whole in the models folder
is taken as it is, not downloaded again.

The request figures are edge0-strata's `/metrics`, which `serve` passes through; `/unload` is
not passed through, so a stop is the signal to `serve`, which stops its engine (and the process
group, or the Job on Windows, owns both). An example catalog is
[examples/edge0.models.toml](../examples/edge0.models.toml).

### Basalt models

A Basalt row names a `.basalt` file under `model_dir`. The managed runtime pins Basalt 0.11.0
and starts `bin/basalt serve` (`bin\basalt.exe` on Windows). The reader accepts format v2,
the format used by the 0.4.1 Flash-Next and 27B packs. A v2 pack contains its tokenizer,
chat template and weights, plus any drafter and vision projector the pack was built with.
The server reads them from the file. Upstream provides an offline converter for v1 packs.
[Basalt 0.11.0 file format](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/model-file.md)

The measured pairs use Qwen3.8 packs. The release also reads DeepSeek-V4.1-Flash, Hy4-flash,
Inkling 2 Mini, Gemma 4, ERNIE-5.5-Flash Preview, Qwen3.6-35B-A3B, Qwen4-35B-A3B, Mistral 5 Nano Preview and GLM-5.3-Flash. The three Gemma IT packs (12B, 26B A4B and
31B), ERNIE, Qwen4 and Mistral 5 Nano have ready-to-use rows in [the Basalt example](../examples/basalt.models.toml).
The 26B A4B and 31B contain a vision tower. The 12B and ERNIE packs are text-only.
[Supported Basalt models](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/index.md)

The Qwen4-35B-A3B pack (`jesdga/Qwen4-35B-A3B-Basalt`, file `Qwen4-35B-A3B-NVFP4.basalt`) needs
Basalt 0.7.1 or later: the loader of that architecture came after 0.6.2. The pack holds the vision
tower, the MTP drafter and the DFlash 2 drafter inside, so a row names no reader file and
`--vision dynamic` is what turns images on. Upstream states 1,048,576 tokens as the model's own
length and a 32 GB card as the class on which every expert is resident.
[Qwen4 guide](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/qwen4-35b-a3b.md)

The Mistral 5 Nano Preview pack (`jesdga/Mistral-5-Nano-Basalt`, file
`Mistral-5-Nano-Preview-MXFP4.basalt`) needs Basalt 0.9.0 or later: the loader of the NemoChonk
architecture arrived there. It is the makers' 95B-A7B MXFP4 model with its tokenizer, chat
protocol, MTP drafter and picture reader in one 55.15 GiB file, under the Mistral 5 Ecosystem
Open-Weight License. A row names no reader file; `--vision dynamic` turns images on and `--kv`
takes `fp8` (default) or `int8`. Upstream sizes the load for one 32 GB Blackwell card, which holds
the projections, the caches and about 270 of 512 experts a layer, with the rest in page-locked
system RAM: plan RAM of about the size of the file. The model's own context is 1,048,576 tokens,
which `--max-context` reaches up to; `--spec 4` runs the MTP drafter by default.
[Mistral 5 guide](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/mistral5.md)

The official Inkling 2 Mini MX8 pack runs on Basalt 0.5.6 and later. The Uncensored MX8 pack
by ykarout includes a DFlash2 drafter and requires 0.6.0 or later. The latter file declares
1,048,576 positions. Basalt's Inkling guide gives a default of 8,192 and describes how KV memory
grows as the prompt fills. The configured window and the prompt that fits on a particular GPU
are separate limits. [Inkling guide](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/inkling2.md#memory)
and [Uncensored pack](https://huggingface.co/ykarout/Inkling-2-Mini-Uncensored-Basalt).

Basalt 0.6 and later use `--max-context` as the per-request limit, including with several
slots. The default `--kv-pool` shares KV memory on supported models, including Qwen4 35B
A3B on 0.7.3 and later. A lone request can reach the limit when the load fits in memory. Running
requests draw from the same pool as they grow. `--no-kv-pool` allocates a full context for
each slot and requires at least two slots. Basalt 0.8 spells the flag with a value:
`--kv-pool on` shares the pool, `--kv-pool full` is the fixed full-context mode, and a token
count holds that floor from the start. The adapter translates `--slot-full-context` and
`--no-kv-pool` to that fixed allocation on a pooled release, uses the shared pool when the
count is explicitly set to one, and keeps an explicit token floor. Older servers keep their
boolean spellings and split-context behavior. An older multi-GPU row that
states `--gpu auto` needs an explicit device or a card list and the model’s supported
`--gpu-mode`. The adapter reports the ambiguous setting before launch.

The adapter writes, in this order: `serve`, the pack file as the argument after it, `--alias` with
the row's served id, `--host 127.0.0.1`, `--port` with the port the launcher assigned, and
`--max-context` with the row's `context`. Then three defaults, each written only when none of the
row, the preset and the request carries the option:

- `--python` with the interpreter of the install (`python/bin/python3` beside `bin/`,
  `python/python.exe` on Windows). The server looks for a `.venv` at the top of its own tree and
  takes `--python <path>` for any other; this install keeps its Python under `python/`, so the
  launch names it. A row that wants another interpreter states `--python` itself and wins, because
  the row's arguments come later on the line;
- `--gpu <index>`, the card `[host] gpu` names, as `nvidia-smi` numbers it;
- `--vram-reserve-mib 2717`, the floor every Strata and llama.cpp launch leaves.

On Linux the launch also carries `LD_LIBRARY_PATH`: the install's `cuda/` folder (beside
`bin/`, where the install puts `libcudart.so.13`, `libcublas.so.13` and `libcublasLt.so.13`),
then whatever the row's `env` states for the variable.

`bin/basalt` asks for those libraries by a `RUNPATH` into `/usr/local/cuda-13.0`, which the
loader searches only after `LD_LIBRARY_PATH`, so the install's own folder answers first and the
PC needs no CUDA 13 of its own. A row whose `LD_LIBRARY_PATH` is a `@credential:` reference is
left as it is and the folder is not added. The daemon's own value of the variable is not
carried into the engine's. Windows gets no such variable: the DLLs sit beside `bin/basalt.exe`,
where Windows finds them first.

The row's arguments, preset arguments and request arguments follow in that order. The
adapter owns `--model`, `--host`, `--port`, `--alias` and `--max-context`. It also reserves
`--api-key` and `--api-key-file` because the local backend client sends no authentication
key. All three sources reject those options and the llama.cpp spellings (`-m`, `-c`,
`--ctx-size`, `-ngl`, `--n-gpu-layers`, `-np`, `--slot-save-path`, `--mmproj`,
`--no-context-shift`), which `serve` would refuse with less to say. The adapter recognizes both
Basalt slot count spellings and writes the one supported by the installed parser: `--parallel`
on older releases and `--max-running` on 0.7.3 and later.

The name the row serves matters: the server answers a request that names any other model with a 404
whose `code` is `model_not_found`, so the launch always carries `--alias` and a row never serves
under the file's name.

The typed profile of a Basalt row has ten knobs, and the window's model page offers what it
can:

- the memory (`--max-context`, the row's `context`);

- the requests at once (`--max-running` on current releases, up to the model’s own limit, at most 64);

- the precision of the cache (`--kv`: `fp16`, `int8`, `q4_0`, `k8v4` or `fp8`);

- the cells of it kept on the card (`--kv-resident`);

- the cards (`--gpu`: `0`, `0,1` or `all`; multiple GPUs require `--gpu-mode
  peer|split|tensor` as supported by the model);

- the expert cache (`--expert-cache`: `auto` or a count);

- the reserve (`--vram-reserve-mib`, at least 128 on Linux);

- the file mapping instead of the RAM copy (`--mmap-experts`);

- the level of the thinking (`--reasoning-effort`: `none`, `low`, `medium`, `high`, `xhigh`,
  `max`; the page's **off** is the engine's `none`);

- pictures (`--vision`).

Two constraints come from the engine's own words: `--kv k8v4` is not with `--kv-resident`
(R-03), and `--kv-resident` is at most the context (R-15).

A Basalt row reads images when its `args` state `--vision` with a word that is not `off`: the
window's "Understand images" switch writes `--vision dynamic`, and a row may name a card
(`--vision 1`) or the processor (`--vision cpu`) instead. No projector file is named and no reader
program is started: the encoder reads the projector in place from the pack's own `vision/mmproj`
section, and it stands on no card until a picture arrives. Nothing is added to the request body for
a launch that reads images: the server already takes bodies up to 256 MiB (`--max-payload-mib`
raises it), which is what a llama.cpp or Edge0 launch is given.

Memory is judged as Strata's is, over the parts a row states (`launcher/fit/pack.rs`): the
expert cache `--expert-cache auto` sizes, the KV cells `--kv-resident` keeps on the card, and
the reserve. What the card does not hold of the experts goes to system RAM and falls back to a
file mapping when the RAM is short, so nothing is refused for the RAM a row asks for.

The editor reads the native context length from a v2 pack's metadata. A hardware-fit verdict
also needs the memory sizes of the individual components. Where those are unknown, the model
screen reports an unknown fit.

What the file cannot be asked about is judged where the engine is installed instead: the recipe
refuses a PC whose cards hold no NVIDIA card of compute capability 12.0 paired with an
R580-or-newer driver. The managed Windows and Linux archives also require Blackwell for a peer
GPU ([installing a backend](backend-installers.md)).

Earlier measurements on 2026-11-18 used two packs on one RTX 5090
(32 GB, 1.5 GiB of it used by the desktop) with 91 GiB of RAM, Basalt 0.4.1. The 27B pack
(`--kv int8`, `--vision dynamic`) did not start at its full length, and the engine's refusal names two
figures that say it would fit, so no memory formula is stated here; what was measured is:

| `--max-context` | `--parallel` | `--vram-reserve-mib` | Result |
| ---: | ---: | ---: | --- |
| 262144 | 4 | 2717 | refused (status 1): 4 sessions of 65536 cells "need 11931 MiB, 13677 MiB are free" |
| 262144 | 2 | 2717 | refused: 2 sessions of 131072 cells "need 11182 MiB, 13679 MiB are free" |
| 262144 | 2 | 2048 | refused, the same line |
| 262144 | 2 | 2048, `--vision off` | refused, the same line |
| 196608 | 2 | 2048 | ready in 5.3 s, 25.0 GiB of the card held |

The current 27B example for this class of desktop uses one slot, `context = 262144`,
`--kv int8 --kv-resident 98304` and `--vram-reserve-mib 2048`. This keeps the first
98,304 KV positions on the GPU and allows later positions to use system RAM. See the
[Basalt 0.5.5 long-context measurements](backend-installers.md#linux-qualification-of-strata-0219-and-basalt-055)
for the effect on output speed. If the engine refuses a start, its reason appears in the
[model status](operation.md#lifecycle-and-readiness). The Flash-Next default
`Qwen3.8-FN-NVFP4-DQ6_K` (`--kv int8`) starts and serves at `--max-context 1048576` with the engine's own rope
words `--rope-scaling yarn --rope-scale 4`, its cache then reaching 15.4 GiB of the card, and it
starts at `--max-context 262144` with `--parallel 2 --slot-full-context`, the cache then reaching
7.8 GiB. A row can supply its own RoPE arguments. The editor's upper limit of 1,048,576 tokens is
per request. For split slots the aggregate passed to `basalt serve --max-context` can be larger.

Readiness is `/health`, which answers while the pack is still being read: a load reports
`{"status":"ok","loaded":false,"loading":true,"percent":8}`, so the wait is on `loaded` turning true
and never on `status`, and the console line `[server] ready` marks the same moment. The wait is
watched afterwards too: an unloaded model is a `loaded` of false, not a healthy idle. The engine's
own `--idle-unload` and `--idle-sleep` are options of a model entry and the product writes neither.

The request figures are read from the server's `/metrics` (source `basalt-metrics`):

- the live phase and rates and the busy slots (`live`);

- the cumulative prompt, reused and generated token counts (`totals`);

- the engine's own record of its newest finished requests (`requests`: when each ended, its
  prompt, reused and output tokens, the time to its first token, its decode rate and its
  draft counts).

The times are not `totals.decode_ms` and `totals.prompt_ms`, which are not the times the
engine's own rates stand on (one 600-token request read 782 tokens/s from them where the engine
said 387.4, and a long prompt's `prompt_ms` is near zero). The decode time is the sum of
`output_tokens / decode_tok_s` over the records, the prompt time the sum of the times to the
first token, and the average speeds are tokens over those times.

The server keeps only its newest records, so a session counts each record once, by its request
number, and keeps the sums for the run; a session that joined a server late states the prompt
time only when its records cover every prompt token the server counted. The draft totals are
the sums of `drafts_offered` and `drafts_accepted`.

`/slots` is not read. There is no documented HTTP unload, so a stop is the signal to the
process group, which owns the server and the engine beside it. An example catalog is
[examples/basalt.models.toml](../examples/basalt.models.toml).

## Catalog reference

Every key the catalog parser accepts, table by table. The parser lives in
`src/config/`; `tests/test_docs_drift.py` fails when a key it accepts is missing
from the tables below, or when a table here disagrees with the parser about
whether the key is required.

### Rules for every table

- **Unknown keys are rejected.** Every table of the catalog, the local overlay and
  `app.toml` refuses a key it does not know, and the error names the file and
  line. A misspelled key never falls back to a default.
- **Required** means the key has no default: leaving it out is a parse error. An
  optional key either has the default shown or, where the default says "none",
  switches the feature off.
- **Types** are TOML types. A "port" is an integer from 0 to 65535 (a launch
  refuses 0). A "path" is a string that follows [Paths](#paths).
- **Model names.** `default_model`, `fallback_model` and `approval_model` take a
  key or an alias and resolve it the way `/switch` resolves `model`; the name must
  match exactly one entry. `skip_models` takes exact keys.
- The daemon re-reads the catalog while it runs (see [Validate before
  launch](#validate-before-launch)). Environment variables and the local overlay
  can change only the keys named in [the overlay](#the-local-overlay).

### Top-level tables

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `schema` | integer | no | none (the v1 form) | The catalog's schema version; the only value is `2`, and it goes before the first table. Detail below |
| `settings` | table | yes | none | The `[settings]` table. In a [user catalog](#user-catalog) it is optional. |
| `backends` | table of tables | no | empty | One `[backends.<id>]` table per backend runtime. |
| `presets` | table of tables | no | `balanced` with no arguments | One `[presets.<name>]` table per preset. |
| `models` | array of tables | no | empty | One `[[models]]` entry per model. A catalog needs at least the entry that `default_model` names. |
| `roles` | table of tables | no | empty | One `[roles.<name>]` table per role. |
| `runtime_mode_profiles` | table of tables | no | empty | One `[runtime_mode_profiles.<name>]` table per runtime mode profile the catalog declares as data; see [`[runtime_mode_profiles.<name>]`](#runtime_mode_profilesname). The three built-in profiles are not in it and need no table. |

Detail of the longer `Meaning` cells, one per row:

- `schema`:
  - A file without it is the v1 form and reads exactly as it always did;
    [`ib migrate`](operation.md#migrating-a-catalog) writes the key and changes no row.
  - `schema = 2` allows a [`[models.profile]`](#modelsprofile) table in a row
    and a row without `context`.
  - Any other value, `1` included, is refused naming the value found: a v1
    catalog has no `schema` key, so omit it.
  - The version is checked before any other refusal (it is read on its own
    when the rest of the file does not read), so a file from a newer version
    is refused by its number whatever else it holds.
  - Written under `[settings]` or a row it is an unknown key there, and the
    error says it belongs above the first table.

### `[settings]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `default_model` | string | yes | none | Key or alias of the model that `start` and a daemon start load when no last model is remembered. Doctor gates it unless you name another model. |
| `fallback_model` | string | no | `default_model` | Key or alias of the model that `stop` and `fallback` select, that a failed replacement start falls back to, and that `recovery_on_unexpected_exit = "fallback"` boots. Doctor always gates it. |
| `default_preset` | string | yes | none | Name of the preset a launch uses when the request names none. It must exist under `[presets]`. |
| `default_port` | port | yes | none | Port a launch serves on when the request names none; a change takes effect at the next start of a model. Detail below |
| `readiness_timeout_ms` | integer, at least 1 | no | by backend | How long a launch may take to become ready, for every model that sets no value of its own. Without it: 1,800,000 ms for llama.cpp, FreeToken, Strata, PolyStrata and vLLM (which compiles its graphs before it answers), 30,000 ms for NInfer. A passed deadline is recorded; it does not stop the backend, and a backend that becomes ready later is served (see [operation](operation.md#lifecycle-and-readiness)). |
| `model_dir` | path | yes | none | Directory that model `file` and `mmproj` values are relative to. The overlay and `INFERENCE_BRAIN_MODEL_DIR` replace it. |
| `prompt_cache` | boolean | no | `true` | Keep a model's prompt state across a switch. Detail below |
| `prompt_cache_dir` | path | no | `/tmp/inference-brain-<uid>/slot-cache` (Windows: `%LOCALAPPDATA%\InferenceBrain\cache\slot-cache`) | Where saved prompt state is kept. Detail below |
| `prompt_cache_timeout_ms` | integer | no | `30000` | Longest a slot save or restore request may take. A stop waits for a save for about this long (twice, when a staged capture fails first), so a large value lengthens a tray Quit; a value above about 148 s cannot finish inside the tray's 150 s Quit deadline. See [architecture](architecture.md#the-exception-slow-work-under-the-lifecycle-lock). |
| `prompt_cache_max_entries` | integer | no | `4` | Most saved prompt states kept, one per model key. Beyond it, or beyond `prompt_cache_max_bytes`, the oldest are removed. |
| `prompt_cache_max_bytes` | integer | no | `17179869184` (16 GiB) | Most bytes of saved prompt state kept. The oldest entries go first. |
| `prompt_cache_writeback` | boolean | no | `false` | Capture a Strata parent in temporary RAM first and write it to `prompt_cache_dir` after the next worker starts. Detail below |
| `prompt_cache_stage_dir` | path | no | `/tmp/inference-brain-<uid>/cache-staging` (Windows: `%LOCALAPPDATA%\InferenceBrain\cache\staging`) | Staging area for `prompt_cache_writeback`; per user and checked like `prompt_cache_dir`'s default. The overlay and `INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR` replace it. |
| `gateway_max_body_mib` | integer, at least 1 | no | `64` | The largest request body, in MiB, that the public inference port reads. It is read when the daemon starts. Detail below |
| `gateway_switch_dwell_secs` | integer, at least 0 | no | `30` | The dwell of the routed switch, in seconds. It is read when the daemon starts. Detail below |
| `gateway_auth` | `token` or `off` | no | `token` | How the public inference port guards itself. Detail below |
| `gateway_routing` | `route`, `fixed` or `loaded` | no | `route` | What the public inference port does with a request whose `model` names a model of the catalog other than the one that runs. Detail below |
| `gateway_allowed_hosts` | string list | no | `[]` | The DNS-rebinding rule of the public port, in both `gateway_auth` modes. Detail below |
| `gateway_switch_max_per_minute` | integer, at least 0 | no | `6` | The routed switches one gateway may **start** in a minute, beside the dwell and the backoff. It is read when the daemon starts. Detail below |
| `gateway_switch_deadline_secs` | integer, at least 1 | no | `600` | How long the routed switch's **host call** may stand. Detail below |
| `load_last_model` | boolean | no | `false` | `true` makes an idle daemon (`ib daemon --idle`, which is how the desktop app and the tray start it) load the model the last run served, from the [last-model file](operation.md#runtime-data), once it listens and answers, instead of waiting for a request. It is read when the daemon starts. Detail below |
| `recovery_on_unexpected_exit` | string | no | `"stay_stopped"` | What the daemon does when the model server exits without being asked: `"stay_stopped"` leaves the GPU free for the owner, `"fallback"` boots the fallback model after a backoff. |
| `performance_hold` | string | no | `"best_effort"` | What a power-profile hold that cannot be taken means for a model start. Detail below |
| `approval_model` | string | no | none | Key or alias of an optional second model server (the approval sidecar). The daemon starts it beside the primary and stops it with it. |
| `approval_preset` | string | no | `default_preset` | Preset of the sidecar. It must exist under `[presets]`. |
| `approval_port` | port | no | `8091` | Port of the sidecar. |
| `pre_start_hooks` | array of tables | no | empty | Loopback calls made before a primary model starts; see [pre-start hooks](#pre-start-hooks). |
| `llama_cpp_dir` | path | no | none | Legacy; see [Legacy keys](#legacy-keys). |
| `vllm_bin` | path | no | none | Legacy; see [Legacy keys](#legacy-keys). |
| `ninfer_bin` | path | no | none | Legacy; see [Legacy keys](#legacy-keys). |

Detail of the longer `Meaning` cells, one per row:

- `default_port`:
  - Clients keep using this address across switches.
  - It is read each time a launch is built, from the catalog the daemon
    has loaded: the
    model that runs keeps its port until it is started again, and the
    daemon does not have to restart.
  - Once a model listens on the new port, the listener of the old one
    closes, and `GET /gateway` names the port the model is served on.
  - The desktop window says so when the port changes.
- `prompt_cache`:
  - It takes effect only for a backend that can save slot state
    (llama.cpp and Strata) and for a model whose own `prompt_cache` is
    not `false`.
  - The starter catalog sets it to `false`.
  - A launch that states more than one slot (llama.cpp `-np` or
    `--parallel` above 1, Strata `--batch` or `--slots` above 1) neither
    saves nor restores the slot state, and is not staged.
  - A launch that states no count, one slot, or llama.cpp's auto
    spelling (`-np -1`) keeps it, so a llama.cpp row without `-np` saves
    slot 0 of its four automatic slots on a switch.
  - See [hibernation](hibernation.md).
- `prompt_cache_dir`:
  - `<uid>` is the numeric user id, so every account has its own.
  - Snapshots can be large; the default is on a temporary file system on
    most Linux systems.
  - A default directory is created with mode 0700 and refused, not
    repaired, when it is a link, owned by another user or open to the
    group or others.
  - A value in the catalog is used as written (no `~`, not resolved
    beside the catalog), so give an absolute path; the overlay and
    `INFERENCE_BRAIN_PROMPT_CACHE_DIR` replace it and are resolved.
- `prompt_cache_writeback`:
  - It applies only to a launch with `--kv int8` and `--spec 4`, a
    context within the staging bound, `prompt_cache_max_entries = 1`, a
    qualified serializer and engine, and enough free RAM in
    `prompt_cache_stage_dir`; any other launch falls back to a
    synchronous save, and the cache event says `staging unavailable`
    with the reason.
  - A Strata that Inference Brain installed from the release always
    falls back ("unqualified Strata serializer revision"): the release
    holds none of the engine sources the qualification matches by
    digest.
  - See [hibernation](hibernation.md).
- `gateway_max_body_mib`:
  - A request declaring more, or sending more, gets a 413.
  - The gateway also bounds the bodies it holds at once, to 512 MiB in
    all and 128 MiB for one remote address, so a value above 128 is
    lowered to it.
  - What a parse of a body costs is **counted** from the body's shape —
    the tree's nodes, keys and strings, the canonical text the identity
    digests are hashed from, and the digest chain the identity keeps —
    and is charged to the same budget on top of the body's bytes.
  - A request whose counted peak does not fit is refused the 503 of a
    full budget, forwarded to no backend and parsed not at all. And only
    where the host **will** build that tree, after its launch and
    caching decision: with hibernation off, which is the default, and
    for a backend that prepares no context, nothing is charged for a
    tree and the request is served as its body.
  - **A local reverse proxy makes every client loopback** (R-1): the
    peer of a request that came through a proxy running on this machine
    is `127.0.0.1` (`::1`, or a mapped `::ffff:127.0.0.1`), and the
    clients on this machine have no share of the bodies and no cap of
    the connections of their own. Only the whole 512 MiB and the whole
    256 connections bound them.
  - A proxy in front of the port therefore does not merely share one
    address with its clients: it takes the per-address caps away, and
    leaves whoever runs the proxy to decide how much of the budget the
    clients behind it may fill.
  - See [the inference endpoint](control-api.md#the-inference-endpoint).
- `gateway_switch_dwell_secs`:
  - A model that became ready less than this ago and is not idle (a
    request runs or waits on it) is not switched away by a request
    naming another model, **nor by one naming the same model in another
    mode**.
  - The pair a role states is what the endpoint's dwell is away from;
    that request gets a 503 `switch_dwell` with the seconds left.
  - `0` means no dwell: an endpoint that is quiet under its fence
    switches at once.
  - See [the inference endpoint](control-api.md#the-inference-endpoint).
- `gateway_auth`:
  - `token`: every peer of the port presents the bearer token in
    `Authorization: Bearer <token>` — the clients on this machine
    included (R-8) — and the `Host`/`Origin` name rule stands.
  - `off`: no token is demanded (the `Host`/`Origin` name rule still
    stands), honoured for a **loopback bind only**; a non-loopback bind
    of an open port is not published, and the refused load names this
    key (LAN exposure is explicit).
  - The token lives in the OS keyring (credential `gateway-token`) and
    in the memory of the run that read it, and is printed by
    `ib gateway token`; its value reaches no event, log, answer or
    document.
  - Only the keyring's own "no such item" answer is a first start, and
    the daemon then generates and stores one token.
  - A keyring that **could not be asked**, and a store that failed
    after a genuine miss, generate nothing and keep nothing, and the
    port answers **503 `gateway_token_unavailable` to every request**
    until the keyring works — with `off` on a loopback bind the way
    out.
  - **A local reverse proxy makes every client loopback** (R-1), and
    both halves of this key are read off the peer address: the rule
    that honours `off` is the loopback **bind**.
  - And the rule that a proxy on this machine puts every client of the
    world behind `127.0.0.1` means `off` behind such a proxy is a port
    that demands no token from anyone who can reach the proxy.
  - And `token` behind it is one credential shared by every client of
    it, with the per-address caps of [the inference
    endpoint](control-api.md#the-inference-endpoint) off.
  - Keep this port bound to the loopback and in `token` mode, and put
    any wider access control in front of the proxy, not in it.
  - Read when the daemon starts.
  - See [the token, the Host and the Origin](control-api.md#the-token-the-host-and-the-origin).
- `gateway_routing`:
  - `route`: the name is a switch (fence, drain, stop the model that
    runs, start the named one), within the dwell, the backoff and the
    rate limit of `gateway_switch_dwell_secs` and
    `gateway_switch_max_per_minute`; a **family name** (a served id
    several rows share) is served by the member that runs and, while a
    stranger runs, switches to the family's preferred member.
  - `fixed`: the port serves the model that runs, or the sleeping one
    the launch gate would wake, and nothing else.
  - A name of any other model of the catalog, a family name while a
    stranger runs, and a role that asks another mode of the model that
    runs is answered 409 `model_not_served` with no fence, no stop and
    no start.
  - A name the catalog does not have stays the 404 `model_not_found`
    with the list, and a request that names no model goes to the model
    that runs.
  - While no model is loaded and none would wake, every request,
    whatever it names, hears the state of the port first, before its
    name is read: 503 `stopped_by_user` after a conditional unload,
    `model_unavailable` after a start that failed.
  - Use `fixed` when a model runs that no client of the port owns, such
    as one started by hand or by a program that holds no [GPU
    lease](control-api.md#gpu-leases), so that a shared alias such as
    the family name of a default model cannot evict it.
  - Models are then changed by `ib switch`, a role of the control
    socket or a lease, never by a request.
  - `loaded`: the port serves the model that runs, or the sleeping one
    the launch gate would wake, for **any** `model` name, and never
    switches, fences or refuses because of the name.
  - A key, an alias, a served id, a role, a name of another model of
    the catalog and a name the catalog does not have are all served by
    the model that runs, the body it gets names the id that model
    serves, and its answer is what the backend says.
  - A role's mode is not applied (nothing restarts for a name).
  - Use `loaded` for a client that takes its model name from somewhere
    else than the model that runs, such as a harness that changes
    models through the control socket and names one from the catalog's
    list: it is answered the way a single-model server answers.
  - What is not about the name stays: the token, the body limits, the
    gate's own 503 (stopped, leased, shutting down, nothing running and
    nothing to wake), a body that cannot be read or names a model
    twice, and the drain of a switch the control API started.
  - A request whose name is none of the running model's is counted
    under the name it sent in [the day's
    figures](control-api.md#the-days-figures-of-the-public-port) and
    said once for each distinct name in the event log.
  - In every word `GET /v1/models` lists the model the port answers
    for first.
  - The word is read when the daemon starts; an unknown word is refused
    at the load, naming the key and the three words.
  - See [the inference endpoint](control-api.md#the-inference-endpoint).
- `gateway_allowed_hosts`:
  - Names a `Host` (or an `Origin`) may carry beside the bound host,
    the loopback names and the `host:port` form (and, on a port bound
    beyond the loopback, this machine's interface addresses, its host
    name and `<host name>.local`, which need no entry).
  - A name is matched case-free and trimmed the same way the header is
    cut, so a name of spaces is the empty name: an empty entry, written
    as `""` or as `"   "`, is refused at the load.
  - It is read when the daemon starts.
  - See [the token, the Host and the Origin](control-api.md#the-token-the-host-and-the-origin).
- `gateway_switch_max_per_minute`:
  - The window counts a **switch attempt that starts, once each**: one
    operation takes the place — it checks and records under a single
    lock, before the fence — and the attempt's rounds take no place, so
    many `Waiting` rounds cost one.
  - And a round the host answered `Waiting` to hands the place back to
    the attempt: the give-back is the attempt's, on any round (N-m1).
  - A place is given back when the host refuses the attempt before it
    stopped anything — the preflight's 409, a state of the gate, a row
    the host cannot start, a mode it applies not, a credential the
    keyring would not give (N-m2), `Served`, the dwell — on its first
    round or on a later one.
  - A place is kept when the endpoint moved, a launch that failed after
    the stop included.
  - A place the attempt holds while its rounds run counts against the
    cap like a kept one, and the hint is computed from the oldest entry
    of either kind (N-m3).
  - A routed request that would begin a switch beyond the cap is
    answered 503 `switch_rate_limited` with a `Retry-After` of the
    whole seconds until the oldest place leaves the window, **rounded
    up** and at least 1; it starts nothing and fences nothing, and
    refusals, dwell answers and backoff answers cost no quota.
  - `0` means no limit.
  - See [the inference endpoint](control-api.md#the-inference-endpoint).
- `gateway_switch_deadline_secs`:
  - The one lifecycle step a quiet, fenced endpoint asks of the daemon
    — the credential read, the memory preflight, the stop of the
    running model and the start of the new one.
  - Measured from the moment the call is handed to the gateway's
    blocking thread, so a call that waits there for a free thread waits
    **inside** the deadline.
  - It is not a clock over the request's own queueing, and it starts no
    earlier than the call.
  - Past it the requests that wait on that switch — the one that
    triggered it and every request that joined its attempt — are
    answered 503 `model_switching` with `Retry-After: 30`, and a
    `gateway_switch_failed` event names the deadline's seconds.
  - **The fence is not handed back**: the call owns it, the attempt's
    registry entry, the switch window's place and the settlement, so
    the endpoint stays closed under a step that is stopping the model
    it serves, no second host call starts at the same target, and a
    later request for that target joins the answered attempt.
  - The call's own return settles the fence exactly as it always did:
    committed for a switch that landed, handed back for one that did
    not, after the host returned.
  - This is not the drain bound — the 60 s that ends a switch whose
    port will not go quiet, and the rounds of a host that answers
    `Waiting` — and it does not move the `Retry-After` of any answer.
  - `0` is refused at the load: a switch asked of the host is never
    instantaneous.
  - It is read when the daemon starts.
  - See [the inference endpoint](control-api.md#the-inference-endpoint).
- `load_last_model`:
  - The load runs as a job of its own: the daemon answers `/status`
    while it is under way (a locked keyring or a slow pre-start hook
    can take longer than the ten seconds the desktop shell waits for a
    first answer).
  - It loads that model only: with no model remembered, or one the
    catalog no longer has, the daemon stays idle (it never falls back
    to `default_model` here).
  - It does not load a model you unloaded on purpose (`POST /unload`
    leaves a mark beside the last-model file, and the start of any
    model takes it away), so a model you took off the card for a game
    does not come back at the next login or restart.
  - A daemon without `--idle` loads its initial model anyway, and
    `ib start` still loads the remembered model.
  - The model takes the GPU memory at once.
  - The desktop window writes it as "Load the last model at once".
- `performance_hold`:
  - The daemon asks the PC's power-profiles service (Linux, D-Bus) to
    hold the performance profile around a model's start and run.
  - `"best_effort"` starts the model without the hold when the PC
    cannot give it (no system bus, no power-profiles daemon, a service
    that does not answer or a conflicting hold of another program) and
    says so once.
  - An event of the kind `host_performance_lost` at the severity
    `warn`, in plain words, with what the system said in the daemon
    log.
  - The next start tries the hold again.
  - `"required"` refuses the start instead, with the reply "The model
    was not started: the catalog requires this PC to switch to its
    performance power profile, and it would not."; the model that runs
    keeps running.
  - `ib launch` and `ib performance-run` read it the same way, except
    that `ib performance-run` always requires its hold.
  - It is read when the daemon starts.

### Pre-start hooks

`[[settings.pre_start_hooks]]` entries ask another local program that holds the
GPU (a voice assistant, say) to let go before a primary model starts. Before the
running model is stopped, the daemon sends each hook that applies one `POST`
with the JSON body `{"requested_model": ..., "generation": ..., "reason": ...}`,
in catalog order. The body's fields:

- `requested_model` is the key of the model about to start.
- `generation` is the number the new launch gets (`transition.generation`).
- `reason` is `start`, `switch`, `restart`, `mode`, `resume`, `fallback` or
  `recover`, or the name of the lifecycle event for any start path not listed.

The call is best effort: a refused connection means the program is not running,
and a timeout, a transport error or a status outside 2xx is recorded in the
event log and the start goes on. Approval sidecars do not run hooks. Only plain
`http://` URLs to the loopback host are accepted, so a catalog cannot make the
daemon call another machine.

```toml
[[settings.pre_start_hooks]]
name = "voice-assistant"
url = "http://127.0.0.1:8765/api/gpu/release"
timeout_ms = 5000
skip_models = ["voice-model"]
```

`[[settings.pre_start_hooks]]` keys:

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `name` | string | yes | none | Label used in events. Non-empty ASCII letters, digits, `-`, `_` and `.`; unique among the hooks. |
| `url` | string | yes | none | `http://` followed by `127.0.0.1`, `localhost` or `[::1]`, an optional port (default 80) and a path. No credentials, whitespace or fragment. |
| `timeout_ms` | integer, 1 to 60000 | no | `15000` | Longest the daemon waits for the answer. Hooks run one after the other inside a lifecycle command that has a 120 s deadline. |
| `skip_models` | string list | no | empty | Keys of models that never trigger this hook, usually the program's own models. Every entry must be the key of a `[[models]]` entry. |

### `[backends.<id>]`

A backend runtime is an executable (and, for some adapters, a checkout) that a
model's adapter launches. `<id>` is a name of your choice; the starter catalog
uses the adapter's own name. Two IDs that give the same
`INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM` variable name are refused.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `kind` | string | yes | none | Adapter: `llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata`, `polystrata`, `edge0` or `basalt`. A model that names this runtime must have the same `backend_kind`. |
| `program` | path | yes | none | The executable. For FreeToken, Strata and PolyStrata it is the Python interpreter. A bare name is a path, not a `PATH` lookup. |
| `runtime_dir` | path | no | none | The runtime's checkout, for adapters that need one (Strata, PolyStrata). |

### `[presets.<name>]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `args` | string list | yes | none | Backend arguments added after a model's own `args`. vLLM ignores them except a context option, and Strata and PolyStrata accept only their policy options, so write a preset for one adapter. See [Adapter differences](#adapter-differences). |

The preset `balanced` always exists: it has no arguments unless the catalog
declares it.

### `[roles.<name>]`

A role is a name for a job that maps to one model and, if wanted, one runtime mode of it:
`coder = { model = "key", mode = "thinking" }` under `[roles]`. This build reads, checks and
**dispatches** on the table: the public inference port resolves a name written in a request's
`model` in the order the catalog resolves a name — a key, an alias, the served id, and then a role
name — and routes the request to the model the role names. The role's mode rides that switch: the
port asks the daemon to start the model **in** that mode, and a request naming a role whose mode the
model cannot apply is refused (409 `mode_not_applied`, see
[the model a request names](control-api.md#the-model-a-request-names)).

The names are the `roles` of the control socket's `GET /models` document and the `roles` of the
gateway's public rows. The name uses the characters of a model key (ASCII letters, digits, `.`, `_`
and `-`).

Roles are checked on the catalog they end up in, after the user catalog is layered, so a role of one
file may name a model of the other. A role of the user catalog replaces the catalog's of the same
name as a whole: the model and the mode come from one file, never one from each.

Removing a model in the desktop app removes every name of it: its roles in the user catalog and in
the catalog, `fallback_model`, `approval_model` and the `skip_models` of the pre-start hooks; a
`default_model` moves to the first model that is not archived. A role that named a model no catalog
has any more is taken out with the next add or removal. A removal that is refused puts the roles back.

The **pair** a role states is the identity of what the port serves: the mode rides the switch into
the launch, the published view, the hibernation target and the wake of a model that slept in it,
and the dwell of a freshly ready model holds a mode change of it as it holds a switch away from it.

The desktop app sets and clears a role of this table in the [user catalog](#user-catalog) and never
in the shared one. The write is refused before anything is published when the model is not a row of
the merged catalog, when the mode is not one that row's table has, and when the name is one the port
could not route — the rules above, judged by the loader on the candidate. A role the shared catalog
states is not the user's to remove, and clearing it is refused with those words (it goes only with its
model); setting a user role
of the same name replaces it whole, as layering does. Two roles that ask one model in **different**
modes are allowed and reported: a request that moves between them restarts that model, and the write
answers with the other roles of the model and their modes.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `model` | string | yes | none | The `key` of a model of the catalog (an alias does not count). Detail below |
| `mode` | string | no | none | A runtime mode of that model (`thinking`, `instruct`, ...), checked the way `POST /mode` checks it: its backend applies modes by restarting and its `runtime_mode_profile` table has the name. Detail below |

Detail of the longer `Meaning` cells, one per row:

- `model`:
  - A missing model is refused naming the role and the model.
  - The role's own name is a name a client sends in a request's `model`, so it must belong to one
    model. A role named like another model's key, alias or `served_model_id` is refused naming both.
  - A role named like **any name of its own model** — its key, one of its aliases, the served model
    id of its entry — is refused naming the role: the port resolves the model's own names to the
    row and reads no role there, so the role's mode would be dropped without a word.
  - A role of a model asks that model by its key, never by an alias or a served id.
- `mode`:
  - In this build that is a llama.cpp model with a profile; a mode on a vLLM, NInfer or FreeToken
    model is refused at the load.
  - A mode of a role is no per-request field of the backend: **the gateway applies a role's mode as
    the mode of its launch** (R-7). The launch that serves the request is started with that mode's
    arguments, and it is the *pair* — the model and the mode the role states — that is the identity
    of what the port serves. The published view says which mode the running launch is in, the
    hibernation target remembers the pair, and the wake of a model that slept in a mode comes back
    in it.
  - So a request naming the plain key of the model that runs is served by the mode that runs (no
    restart for a name that asks nothing). A request naming that key when the model does not run is
    the switch of its **default** mode. A request naming a role whose mode the running launch is
    not in is the switch of that model into that mode.
  - The mode rides the switch through the same fence, drain and dwell as any other switch, and the
    same backoff, keyed by endpoint and model and not by the pair: a failed switch of one mode
    refuses that model for its window, in its other modes and by its plain key.
  - A role whose mode the row's table has no name for answers 409 `mode_not_applied`, and nothing
    is stopped for it.
  - The pair is stored as the mode **word** the role states, not as the profile's label: a mode set
    by `ib mode` under the label's other spelling is relaunched once into the word the role asks,
    and `/runtime` then reports the word.
  - Refused naming the role, the model and the mode, and the user catalog when it caused it.

### `[runtime_mode_profiles.<name>]`

A runtime mode profile this catalog declares **as data**: the table of mode rows `ib mode` builds a
launch from, for every row whose `runtime_mode_profile` names `<name>`. A profile is data, not a
name this build knows: a catalog that needs its own table of modes writes one here and loads it,
and a private name stays out of the product.

The three built-in profiles (`qwen`, `qwen38`,
`qwen40b`) are this build's tables and need no entry; a table of one of those names, in any ASCII
case (`Qwen38`, `QWEN`), is refused at the load, so nothing overrides a built-in quietly and no name
is one letter away from a built-in.

The name follows the rules of every catalog name (ASCII
letters, digits, `.`, `_` and `-`, at most 96 bytes, not made of dots only), and it is the first
part of the `sampling.preset` names of its rows: `card-deep`. A name with a dot is quoted in the
table headers, as TOML requires: `[runtime_mode_profiles."card.v2"]` and
`[[runtime_mode_profiles."card.v2".modes]]`.

A row's name resolves against the built-ins **plus the profiles of the catalog the row is in**, and
a name that answers nothing is refused listing the names. The [user catalog](#user-catalog) adds
profiles: a name of the shared catalog is refused there too, so a user profile overrides no profile
of the catalog, and a row of the user catalog may name a profile of the shared one (the merged
catalog is where the names are judged, as they are for a role's model). A row of the shared catalog
is judged on its own file, which loads on its own.

```toml
[runtime_mode_profiles.card]
[[runtime_mode_profiles.card.modes]]
name = "coding"
reasoning = "on"
temperature = "0.6"
top_p = "0.95"
presence_penalty = "0.0"
history = "keep"
```

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `modes` | array of tables | yes | none | One [`[[runtime_mode_profiles.<name>.modes]]`](#runtime_mode_profilesnamemodes) entry per mode of the profile. A profile of no mode is refused: a row that names it would answer no mode at all. |

#### `[[runtime_mode_profiles.<name>.modes]]`

One mode of a profile, with exactly the fields of a row of the built-in tables and the same value
rules. The sampler values are **the text the server receives**, so they are written as text and keep
their spelling (`"0.80"` stays `0.80`, as in [`[models.profile]`](#modelsprofile)); a TOML float is
refused, because the parsed number no longer remembers how the file wrote it, and a whole number is
read as its digits.

Every field is checked when the catalog loads, and the refusal names the profile
and the mode it is about. What a row does not state stays this build's, exactly as it is for a
built-in row:

- the other sampler options of the mode's launch (`top_k` 20, `min_p` 0.0, `repeat_penalty` 1.0,
  `frequency_penalty` 0.0, `dry_multiplier` 0.0, `mirostat` 0);
- the reasoning budget that a row with a fixed history ends with (4096 and its closing message when
  `reasoning` is `on`, `--reasoning-budget 0` when it is `off`);
- the arguments the mode writes at all (`--reasoning`, the history flag, `--chat-template-kwargs`,
  the samplers, the budget).

A mode of a
data profile launches them in that order, and builds them the way a built-in row does.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `name` | string | yes | none | The mode a request uses: `fast`, `coding`, `thinking`, `deep` or `instruct`. `manual` is no name of a table: it takes parameters of the request, not a row. One row per mode of a profile: a mode named twice is refused. |
| `label` | string | no | `name` | The name the launch **reports**, in the same words: one spelling of a mode that reports another (`instruct` of the built-in `qwen38` table reports `fast`). Detail below |
| `reasoning` | string | yes | none | `on` or `off`: the row's `--reasoning` value. |
| `effort` | string | no | none | The reasoning effort the chat template's kwargs carry: `low`, `medium` or `xhigh`. Left out, the kwargs state no effort, as in a table whose rows do not set one. |
| `temperature` | decimal text | yes | none | Sampling temperature (`--temp`), as the server is handed it. |
| `top_p` | decimal text | yes | none | Nucleus sampling threshold (`--top-p`). |
| `presence_penalty` | decimal text | yes | none | Presence penalty (`--presence-penalty`). |
| `history` | string | yes | none | What the row does with the thinking of the earlier turns: `keep`, `drop`, or `request`. `request` leaves the choice to the request, which keeps the history when it says nothing — the rule of the built-in `qwen38` table's rows. A row that fixes its own history closes the launch with a reasoning budget, and takes no history flag; a row that asks the request writes the flag beside the key, as the built-in tables do. |

Detail of the longer `Meaning` cells, one per row:

- `label`:
  - It is how a launch that `ib mode` started is known: `/runtime` reports it, and a role that asks
    that word is answered by that launch without a restart.
  - So it is a name of the mode, not free text, and it is either the row's own name or the name of
    **another row of the same profile that launches exactly what this one does** (the same
    `reasoning`, `effort`, `temperature`, `top_p`, `presence_penalty` and `history`).
  - Any other label would report a mode the launch does not run, and is refused at the load, naming
    the profile, the row and the label.
  - A role's mode is not the label: it is the word the role states, see
    [`[roles.<name>]`](#rolesname).

### `[[models]]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `key` | string | yes | none | Stable identifier. Not empty, unique, and what scripts should use. |
| `display_name` | string | no | `key` | Name shown to people. |
| `file` | path | yes | none | The model artifact, relative to `model_dir`: a GGUF file, or the directory a backend loads. Detail below |
| `model_ref` | string | no | none | A backend-fetched model reference (vLLM) that stands in for local weights; it also resolves as a name for the model. A reference that is not a local path leaves the row with no artifact of its own: `artifact_bytes` is `null`, and vLLM's fit verdict is `unknown` — the daemon has no weight figure to place inside the share of the card the row asked for, and guesses none. |
| `mmproj` | path | no | none | Multimodal projector file, relative to `model_dir`. Detail below |
| `alias` | string | yes | none | Comma-separated lookup names; `/switch` and the commands accept any of them. Detail below |
| `served_model_id` | string | no | the first alias | The model name NInfer, FreeToken, Strata and PolyStrata report and clients send; llama.cpp and vLLM ignore it. Detail below |
| `purpose` | string | yes | none | Free text; what the model is for. |
| `context` | integer | no | none | Context length in tokens. The context probe's apply writes its recommendation here. Required in a file without `schema`. In a schema 2 file a row states either this or `context_per_slot` in its [profile](#modelsprofile), never both, and a row with neither is refused. Whether a request, a preset or the row's `args` can override it, and whether 0 is refused at launch, depends on the adapter; see [Adapter differences](#adapter-differences). |
| `quant` | string | yes | none | Free text; the quantization (`Q4_K_M`, `backend-defined`). Shown, not interpreted. A row that the desktop app registers from a GGUF file (a chosen file, a finished download) gets the name its header states (`general.file_type`: `17` is `Q5_K_M`) unless the registration states one; a file whose header states none this build knows, and a file that is not a GGUF, leave the default `unspecified`. |
| `kv` | string | yes | none | KV-cache type label, such as `K=q8_0,V=q8_0` or `backend-default`. The context probe reads the `K=` and `V=` types from it for its memory estimate. The label is **not** what the launch caches at: the VRAM estimate, the OOM preflight and the fit of the row read the cache types of the launch itself (the profile's `kv`, or `-ctk` and `-ctv` in its arguments), and a row whose label and launch disagree is estimated by its launch. |
| `backend` | string | yes | none | Display label. It also selects the adapter when `backend_kind` is absent: a label containing `vllm` selects vLLM, any other label llama.cpp. |
| `backend_kind` | string | no | from `backend` | Adapter: `llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata`, `polystrata`, `edge0` or `basalt`. Set it on every row. |
| `backend_runtime` | string | no | the adapter's name | ID of the `[backends.<id>]` entry to run on. Its `kind` must equal `backend_kind`. Detail below |
| `hint` | string | yes | none | Free text; a short note for people choosing a model. May be empty. |
| `traits` | string list | no | empty | Routing metadata: free-form tags (`high-throughput`) in the token form below. |
| `capabilities` | string list | no | empty | Routing metadata: what the model can do (`coding`, `scouting`, `reasoning`, `vision`). `reasoning` says the model thinks before it answers: a row registered from a file takes the word from the file's own chat template (`product::registered_reasoning`), and a file that says nothing adds none. |
| `routing_status` | string | no | `"manual"` | How far the model is qualified for clients that route between models: `qualified`, `experimental`, `manual` or `disabled`. `qualified` needs non-empty `capabilities` and `preferred_roles`. |
| `preferred_roles` | string list | no | empty | Routing metadata: roles a client should give the model. The role `swarm` declares a [worker pool](#worker-pools). |
| `task_horizons` | string list | no | empty | Routing metadata: any of `short`, `medium`, `long`. |
| `architecture` | string | no | empty | Routing metadata: model family in the token form below, or empty. |
| `active_parameters_b` | integer, at least 1 | no | none | Routing metadata: parameters in billions active per token, for a mixture-of-experts model. |
| `speed_tier` | string | no | `"unknown"` | Routing metadata: `unknown`, `slow`, `medium`, `fast` or `very-fast`. |
| `env` | string list | no | empty | Environment for the backend process, as `KEY=VALUE`; see [`env` and credentials](#env-and-credentials). |
| `prompt_cache` | boolean | no | inherits `[settings].prompt_cache` | `false` keeps this model out of the prompt cache. |
| `readiness_timeout_ms` | integer, at least 1 | no | `[settings].readiness_timeout_ms`, else by backend | Ready deadline of this model. |
| `runtime_mode_profile` | string | no | none | The **name** of a runtime mode profile: `qwen`, `qwen38` or `qwen40b` — this build's tables — or the name of a profile the catalog declares as data in [`[runtime_mode_profiles.<name>]`](#runtime_mode_profilesname). Enables `ib mode` for a llama.cpp model and selects the argument tables that command applies. Detail below |
| `args` | string list | yes | none | Backend arguments for this model (in a schema 2 row, written above the row's `[models.profile]` table), added after the adapter's own and before the preset's (vLLM does not pass the preset's). The adapter owns some options and refuses or drops them here; see [Adapter differences](#adapter-differences). `${model_dir}` and `${config_dir}` expand; other `${...}` text stays as written. May be empty. |
| `llama_cpp_dir` | path | no | none | Legacy; see [Legacy keys](#legacy-keys). |
| `profile` | table | no | none | Schema 2 only: the typed knobs of the row; see [`[models.profile]`](#modelsprofile). A file without `schema` refuses it. Put it after the row's own keys (`args` included): a key written below the header belongs to the profile, and the error for such a key says where row keys go. |
| `source` | table | no | none | [`[models.source]`](#modelssource): where the row's file came from, recorded by a download and kept when the row becomes a card. |
| `archive` | table | no | none | [`[models.archive]`](#modelsarchive): the row is an **archived card** — its model data was deleted and its knobs stayed. Its presence **is** the state. |

Detail of the longer `Meaning` cells, one per row:

- `file`:
  - Its size on disk is what the daemon publishes as the row's `artifact_bytes` — for **every**
    engine whose artifact is local, not only for the two whose weights stand on the card — and the
    same read gives the fit its weight figures. For a GGUF, the bytes of its tensors split into the
    dense part and the routed experts the Strata engines place apart.
  - A split GGUF (`name-00001-of-00004.gguf`) is weighed and read in every shard; a file that is not
    there, and a part of a split that is missing, publish `null`.
- `mmproj`:
  - llama.cpp gets `--mmproj`; a Strata model with vision needs it; an Edge0 row names its reader
    file with it (see [Edge0 models](#edge0-models)).
  - The memory estimate counts the file's size on the card for a launch that loads it there (the
    default), not for one that says `--no-mmproj-offload` or turns the typed `vision.projector` off,
    and a launch that loads a projector whose file is not there leaves the estimate, the preflight
    and the row's verdict **unknown**: never a projector counted as zero.
  - A raw `--mmproj` with a relative path is unknown too: the engine resolves it against its own
    working directory, which the daemon does not know (the row's `mmproj` is joined under
    `model_dir` and is always weighed).
  - The window's "Understand images" switch writes this key (a raw `--mmproj` moves into it) and
    finds or fetches the file; see [Images on a model row](operation.md#images-on-a-model-row).
- `alias`:
  - An alias must not equal another model's key, alias or a role name, and must not equal a
    `served_model_id` the row does **not** carry: a collision is refused at load naming both models.
  - The one exception: an alias equal to a `served_model_id` **several rows share** is allowed when
    the aliasing row itself carries it — at most one row may do it, a second is the collision that
    names both — and the alias names the family's **preferred member**. A resolve that must name one
    model resolves it to that member, and a request naming the id while a stranger runs switches to
    it.
  - The public inference port reads a name in the same order the catalog does — key, alias, served
    id — so a name of one row is never the name of another.
  - What the server reports under it depends on the adapter; see
    [Adapter differences](#adapter-differences).
- `served_model_id`:
  - Where it is used, a blank value is refused.
  - Carried by exactly **one** row it names that row; equal to another model's key, alias or role
    name it is refused at load naming both models.
  - Carried by **several** rows it is a **family name**: the catalog loads. A request of the public
    port naming it is served by the model that runs when that model is one of the rows sharing the
    id — no switch, no mode change —. And while a stranger runs it resolves to the family's
    **preferred member** — the row of the family that aliases the id, when there is one — in place
    of the catalog's default, and to the default when it shares the id and no row aliases it, and is
    a 404 `model_not_found` beside the list when it does not.
  - A resolve that must name one model (`ib switch <name>`, the control socket's, the doctor's
    selector) answers it with the preferred member when there is one, and refuses it naming the id
    and the number of rows when there is not.
  - And `ib doctor` prints one `note:` line per shared served id with the count of rows, naming the
    preferred member when there is one, a note and never a refusal.
  - See [Adapter differences](#adapter-differences) and
    [the model a request names](control-api.md#the-model-a-request-names).
- `backend_runtime`:
  - The desktop app's engine choice moves a row onto a registered runtime by writing this key and
    `backend_kind` for that one row (`ProductAction::SetModelEngine`, refused for a runtime that
    cannot read the row's file, whose program is gone, or of a row the user catalog redefines).
  - `ProductAction::MoveModels` writes the same two keys for every row that runs on one runtime, in
    one edit (see [Moving every model of an engine](operation.md#moving-every-model-of-an-engine)).
- `runtime_mode_profile`:
  - A name neither answers is refused at the load, listing the names the catalog has; the name is
    published in the model row of `GET /models`, and the sampling preset `<profile>-<mode>` of a
    profile the row names is one of the row's presets.

The routing keys (`traits`, `capabilities`, `routing_status`, `preferred_roles`,
`task_horizons`, `architecture`, `active_parameters_b`, `speed_tier`) are
published in `GET /models` for clients that choose a model. The daemon does not
route on them; only `swarm` in `preferred_roles` changes what `doctor` checks.
A token in a routing list or in `architecture` is lowercase ASCII letters and
digits, in parts separated by single hyphens (`long-context`); a list holds no
token twice.

### `[models.source]`

Where a row's model data came from, so that a card of it can be asked for again. The table is
written by the desktop app's download when that download also added the row
(`ProductAction::DownloadModel` with its `add`), and by the archive of a card when the person
confirmed an origin in the dialog (`ProductAction::ArchiveModel` with its `source`). A row the
person wrote by hand states none, and nothing in the daemon reads the table: it is the record a
re-download asks with, and the list of digests a verified download checks against.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `repo` | string | yes | none | The Hugging Face repository as `owner/name`. |
| `revision` | string | no | none | The commit or tag the files were asked at. A download records the commit the hub's listing named. |
| `files` | string list | yes | none | The paths inside the repository, in the order the download asked for them: the file of the row, and every shard of a split GGUF it belongs to. |
| `sha256` | string list | no | empty | The SHA-256 of each file, in the order of `files`. Empty when the origin records no digests. A count that is neither `0` nor one per file is refused at the load: a digest with no file behind it names nothing. |

### `[models.archive]`

The archived state of one row: the model data was deleted, and the **card** — the row with every
knob, alias, purpose and hint it had — stayed in the catalog for reference and for the way back.
The table's presence is the state; taking it off (the desktop app's `ProductAction::UnarchiveModel`)
makes the row a model again, and the archive's `[models.source]` stays on the card. The archive of a
row whose file another row that is not archived uses keeps that file, and the result of the action
names the cards that use it; nothing outside the catalog's `model_dir` is ever deleted, and a
symlink there is deleted as the link, never as what it points at.

An archived row starts nothing: `/switch`, `/start`, the tray, a role and the fallback path refuse
it, and the public inference port has no row and no name of it, so a request naming one is a
request naming no model in that routing mode. It is listed by `GET /models` with
`available=false` and `availability="archived"`, beside `archived_at`, `freed_bytes` and `source`,
and `ib doctor` skips it and counts it (`archived=N`). Its missing file is not a diagnosis problem;
the file of a row that is **not** archived and is missing stays one. The card's speed history,
prompt cache and tuning recipes are left where they are.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `archived_at` | string | yes | none | When the data went: UTC RFC 3339 to the whole second, with the `Z` that says UTC (`2026-11-04T09:12:31Z`). Fractional seconds are accepted; a named zone offset is refused at the load, because every timestamp this product writes is UTC. |
| `freed_bytes` | integer, at least 0 | yes | none | The bytes the archive deleted. `0` when the artifact was already gone, when it was shared with a row that is not archived, and when a path the row named lay outside `model_dir`. |

An archived row may not be `[settings].default_model` or `[settings].fallback_model`: a catalog
that names one is refused at the load, naming the row. A role that names one is not refused — the
catalog loads, and the role starts nothing — and `ib doctor` prints one `note:` line for each of
them.

### `[models.profile]`

The typed knobs of one model, in a file that starts with `schema = 2`. Every key is optional: a
knob left out is the adapter's default and is never written into the launch command. A knob that
can be switched off has an explicit `off` value (`speculative = { mode = "off" }`, `vision = {
projector = "off" }`, `reasoning = { budget = 0 }`), which differs from leaving it out.

Where the backend takes free text (llama.cpp and vLLM do), a value the typed words do not name is
carried as it was written and passed on unchecked. A closed knob (`slot_policy`, `kv_pool`,
`placement.mode`, `placement.moe_experts_in_ram`, `rope.scaling`, `vision.projector`) refuses
anything else, and so does a count outside its range, with an error that names the key. A count
has one spelling, the number: `gpu_layers = "99"` is refused, `gpu_layers = 99` is the knob.

A decimal number is text that keeps its spelling, so `temperature = "0.80"` stays `0.80`. A TOML
float (`0.80` without quotes) is refused because the parser would lose the trailing zero, and a
whole number is read as its digits.

An unknown key is refused in this table and in every table below it.

A schema 2 row keeps every key a v1 row has: `backend` is the display label, `backend_kind` and
`backend_runtime` pick the adapter and its runtime, `args` stay the raw tail, `mmproj` is the
projector file, and the `kv` label is shown but never rewritten from the profile. The profile adds
to them.

`context_per_slot` replaces `context` in a profile row, and the catalog works out the `context` a
v1 row would have stated: with `split_evenly` it is `context_per_slot` times `slots` (76800 times
8 is 614400, the `-c` of llama.cpp, which divides it back). With `shared_pool` and `replicated` it
is `context_per_slot` itself, the per-request ceiling of a shared pool or the context of each
replica. A row without `slot_policy` takes its backend's: `split_evenly` for llama.cpp,
`shared_pool` for NInfer, and the per-slot figure for the backends that do not divide the context. A row that
names a policy its backend cannot do is refused: llama.cpp does `split_evenly` and `shared_pool`,
NInfer only `shared_pool`, and vLLM, FreeToken, Strata and PolyStrata, which do not divide their
context, never `split_evenly`. A missing `slots` counts as one; `slots = 0` is refused. The result,
and everything that reads a model's `context`, is unchanged.

**The context probe writes the same way.** Applying a probe's recommendation (a total, in tokens;
`POST /context-probe/apply`, see [the control API](control-api.md#optional-controls)) writes it
into the row's `context` when the row has that key, in a catalog with or without `schema`, and a
row without `context` is not converted.

A schema 2 row that states `context_per_slot` instead gets `context_per_slot` set: the total
divided by `slots` and **rounded down** where the policy splits the context (so the context the
row loads, per-slot times slots, is never above the measured total, and below it by less than
`slots`), the total itself under `shared_pool` and `replicated`.

Only that number changes; comments, spacing and line endings of the file stay as they were. The
apply is refused, naming the model, for a total above 4294967295, a total below the slot count,
`slots = 0`, a `context` or `context_per_slot` that is not a whole number, and a row that has
neither; and a `profile` in a file without `schema` is answered with "run `ib migrate`".

**What a launch gets from the profile.** llama.cpp writes the typed knobs as options of its own,
after the context and before the row's `args`, each with the first spelling of its flag:

- `slots` is `-np`;
- `slot_policy = "shared_pool"` is `--kv-unified`;
- `kv` is `-ctk` and `-ctv`;
- `sampling.temperature` is `--temp`;
- `speculative.mode = "mtp"` is `--spec-type draft-mtp`.

So a row does not repeat them in `args`. A row without `slots` writes no `-np`: the server runs
its own count, as a v1 row without `-np` does. An option that the profile and `args` both state
is in the command twice, and the one in `args` comes later.

NInfer, FreeToken and vLLM do the same for the knobs they have an option for:

- the slots (`--max-concurrency`, `--max-running-requests`, `--max-num-seqs`);
- the context (their own `--max-context`, `--max-seq-len-override` and `--max-model-len`, from
  `context_per_slot`);
- `kv_pool` (legacy NInfer's `--kv-capacity`, which defaults to the ceiling; the current Linux
  build uses `auto` or an explicit byte budget in `--context-capacity` and refuses a numeric
  token pool);
- the KV type (`kv`, one type for both sides);
- `prefill_chunk`;
- `max_output_tokens`;
- and for NInfer speculative mode and depth, `reasoning` and `sampling`; on `reasoning`:
  - `preserve` is NInfer's `--preserve-thinking` when `true`;
  - vLLM's `reasoning.mode` is `--default-chat-template-kwargs '{"enable_thinking": true}'` or
    `false` for `on` and `off`, the keyword the chat templates of the Qwen3 family read, and
    `auto` writes nothing;
  - FreeToken's `ft serve` has no option for the thinking, so it has no reasoning field.

A `sampling.preset` is expanded first, into the sampling fields that the engine has an option for
and the profile does not state, and written as those options in their place. Strata and
PolyStrata write the typed knobs they have an option for, as the first options of the policy and
before the row's `args`:

- `slots` is `--batch`, the one option for the count, never the server's `--parallel` (a row that
  wrote `--slots` lifts to it). A count of one writes nothing: Strata runs one request at a time for
  zero and for one, and PolyStrata would run `--batch 1` as a batch of one with a sequence (and the
  memory) of its own, so state `slots` only for two or more.
- `speculative.depth` is `--spec` for Strata (`--spec-min-p` is `speculative.p_min`, Strata only)
  and `--window` for PolyStrata, where it counts the tokens that go through the model together, the
  known one included: `depth = 4` is three guesses, and `1` is none. `speculative.model` is
  PolyStrata's `--draft-model`.
- `context_per_slot` is the memory of one request, and so the context of the row: both engines
  write it as `--max-context` themselves (the option stays refused in every source), and every
  request of a batch gets all of it. It is the figure the window's Memory slider moves.
  - A figure past the 262144 positions the Strata model was trained on needs `rope` next to it
    (`rope.scaling = "yarn"`, `rope.scale` and `rope.original_context = 262144`, which are
    `--rope-scaling yarn`, `--rope-scale` and `--yarn-orig-ctx 262144`). Without them the engine
    runs the longer context unscaled.
  - A row that states `yarn` and no `rope.original_context` starts from the original context the
    file's header states (`<arch>.rope.scaling.original_context_length`), else from the 262144
    Strata compiles in, not from the file's context length as llama.cpp does.
  - The Memory slider writes them itself, for a model of [the context
    table](#the-context-table) only, and takes them out again when it goes back to the length the
    model's file states, from a row whose rope words are the slider's own. For any other model
    they are written by hand (`ib profile set` takes the three fields), and its slider ends at
    the ceiling those words give it, else at the file's length.
- `reasoning.mode` is the thinking level `--reasoning-effort`, which the server uses for a request
  that names none (an app asks for its own level in each request, and that wins): `off` is the
  engine's `none`, and `low`, `medium`, `high` and `xhigh` are carried as they are.
  - `on` and `auto` name no level and are refused with the other values the option does not take.
  - Neither engine has a thinking budget (`reasoning.budget`) or the `preserve` switch.
- `kv` is Strata's `--kv` (one type for both sides, and `int8` is the type it is qualified with);
  PolyStrata has no KV option. `kv_resident` is Strata's `--kv-resident`.
- `max_output_tokens` and `kv_resident` follow the memory. The engine refuses a reply length that
  is not below the memory and a resident window that is not within it, so a row whose memory
  moves (the window's Memory slider) would be refused at every size below its figures. The
  profile keeps the figure the row states and the command carries `min(figure, the largest the
  engine takes for this memory)`: `max_output_tokens = 131072` at a memory of 16384 is
  `--default-max-tokens 16383`, and `kv_resident = 32768` is `--kv-resident 16384`.
  - A figure the row leaves out is never written: the engine's own default applies. Only a typed
    figure is lowered.
  - The same option in `args` is judged as written, and a memory below it is refused with the
    engine's words; move the figure into the profile
    (`ib profile set KEY max_output_tokens=131072`) and the row holds at every memory. The
    window shows a lowered figure beside the memory slider, as following the memory.
- `sampling.temperature`, `top_p`, `top_k` (and PolyStrata's `min_p`) are the options of those
  names, `max_output_tokens` is `--default-max-tokens`, `prefill_chunk` is `--prefill` (PolyStrata:
  `--prompt-batch`) and Strata's `rope` is its three rope options (`off` is `none`).

Strata keeps hoisting `--expert-profile-kind` and its vision paths out of the policy, and
`--tokenizer` stays derived from `--pack`. Its picture reader stays the row's own `--vision` in
`args`: `vision.projector = "auto"` states nothing there and `"off"` contradicts the flag, so the
window shows whether the flag is there and sends a person to the Expert view to change it.

**What is refused when the catalog loads.** A row whose profile cannot launch on its backend is an
error of the file, naming the model, the backend and the knob, and a reload keeps the catalog it
had:

- a knob the backend has no option for. A `vision.projector = "auto"`, a table with nothing in it
  and a `kv_pool` equal to `context_per_slot` state nothing:
  - llama.cpp: a `kv_pool` other than `context_per_slot`;
  - NInfer, FreeToken and vLLM: `rope`, `placement`, and the sampling, reasoning and speculative
    fields they have no flag for, and `sampling.preset` for vLLM and FreeToken;
  - Strata and PolyStrata: `placement`, `reasoning.budget` and `reasoning.preserve`
    (`reasoning.mode` is the effort level above), `speculative.mode`, a `kv_pool` other than
    `context_per_slot`, PolyStrata's `kv`, `kv_resident` and `rope`.
- a `sampling.preset` that is not one of the names above or that states a value the backend has no
  option for and that is not the neutral one of its field;
- a value it has no spelling for (`unlimited` for NInfer's or FreeToken's token counts);
- a pair of KV types for a backend that takes one;
- and `vision.projector = "off"` for a backend with no option that loads a projector, or next to
  the option that does in `args` (`--mmproj` for llama.cpp, `--vision` for Strata and NInfer; a
  `--vision` that a preset or a request adds is that request's word and wins);
- a typed value outside what the option that writes it takes (NInfer's `top_k` is a whole number
  from 0 to 20, a temperature for llama.cpp from 0 to 2, a Strata count of slots from 0 to 8: the
  error names the model, the knob, the value and what the option takes; the arguments in `args`
  are not judged);
- and a profile that breaks a rule of its backend, such as a quantised V cache (`kv`) next to
  `-fa off` in `args`, which llama.cpp refuses to start with, or NInfer's
  `speculative.mode = "mtp"` without `speculative.depth` (its `--spec` needs `--draft-tokens`).

The same combination written only in `args` is not refused.

**A typed knob ranks where the raw option it replaces ranked.** The profile writes the same
options as the raw tail, so a raw option for the same setting is still in the command and the
engine takes the later one; the launch plan names it as a note ("the raw one comes later in the
command").

The context ceiling is the exception that follows the adapter's rules: for NInfer a
`--max-context` of the request, then the preset's, then the row's own, outranks `context_per_slot`;
for vLLM a `--max-model-len` of the row or the request outranks a context option of the preset,
which outranks `context_per_slot`.

FreeToken and vLLM read a raw option written as an unambiguous abbreviation
(`--max-running` for `--max-running-requests`) the way their argument parser does, and report an
ambiguous one (`--max`) as a note, leaving it as written. NInfer loads a projector only with
`--vision`: `vision.projector = "auto"` writes no `--vision` (turn it on with `--vision` in
`args`), and `"off"` says what is so without it and contradicts a `--vision` in `args`.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `context_per_slot` | integer | no | none | Tokens one slot holds; the per-request ceiling where slots share a pool, and the context of each request of Strata and PolyStrata, which write it as `--max-context`. See above for how it becomes `context`. |
| `slots` | integer | no | 1 when the context is worked out | How many requests the server runs at once; at least 1. |
| `slot_policy` | string | no | by backend | How the slots share the context: `split_evenly` (one total, divided), `shared_pool` (one pool, each slot may grow to the ceiling) or `replicated` (every slot gets the whole context, so memory grows with the slots). A policy the backend cannot do is refused. |
| `kv_pool` | integer or string | no | the ceiling | Tokens of the shared pool, or `"auto"`; nothing else. Unset means `context_per_slot`, never that figure times `slots`. Meant for `shared_pool`. |
| `placement` | table | no | none | Where weights and experts live; see [`[models.profile.placement]`](#modelsprofileplacement). |
| `kv` | string or table | no | none | The KV-cache type: one string for K and V together (`"int8"`), or a table `{ k = "q8_0", v = "turbo4" }` with either key left out. Detail below |
| `speculative` | table | no | none | Speculative decoding; see [`[models.profile.speculative]`](#modelsprofilespeculative). |
| `reasoning` | table | no | none | Whether the model reasons first; see [`[models.profile.reasoning]`](#modelsprofilereasoning). |
| `sampling` | table | no | none | The server's sampling defaults; see [`[models.profile.sampling]`](#modelsprofilesampling). |
| `vision` | table | no | none | The vision projector switch; see [`[models.profile.vision]`](#modelsprofilevision). |
| `max_output_tokens` | integer or string | no | none | Most tokens of a reply when the request names none: a count, `"unlimited"`, or the backend's own value as written (llama.cpp takes `-1` and `-2`, written as numbers). Strata and PolyStrata bound it by the memory (below it) and lower a figure at or above it to the bound when the launch is rendered, so the figure of a row holds at every memory; a row that leaves it out gets the engine's own default. |
| `kv_resident` | integer | no | none | Tokens of the KV cache kept in GPU memory while the rest streams to system memory (Strata's `--kv-resident`; no other engine has it). It is at most the memory, and a figure above it is lowered to the memory when the launch is rendered; a row that leaves it out keeps the whole cache in GPU memory, which is the engine's own default. |
| `prefill_chunk` | integer | no | none | Prompt tokens one scheduling step takes in. |
| `rope` | table | no | none | Context extension; see [`[models.profile.rope]`](#modelsprofilerope). |

Detail of the longer `Meaning` cells, one per row:

- `kv`:
  - The values are the backend's own words; the build decides which exist.
  - These are what the memory estimate sizes the KV cache by, over the dimensions of the model
    file (its layers, key/value heads and head sizes, where it states them; otherwise 16 KiB a
    token at f16, the calibration of one measured model).
  - A type is counted by its block as the engine lays it out (q8_0 34 bytes of 32 values, q4_0 18
    of 32, the `turbo*` types of a TurboQuant build 34, 50 and 66 of 128, f16 2 of 1), K and V
    apart, and the words are matched exactly as the engine matches them.
  - **A word the engine's table does not name (`Q8_0`, `auto`, a fork's own type) leaves the
    cache, and with it the estimate, unknown**; it is never counted as f16.
  - The TurboQuant types pad a head to a multiple of 128, raise the key side to q8_0 at a
    grouped-query ratio of 6 or more, and cache the edge layers of a `turbo2` value cache at
    q8_0; these need the model file, so a turbo cache over a file the daemon could not read is
    unknown.
  - MLA models are not modelled; a hybrid-attention model's cache is sized over the layers its
    `full_attention_interval` says attend, beside the fixed state per slot that its
    `ssm.conv_kernel` / `ssm.state_size` / `ssm.group_count` / `ssm.inner_size` state: see
    [control-api.md](control-api.md#offloading-and-the-vram-estimate-in-the-model-rows).

#### `[models.profile.placement]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `mode` | string | no | none | `fit` (the server fits the model to memory itself) or `manual` (the keys below place it). |
| `gpu_layers` | integer or string | no | none | Layers on the GPU: a count (without quotes), `"auto"`, `"all"`, or the backend's own word. |
| `moe_experts_in_ram` | integer or string | no | none | How many layers keep their experts in system memory, or `"all"`; nothing else. |
| `offload_rules` | string list | no | empty | Tensor-to-buffer rules (`blk.0.ffn=CPU`) in the order they apply. |

#### `[models.profile.speculative]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `mode` | string | no | none | `off`, `mtp`, `draft`, `ngram`, or the backend's own value as written (a comma list such as `draft-mtp,ngram-mod` is one). |
| `depth` | integer | no | none | Tokens drafted per step. |
| `depth_min` | integer | no | none | Fewest tokens drafted per step. |
| `p_min` | decimal text | no | none | Smallest draft probability still proposed. |
| `model` | string | no | none | The draft model, a path. `${model_dir}` and `${config_dir}` in it expand when the catalog loads, as they do in `args`, for every backend; the file keeps the placeholder. |
| `ngram_match` | integer | no | none | N-gram length matched. |
| `ngram_min` | integer | no | none | Fewest tokens an n-gram draft proposes. |
| `ngram_max` | integer | no | none | Most tokens an n-gram draft proposes. |

#### `[models.profile.reasoning]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `mode` | string | no | none | `auto`, `on`, `off`, or the backend's own value as written (an effort level such as `high`). A request that sets `enable_thinking` in llama.cpp's `--chat-template-kwargs` overrides it: the typed value is then not written. Strata and PolyStrata take a level only: `off`, `low`, `medium`, `high` or `xhigh` (`--reasoning-effort`, the default of a request that names no level). |
| `budget` | integer or string | no | none | Most tokens of thinking: a count (`0` ends it at once), `"unlimited"`, or the backend's own value as written (`-1` is a number, not text). |
| `preserve` | boolean | no | none | Whether the thinking of earlier turns stays in the history of the next one. One knob with several spellings. Detail below |

Detail of the longer `Meaning` cells, one per row:

- `preserve`:
  - One knob with several spellings: llama.cpp's `--reasoning-preserve` (`true`) and
    `--no-reasoning-preserve` (`false`), NInfer's `--preserve-thinking` (`true`; `false` writes
    nothing, it is NInfer's default), and the `preserve_thinking` key of llama.cpp's
    `--chat-template-kwargs`.
  - The runtime-mode tables all write the key, and the `qwen38` table writes the flag with it
    (there the two always say the same); the `qwen` and `qwen40b` tables write the key alone,
    with the value their own row fixes.
  - A row that states the key in `args` cannot have the flag lifted into `reasoning.preserve` by
    an edit: the later of the two would win, so edit `args`.
  - A launch request that states the key or carries the flag overrides it; an applied runtime
    mode (`ib mode`) is such a request (the `qwen38` table and `manual` write the flag and the
    key, the `qwen` and `qwen40b` tables the key alone).
  - The request's arguments come last in the command: one that carries a flag takes the row's and
    the preset's flags out, and one that states the key leaves the typed value out, so the
    command carries the request's value alone.
  - A flag written in `args` is left as written. A backend with no such option refuses it.

#### `[models.profile.sampling]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `preset` | string | no | none | The name of a built-in set of sampling defaults, `<profile>-<mode>`. Detail below |
| `temperature` | decimal text | no | none | Sampling temperature. |
| `top_p` | decimal text | no | none | Nucleus sampling threshold. |
| `top_k` | decimal text | no | none | Candidates kept; a whole number may be written without quotes. |
| `min_p` | decimal text | no | none | Smallest relative probability kept. |
| `repeat_penalty` | decimal text | no | none | Repetition penalty. |
| `presence_penalty` | decimal text | no | none | Presence penalty. |
| `frequency_penalty` | decimal text | no | none | Frequency penalty. |

Detail of the longer `Meaning` cells, one per row:

- `preset`:
  - Taken from the tables of the runtime modes (`ib mode`): `qwen`, `qwen38` or `qwen40b` and
    `fast`, `coding`, `thinking`, `deep` or `instruct` (`qwen-coding`, `qwen38-deep`,
    `qwen40b-thinking`: fifteen names from the built-in tables).
  - A row whose `runtime_mode_profile` names a profile the catalog declares as data has that
    profile's names beside them, by the same construction: `card-deep` of
    `[runtime_mode_profiles.card]` (see
    [`[runtime_mode_profiles.<name>]`](#runtime_mode_profilesname)).
  - `qwen-thinking` is `temperature = "1.0"`, `top_k = "20"`, `top_p = "0.95"`, `min_p = "0.0"`,
    `repeat_penalty = "1.0"`, `presence_penalty = "1.5"` and `frequency_penalty = "0.0"`.
  - A key written next to it overrides that value and the others keep the preset's.
  - The names are not the launch presets of `[presets]`: they are never looked up there, and any
    other name is an error of the catalog that lists the names it has: the fifteen of the
    built-in tables, plus the rows of the profile this row names.
  - Only the sampling of the mode applies, not its reasoning.
  - The backend writes the fields it has an option for (NInfer has no repeat penalty; Strata has
    `temperature`, `top_p` and `top_k`, PolyStrata adds `min_p`).
  - A value of the preset that the backend has no option for is left out only when it states
    nothing (`min_p` 0, `repeat_penalty` 1, `presence_penalty` 0, `frequency_penalty` 0).
  - Any other is an error of the catalog that names the preset, the field and the backend, as
    the same field written in the row would be (Strata's `qwen-thinking` carries
    `presence_penalty = "1.5"`, so it is refused there, and `qwen-coding` is not).
  - A backend with no sampling option at all (vLLM, FreeToken) refuses the preset.

#### `[models.profile.vision]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `projector` | string | no | none | `auto` (a row `mmproj` is loaded, otherwise none) or `off`. The projector's path is the row key `mmproj`, not part of the profile. |

#### `[models.profile.rope]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `scaling` | string | no | none | `off`, `linear` or `yarn`. `off` is the explicit off; the adapter spells it the way its engine does. |
| `scale` | decimal text | no | none | The scaling factor; a whole number may be written without quotes. |
| `original_context` | integer | no | none | The context the model was trained on. |

### Adapter differences

Four keys of a model reach the server differently for each adapter. The tables
state what the adapter module in `src/backends/` does when it builds the launch
command. A launch request's own arguments are the ones a runtime mode (`ib mode`)
or the context probe adds; a `/switch` carries none.

The name the server reports (`alias`, `served_model_id`):

| Adapter | Passes | Reads `served_model_id` | Refuses |
| --- | --- | --- | --- |
| llama.cpp | `--alias` with the whole `alias` string, commas included | no | nothing |
| vLLM | `--served-model-name` followed by every alias, trimmed; skipped when the row's or the request's arguments set it | no | nothing |
| NInfer | `--model-id`: `served_model_id`, else the first non-empty alias | yes | a row without any alias; a blank `served_model_id` |
| FreeToken | `--served-model-name`: the same rule as NInfer | yes | the same |
| Strata, PolyStrata | `--served-model-name`: `served_model_id`, else the first alias | yes | a blank `served_model_id`; a blank first alias when no `served_model_id` is set |
| Basalt | `--alias` with the whole `alias` string, commas included | no | nothing |

The context (`context`):

| Adapter | Passes | Overridden by | A context of 0 |
| --- | --- | --- | --- |
| llama.cpp | `-c` | `-c`, `--ctx-size` or `--ctx_size` in the request's arguments, else the preset's; the same options are dropped from the row's arguments | passed on as `-c 0` |
| vLLM | `--max-model-len` | `--max-model-len` in the row's or the request's arguments, which then stands in place of the adapter's, also over a context option of the preset; else a context option (the llama.cpp spellings) in the preset, over the row's `context` | passed on |
| NInfer | `--max-context`, and the default of `--kv-capacity` on legacy builds | `--max-context` in the request's arguments, else the preset's, else the row's | refused, as is a value above the server's integer limit |
| FreeToken | `--max-seq-len-override` and `--num-tokens` | nothing: those options, `-c` and `--ctx-size` are refused in every argument source | passed on |
| Strata, PolyStrata | `--max-context` | nothing: `--max-context` is refused in every argument source | refused |
| Basalt | `--max-context` | nothing: `--max-context` is refused in every argument source | refused |

The arguments (`args` of the row, the preset and the request):

| Adapter | What reaches the server |
| --- | --- |
| llama.cpp | The row's, then the preset's, then the request's, rendered as written, then `-t` and `-tb` from the host's settings (else the physical cores) where none of the three carries them, then `--port` and `--slot-save-path` where none does. Detail below |
| vLLM | The row's, then the request's, both as written. Detail below |
| NInfer | The row's, then the preset's, then the request's, with `--max-context` and `--kv-capacity` removed. Detail below |
| FreeToken | The row's, then the preset's, then the request's, after the options the adapter adds (and `--gpu <index>` when the overlay names a GPU and no source carries `--gpu`). `--model`, `--model-path`, `--host`, `--port`, `--served-model-name`, `--max-seq-len-override`, `--num-tokens` (an unambiguous abbreviation counts), `--shell-mode` and llama.cpp-only options are refused anywhere. |
| Strata | Only the options listed in [Strata models](#strata-models), from all three sources. Any other option is refused. |
| PolyStrata | Only the policy options the adapter lists (`VALUE_OPTIONS` and `FLAG_OPTIONS` in its module; see [PolyStrata models](#polystrata-models)), from all three sources. Any other option is refused. |
| Basalt | The row's, then the preset's, then the request's, after what the adapter writes itself (see [Basalt models](#basalt-models)), which includes `--gpu <index>` when the overlay names a card and no source carries `--gpu`, and `--vram-reserve-mib 2717` where none states a reserve. The options the adapter writes and llama.cpp's spellings of them are refused anywhere. |

Detail of the longer cells, one per row:

- llama.cpp:
  - Context options are dropped from all three, and the one context the adapter chose is written
    first.
  - When the preset has arguments, the row's `-n`, `--predict`, `--n-predict`, `-b`,
    `--batch-size`, `-ub` and `--ubatch-size` are dropped too, so the preset's win, even when the
    preset sets none of them.
  - Of `--reasoning`, `--reasoning-budget`, `--reasoning-budget-message`,
    `--chat-template-kwargs`, `--temp`, `--top-k`, `--top-p`, `--min-p`, `--repeat-penalty`,
    `--presence-penalty`, `--frequency-penalty`, `--dry-multiplier` and `--mirostat`, each one the
    request carries (a runtime mode sets them) is dropped from the row and the preset, and so are
    both `--reasoning-preserve` and `--no-reasoning-preserve` when the request carries either. The
    request's options win.
  - The adapter knows each of these drops as a note (see [llama.cpp knobs and
    builds](#llamacpp-knobs-and-builds)); none is printed.
- vLLM:
  - The preset's arguments are not passed on: only its context option is read.
  - Each other option of the preset is reported as a `note:` line on stderr by `ib dry-run`,
    `ib launch` and `ib doctor`, with its reason: ``note: preset `fast` argument
    `--tensor-parallel-size` is ignored by vLLM (set it in the row's `args`)``.
  - A context option that does not count is reported too, and says why: a second one, one whose
    value is not a number, or one the row or the request replaces with its own `--max-model-len`
    (or `--max_model_len`, which vLLM reads as the same option).
- NInfer:
  - The adapter writes the context and pool once.
  - The current Linux build takes a byte pool, `--context-capacity SIZE\|auto`, and maps the
    older output limit, thinking budget, draft head and logging options to its CLI.
  - A numeric legacy token pool and fork-specific n-gram, vision placement, RK cache types and
    headroom settings are refused.
  - Use `--memory-headroom SIZE` for an explicit startup allowance.
  - `--host`, `--port`, `--model-id`, `--request-log-jsonl` and llama.cpp-only options such as
    `-c`, `-b`, `-t` and `--alias` are refused anywhere.
  - The launch itself is unchanged.
  - **One argument is refused in all three sources**: a start argument that sets the thinking
    budget — `--thinking-token-budget`, `--thinking_token_budget`, or an unambiguous abbreviation
    of either — because vLLM reads `thinking_token_budget` on the request, where every client
    sends its own number, and a server that fixed it at the start would answer every request with
    one client's value (R-13).
  - The refusal names the source and the option as it was written: ``model option
    `--thinking-token-budget` sets the request field `thinking_token_budget`, which vLLM reads on
    the request``.
  - A mode's budget is not lost by this: llama.cpp states one at the start (`--reasoning-budget`,
    written by the mode's launch, R-7), and on vLLM the field is the client's to send, and the
    port forwards it (see [Control API: the model a request
    names](control-api.md#the-model-a-request-names)).
  - **`--gpu-memory-utilization` is the share of the card the row's fit verdict is judged
    against**: the row writes it, the adapter passes it through, and the daemon asks whether the
    launch's weights, cache, allowance and projector live inside `0.90` (the value the daemon
    assumes when the row states none) of the card it publishes.
  - `--cpu-offload-gb` of them, stated in whole GiB, stands in system memory, and the row reads
    `system_memory` when the card's share and the host both hold what they are given.
  - Neither option is a knob of Inference Brain: an unambiguous abbreviation of
    `--gpu-memory-utilization` is read by vLLM and left unread by the fit, which states no share
    it cannot read.
  - A `--tool-call-parser` of the row or the request whose token the model folder's tokenizer
    certainly lacks is refused as well (the paragraph on tool calling below says when).

Tool calling depends on the engine.

- llama.cpp answers a request that carries `tools` from the model's own chat template. A Mistral 5
  Nano file whose template lacks the `[THINK]` marks (some community editions) is started with
  `--chat-template` and the template llama.cpp ships for the model, unless the row names one.
- vLLM answers every such request with a 400 unless it was started with
  `--enable-auto-tool-choice` and a `--tool-call-parser`. The vLLM adapter adds both for a model
  family vLLM has a parser for — `qwen3-coder` → `qwen3_coder`, `llama3` / `llama-3` →
  `llama3_json`, `mistral` — read from the row's `architecture`, else from the name of its model
  (`model_ref`, then `file`).

A row or a request that carries either option itself gets no other, and a family the table does
not know (plain Qwen among them) gets none: pass the two options in the row's `args` then, with
the parser vLLM documents for the family
(`args = ["--enable-auto-tool-choice", "--tool-call-parser", "pythonic"]`).

The `mistral` parser needs `[TOOL_CALLS]` in the tokenizer. The Llama JSON parsers in
vLLM 0.34 accept bare JSON as well. The adapter recognizes this implementation from the
engine’s installed package. For a legacy or unidentified installation it retains the
`<|python_tag|>` check for `llama3_json` and `llama4_json`.

For a model served from a local folder, the adapter reads the folder's `tokenizer.json`
and `tokenizer_config.json` (each up to 64 MiB; nothing is started):

- It leaves its own parser out when the token is certainly missing (the row then starts
  without tool calling, like a family the table does not know).
- It refuses a `--tool-call-parser` the row or the request names whose token is certainly
  missing, before anything is stopped: ``model option `--tool-call-parser mistral` needs the
  token `[TOOL_CALLS]`, which this model's tokenizer does not have; vLLM would stop at its
  start`` (the window says it as `raw_tool_parser_token`).

A hub id vLLM fetches, a folder without `tokenizer.json`, a folder with Mistral's
`tekken.json`, and a row or request that names its own `--tokenizer` or
`--tokenizer-mode` are never judged; another parser is never judged either, and vLLM's
own words name it if it stops.

### llama.cpp knobs and builds

Inference Brain reads the meaning of the llama.cpp options below from a row's, a preset's and a
request's arguments, and renders none differently: the arguments reach `llama-server` as written, in
the order the catalog gives them, because rows write the same options in different orders. A
reading keeps the spelling it was written in (`0.80` stays `0.80`) and names the source that
stated it: the row, the preset or the request. An option that is not in the table has no reading and
is never refused. `llama-server` reads `_` for `-` in a long option; the readings look for the
hyphen spelling and for `--ctx_size`, so an option written with underscores is not read.

| Knob | Options read |
| --- | --- |
| Slots | `-c`, `--ctx-size`, `--ctx_size` (the total over the slots; the first one counts); `--parallel`, `-np`; `--kv-unified`, `-kvu` (reads `on`) and `--no-kv-unified`, `-no-kvu` (read `off`) |
| Placement | `-ngl`, `--gpu-layers`, `--n-gpu-layers`; `-fit`, `--fit`; `--n-cpu-moe`, `-ncmoe` and `-ot`, `--override-tensor` (every occurrence is a reading, in order); `--cpu-moe`, `-cmoe`; `--load-mode`, `-lm`; `--moe-expert-cache-size` |
| KV cache | `-ctk`, `--cache-type-k`; `-ctv`, `--cache-type-v` |
| Speculative decoding | `--spec-type` (every occurrence counts); `--spec-draft-n-max`, `--spec-draft-n-min`, `--spec-draft-p-min` (also `--draft-p-min`); `-md`, `--spec-draft-model`, `--model-draft`; `--spec-draft-type-k`, `-ctkd`, `--cache-type-k-draft`; `--spec-draft-type-v`, `-ctvd`, `--cache-type-v-draft`; `--spec-ngram-mod-n-match`, `--spec-ngram-mod-n-min`, `--spec-ngram-mod-n-max` |
| Reasoning | `--reasoning`, `-rea`; `--reasoning-budget`; `--reasoning-budget-message`; `--reasoning-format`; `--reasoning-preserve` (reads `on`) and `--no-reasoning-preserve` (reads `off`); `--chat-template-kwargs` (a JSON value, carried as written; every occurrence is a reading, since the server merges their keys); `--prefill-assistant` and `--no-prefill-assistant` |
| Sampling | `--temp`, `--temperature`, `--top-k`, `--top-p`, `--min-p`, `--repeat-penalty`, `--presence-penalty`, `--frequency-penalty`, `--dry-multiplier`, `--mirostat` |
| Vision | the row's `mmproj` (read as the path the command names, under `model_dir`) and `--mmproj`, `-mm`; `--mmproj-offload` and `--no-mmproj-offload` (read `on` and `off`). With no path there is no reading. `--no-mmproj`, `--no-mmproj-auto` and `--mmproj-auto` are not read: they only decide whether `-hf` downloads a projector, and the server loads any `--mmproj` path it is given. |
| Output length | `-n`, `--predict`, `--n-predict` |
| Prompt batch | `-b`, `--batch-size` (the logical batch); `-ub`, `--ubatch-size` (the physical one) |
| RoPE scaling | `--rope-scaling`, `--rope-scale`, `--yarn-orig-ctx` |

Of the options in the table, `--n-cpu-moe`, `-ot` and `--cpu-moe` make one ordered list of rules in
which the first rule that matches a tensor decides; each `--n-cpu-moe` adds the rules for its first
N layers, so the largest N counts and the readings are never summed.

Options upstream removed (`backends::llama_retired`) never reach the server, which would stop on
them as invalid arguments:

- `--no-mmap`, `--mmap`, `--mlock` and `--direct-io` are refused before anything is stopped,
  naming the `--load-mode` value that means the same (`none`, `mmap`, `mmap+mlock`, `dio`). No
  build the product installs or has qualified (`b11574`, `b11960`, `b12359`, `b12977`, `b13368`, `b13465`, `b13677`) has them.
- `--defrag-thold` (`-dt`) and its value are left out with a note: `b11960` read it and did
  nothing with it, `b12359` refuses it.

What the adapter drops is reported on the launch plan as a note, in this order: the context
options that do not count (each with its source: the row's, the preset's, the request's), the row's
`-n`, `-b` and `-ub` under a preset that has arguments, and the options a mode takes from the row
and the preset. They are not printed by `ib dry-run`, `ib launch` or `ib doctor`: only the notes
for a preset argument that vLLM ignores are output, and the others describe drops that have always
been silent. The launch itself is unchanged.

Some options need a feature of the build. The daemon reads three from the files of each `llama-cpp`
runtime after a catalog load, without starting `llama-server` (so no CUDA runtime is initialised
next to a model that serves). Each rule searches the program, followed through a symbolic link to
the real file, and the shared libraries beside it, because a build that links its libraries keeps
the names of its options and types in them and the program is a small launcher. The libraries are
named after the CMake targets `llama-common` (the option parser) and `ggml-base` (the types), as
each platform spells a shared library: `libllama-common.so`, `llama-common.dll`,
`libllama-common.dylib`, and `libggml-base.so`, `ggml-base.dll`, `libggml-base.dylib`.

| Feature | Needed by | Looked for | In |
| --- | --- | --- | --- |
| `kv-turbo` | `-ctk`, `-ctv`, `--spec-draft-type-k` and `--spec-draft-type-v` with `turbo2`, `turbo3` or `turbo4` (also the `_0` spellings) | `turbo3` | the program and the `ggml-base` and `llama-common` libraries |
| `load-mode` | `--load-mode`, `-lm` | `--load-mode` | the program and the `llama-common` library |
| `moe-expert-cache` | `--moe-expert-cache-size` | `--moe-expert-cache-size` | the program and the `llama-common` library |

A feature is present when a file has its text. It is absent only when a file read has `--ctx-size`,
a text only the option parser holds, and none has the feature's text: the options were read and
the feature is not among them.

Everything else is unknown, not absent: a program that cannot be read (it is missing, or a
directory, or a bare name `PATH` does not find), a library that exists and cannot be read, and a
layout the rule does not know (a wrapper script, a distribution that keeps the libraries
elsewhere), where no file read has the option parser.

A reading that needs a feature is never refused for lacking it, and the command is the same bytes
whatever the build has: the plan lists the reading as unverified, with the feature and whether the
build was read and lacks it or could not be read. A program that is replaced is read again, and so
is a library that changes behind a launcher that does not.

The text was checked against the TurboQuant build of this host (`llama-cpp` runtime):
`libggml-base.so` has `turbo3`, `libllama-common.so` has `--load-mode` and `--ctx-size`, and
nothing has `--moe-expert-cache-size`. That option belongs to two fork runtimes that are not
installed on this host, so its text is unverified. A build is not named after its fork; its files
say what it can do.

### `env` and credentials

`env` entries are `KEY=VALUE`. `KEY` is not empty and holds only ASCII letters,
digits and `_`; the first `=` ends it. The entries are added to the backend
process's environment when it is spawned, over the daemon's own.

Keep secrets out of the catalog. A value of the form `@credential:NAME` is
replaced at spawn time with the secret stored under `NAME` in the operating
system's credential store; any other value is used as written. Every start of a
backend does this, whoever starts it: the daemon (the model, the approval
sidecar and a restart), a context probe case, and `ib launch`.

A restart of the launch that is, or was just, running reuses the secret that
launch read and asks the store nothing: the reload at the end of a GPU lease,
the wake from sleep, the context probe that restores the model, and the
approval sidecar that comes back.

Every other start reads the store again: `/restart`, `/switch`, `/mode`,
`/fallback` and `/stop`'s fallback, the first start of a model or of the
sidecar, and any start after a catalog reload, after `/unload`, after the
model stayed stopped following an unexpected exit, or after a recovery whose
fallback could not start.

A credential you change, replace or delete in the store is therefore not seen
by the restarts above: it takes effect at the next fresh read, so rotate it
and then restart the model, or reload the catalog, to put the new value into
the process.

`ib dry-run` (also with `--effective`) prints the command as written, marker
included, and reads no credential.

- `NAME` is ASCII letters, digits, `.`, `_` and `-`, at most 128 bytes, and not
  only dots.
- On Linux the store is the Secret Service keyring, read through `secret-tool`
  (package `libsecret-tools` on most distributions) with the keyring unlocked.
  Store a secret with
  `secret-tool store --label='Inference Brain credential' service inference-brain name NAME`.
- On Windows the store is Credential Manager, which limits a secret to 2,560
  bytes.
- A missing, empty or unreadable credential fails that launch; the error names
  the credential, not its value. A switch, restart, mode change or fallback reads
  its credentials before the running model stops, so it is refused and the
  running model keeps serving; `POST /stop` is the exception (see
  [lifecycle mutations](control-api.md#lifecycle-mutations)). The desktop GUI can
  store and remove credentials.
- On Linux the reads of one start share a budget of 10 seconds. A locked
  keyring waits for its owner at an unlock prompt; past the budget `secret-tool`
  is killed and the launch fails with an error that names the credential.
  Unlock the keyring and start again. Storing and removing a credential from the
  desktop GUI get 120 seconds, since a person types the password of the unlock
  prompt, and hold no lock meanwhile.

```toml
env = ["HF_TOKEN=@credential:hf-token", "CUDA_DEVICE_ORDER=PCI_BUS_ID"]
```

The desktop product's model client reads one credential of its own, by a name no file states:
`huggingface-token`. (A catalog `env` entry may name any credential, `hf-token` above included:
that one is for a backend's process, and the two are not the same.)

The model client's credential is optional, and it is the only way to read a **gated** repository:
a repository that serves its files only to an account it approved answers 401, and the client says
so and names this credential.

Store it the same way as any other (`secret-tool store --label='Inference Brain credential'
service inference-brain name huggingface-token`, or the desktop app's credentials screen), keep it
out of every file, and know that the client sends it **only** as `Authorization: Bearer` to
`https://huggingface.co` itself, never to the CDN a download is redirected to (see
[model downloads](operation.md#model-downloads-from-hugging-face)).

It is read in the product process, never in the window, and it reaches no event, log, error,
answer, job message, store, URL, export or screenshot: a hub that echoes the request header into
its refusal is answered with `[token]` in the words.

A keyring that **cannot be asked** (locked, refused) is not read as "there is no token": a public
search or download goes ahead without it and says so, and a gated repository stops with the
store's own words.

Nothing in a catalog, an overlay, `app.toml` or `tui.toml` names a Hugging Face token, and there
is no key for one.

### Legacy keys

`llama_cpp_dir`, `vllm_bin` and `ninfer_bin` in `[settings]`, and `llama_cpp_dir`
in a `[[models]]` entry, are accepted so that a catalog from before `[backends]`
existed still loads. A new catalog should not use them.

- `llama_cpp_dir` declares the runtime `llama-cpp` with the program
  `<dir>/build/bin/llama-server`; `vllm_bin` declares `vllm`; `ninfer_bin`
  declares `ninfer`. A `[backends.<id>]` entry with the same ID wins.
- With `llama_cpp_dir` set, the runtimes `vllm` and `ninfer` also exist as the
  bare commands `vllm` and `ninfer-serve`, looked up on `PATH`.
- A model's own `llama_cpp_dir` (llama.cpp models only) gives that model a
  private runtime. It cannot be combined with `backend_runtime`.

### The local overlay

`inference-brain.local.toml` (or the file `INFERENCE_BRAIN_LOCAL_CONFIG` names)
sets machine paths and host settings and nothing else. It accepts only the keys below, all
optional, and refuses any other key. A `[backends.<id>]` table must name a
runtime the catalog declares and must set at least one of its two keys.

`[settings]` keys of the overlay:

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `model_dir` | path | no | the catalog's | Replaces `[settings].model_dir`. |
| `prompt_cache_dir` | path | no | the catalog's | Replaces `[settings].prompt_cache_dir`. |
| `prompt_cache_stage_dir` | path | no | the catalog's | Replaces `[settings].prompt_cache_stage_dir`. |
| `gpu` | integer, at least 0 | no | unset | The GPU index FreeToken runs on. Detail below |
| `threads` | integer, at least 1 | no | one per physical core | The threads llama.cpp generates with. Detail below |
| `threads_batch` | integer, at least 1 | no | `threads` | The threads llama.cpp processes a prompt with: its launch gets `-tb <threads_batch>`, unless the row, the preset or the request already carries `-tb` or `--threads-batch`. Unset, it is the value of `threads` (or the physical cores). With only `threads_batch` set and no answer about the cores, it stands for both options. The same notes as `threads` apply. |
| `backend_memory_high_mib` | integer, at least 1 | no | unset | The `MemoryHigh` of the systemd scope each backend runs in (Linux with a systemd user manager), in MiB. Detail below |

Detail of the longer `Meaning` cells, one per row:

- `gpu`:
  - Its launch gets `--gpu <index>` right after the context, unless the row, the preset or the
    request already carries `--gpu` (a raw `--gpu` stays as written, also when it is an
    abbreviation `argparse` accepts, such as `--gp`).
  - The index is the one `nvidia-smi` prints, or the position among the GPUs in
    `CUDA_VISIBLE_DEVICES` when that is set (in the daemon's environment or in the row's `env`).
  - Setting or changing it gives the FreeToken rows a new speed-history profile, because `--gpu`
    is part of the launch the profile id is taken from; unset keeps the ids they had.
  - No other backend reads it, and the catalog and the environment cannot set it: it is a fact of
    this machine.
- `threads`:
  - Its launch gets `-t <threads>`, unless the row, the preset or the request already carries
    `-t` or `--threads`.
  - Unset, the adapter takes the number of physical CPU cores of this machine (cores, not hardware
    threads; read from `sysfs` on Linux), and where the machine does not say, as on Windows and
    macOS, it adds no `-t`: set the key there.
  - Setting or changing it (or the cores of the machine, while it is unset) gives the llama.cpp
    rows a new speed-history profile and a new prompt-cache identity, because `-t` is part of the
    launch both are taken from; a machine that pins the old fixed value (`threads = 15`) keeps the
    ids it had.
  - No other backend reads it, and the catalog and the environment cannot set it: it is a fact of
    this machine.
- `backend_memory_high_mib`:
  - Above it the kernel throttles the backend and reclaims from it first, which makes it the
    cgroup that `systemd-oomd` ranks highest by swap use and reclaim, instead of letting the
    machine run out of memory.
  - Unset sets no level, and there is no default: a level below the model's resident size makes
    the engine very slow.
  - It applies to every backend the daemon starts for serving, the approval sidecar included, and
    to nothing where no scope is made; the backends of a context probe get none, and a change
    takes effect for the next backend started.
  - See the worked example in [Backends in their own systemd
    scope](operation.md#memoryhigh-the-lever-you-control).
  - The catalog and the environment cannot set it: it is a fact of this machine.

`[backends.<id>]` keys of the overlay:

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `program` | path | no | the catalog's | Replaces the runtime's `program`. |
| `runtime_dir` | path | no | the catalog's | Replaces the runtime's `runtime_dir`. |

## Tray app and dashboard settings

Two small files hold the per-user settings of the tray app and the terminal
dashboard. Neither is part of the catalog and neither is committed.

### `app.toml`

`$XDG_CONFIG_HOME/inference-brain/app.toml` (default
`~/.config/inference-brain/app.toml`; on Windows
`%LOCALAPPDATA%\inference-brain\app.toml`; `ib app --app-config PATH` chooses
another). It holds the paths the tray app starts its daemon with. A missing file
means the defaults below; a present file keeps the defaults for the keys it
leaves out. An unknown key is an error, and the app writes the whole file when
you change a setting in its menu. `scripts/install-app.sh` creates it when it is
absent.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `config` | path | no | `inference-brain.models.toml` in the directory the app started in; the desktop window, when none is there, the one beside `app.toml`, and an installed desktop window always the one beside `app.toml` | The catalog the daemon loads. A relative path is taken below `workdir`, where the daemon is started; the tray app and the desktop window resolve it the same way. The desktop window's first run pins the catalog it made (see below) here. `ib` reads a `config` the file names itself, as the catalog of a command that has no `--config`, no `INFERENCE_BRAIN_CONFIG` and no `inference-brain.models.toml` in its current directory ([which catalog a command reads](operation.md#which-catalog-a-command-reads)); the default shown is no pin. |
| `workdir` | path | no | the directory the app started in; the desktop window, for a catalog beside `app.toml`, the directory that holds `app.toml` | Working directory of the daemon; the local overlay is looked up beside the catalog. |
| `log_dir` | path | no | `INFERENCE_BRAIN_LOG_DIR`, else `logs` in the state directory (Windows: `%LOCALAPPDATA%\InferenceBrain\logs`) | Where the daemon writes logs, the desktop shell its own `desktop.log` (and `desktop.log.1`, the file before it), and the app the standard error of the daemon it starts, `daemon-start.log` (and `daemon-start.log.1`; see [operation](operation.md)), and the daemon the words it leaves when it ends on an error after it served, `daemon-last-words.txt`. |
| `last_model_file` | path | no | `INFERENCE_BRAIN_LAST_MODEL_FILE`, else `last-model` in the cache directory (Windows: `%LOCALAPPDATA%\InferenceBrain\last-model`) | File that remembers the last model key. |
| `socket` | path | no | `INFERENCE_BRAIN_SOCKET`, else the default control socket | Control socket of the app's daemon, at most 107 bytes long on Linux. Detail below |
| `path_prepend` | path list | no | empty | Directories put in front of the inherited `PATH` for the daemon, for example a CUDA toolkit. |
| `terminal` | string list | no | `["kitty", "-e"]` (Windows: `["wt.exe"]`) | Terminal command the tray uses for the dashboard and settings windows; the command to run is appended. `$TERMINAL` overrides it. |
| `autostart` | boolean | no | `true` | Whether `ib app --autostart` and `inference-brain --autostart`, the login entries, start the app. Detail below |

Detail of the longer `Meaning` cells, one per row:

- `socket`:
  - At most 107 bytes long on Linux (the address of a Unix socket holds no
    more; 103 on macOS and the BSDs): a longer path is refused before a daemon
    is started, with the limit named.
  - The old shared default `/tmp/inference-brain/control.sock`, which an older
    `scripts/install-app.sh` wrote here, is read as the default; the file is
    not rewritten.
  - The app leaves the key out when it writes a file and its socket is that
    default: only a socket you named is written down, so the file keeps
    following the session it is read in.
- `autostart`:
  - The "Start at login" toggle of the tray and of the desktop window both set
    it and write the entry.
  - On Windows the entry is the value `InferenceBrain` under
    `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
    (`"<install folder>\inference-brain.exe" --autostart`; no file, no marker
    line, and "on" while the value exists).
  - On Linux the entry is the desktop entry
    `$XDG_CONFIG_HOME/autostart/io.github.mgeldi.inference-brain.desktop`,
    which carries `X-Inference-Brain-Managed=true` and is the only file at
    that name Inference Brain rewrites or removes; they take it away when the
    setting is turned off.
  - While it is `true` a tray app or a window that owns its daemon writes the
    entry at its start when it is missing or stale, from an installed copy
    only (never from a build folder), and shows "Start at login" as on only
    while the entry is in place (see [Start at login](operation.md#start-at-login)).

The desktop window edits a catalog and makes none of its own accord. `config` names the catalog of
a daemon this window starts, and it is the catalog the window edits when no daemon answers.

When `app.toml` names none, the window looks for it beside `app.toml` (for example
`~/.config/inference-brain/inference-brain.models.toml`), or, when none is there, in the directory
the app started in if that holds a catalog from an earlier run; and it never makes one in the
directory the app was started from. An installed window (a program outside a build's `target`
folder, not started by Cargo) skips the directory it was started in: the catalog there is the
command line's (`ib` reads `./inference-brain.models.toml`), and a window opened from a checkout
would otherwise run that one instead of its own.

A first run, or a `config` that names a file that is not there (a mistyped path), is a state the
window reports: the product snapshot's `catalog_state` is `missing` with the path the catalog would
have, and no catalog, placeholder or directory is made for it. No daemon runs then, and the window
says so (`connection` is `gone`, with no warning banner: nothing was lost).

The daemon is not started while the file is missing or holds no model, because it cannot load
either, and every action that rewrites the catalog is refused until the file exists, with one
exception: the setup's first write. Installing or adopting an engine makes the starter catalog
(`schema = 2`, no model) at that path when no daemon is in the way, never over a file that is
there, and writes `config` and `workdir` into `app.toml` (replaced whole, atomically), so every
later launch, from any directory, and the tray app use the same catalog.

The daemon can load the catalog once it holds a model:

- a launch on a catalog with no model opens the setup again and starts no daemon;
- a start or restart of the daemon is refused with words for the setup;
- the first start of a model, and the first model the catalog holds, start the idle one on it
  ([Operation](operation.md#the-first-run)).

A daemon that already answers on the socket names the catalog it runs: `GET /status` carries
`configuration.catalog_path` ([Control API](control-api.md#the-catalog-the-daemon-runs-on)), and the
window binds its product service to **that** file, so a window that attached to a daemon it did not
start edits that daemon's catalog and never a file of its own data root. The binding
follows the daemon: every status the window's poll reads is settled into it, so a daemon that is
reloaded or replaced onto another file is followed within one poll, and the snapshot, the preview, the
export, the preflight and the validation of a role all read the new file. The door of every write
asks the daemon once more, because a poll can be seconds old.

What a write does:

- It is written to the file the daemon names and to no other. A path from the daemon is used only
  when it is absolute and has no `.` or `..` part; a relative or dotted path is refused and is never
  resolved against the window's own directory.
- A change made for the file the window was showing is refused, and written to neither file, when the
  daemon names another file by the time it is made ("the daemon runs … now"); the window then shows the
  new file. A change that is already queued is pinned to the file its door saw, and is refused the same
  way if the daemon moved, or the file was replaced or edited, before it wrote.
- The file is rewritten where it lives: a symlink to it stays a symlink, and the file keeps the mode
  its owner gave it. A catalog that belongs to another user, or that this user cannot open for writing,
  is refused at the door.
- A role (`SetRole`, `ClearRole`) is written to the [user catalog](#user-catalog) the daemon names in
  `configuration.user_catalog_path`, which is not the file this window's own environment would name
  when the daemon runs as another user or with another environment. A daemon that names no user
  catalog gets no role edit from the window.

A daemon that names no catalog — one from before the status named its catalog, whose status carries no `configuration` — is
not guessed at: the window refuses the catalog write ("does not say which catalog it runs") rather than
editing a file the running daemon may never read. A daemon that answers with `catalog_path: null` runs
without a catalog file, and a daemon that has gone since the window attached to it is not one that
names nothing: each is refused in its own words. Update that daemon, or stop it and let the window start
its own, to edit a catalog from here; reads, the controls and the gateway token are not affected.

### `ui.toml`

`$XDG_CONFIG_HOME/inference-brain/ui.toml`, beside `app.toml`: the same
directory, the same file name in every session. The desktop shell owns it
(`inference_brain::desktop`): it reads the file at start and writes it whole on
every change, through the atomic private write — 0600 in a 0700 directory, and a
reader never sees a half-written file. The tray app and the terminal dashboard
keep their settings in their own files; `ui.toml` is what the window and the tray
agree on, so the language of a notice is the language of the window.

Reading never fails the window. A missing file is the first run: the defaults
below, in silence. A file that cannot be used at all — no permission, not UTF-8,
not TOML — is answered with the defaults, one line on stderr and a notice, and the
next change replaces it. A directory in its place is answered the same way but is
not replaced: the window runs on the defaults and says so with the same notice, and
a change fails with an error instead of writing; the directory is left alone.

A file that reads is taken key by key: a
word this build does not know, or a value of the wrong type, is the default of that
key only, so a theme word of a newer build does not reset the setup wizard. A key
this build does not know is left alone, and every write puts it back: a key of a
newer build survives in the file. A key the file leaves out takes its default.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `language` | string | no | `auto` | `auto` (the language of the session: its locale, on Windows the display language, read by the desktop shell and handed to the window, so the window, the tray and the shell agree), `en` or `de`. Words in any case; a word this build does not know is not a refusal, it is the default of this key. The tray app (`ib app`) reads this key too, at every poll, for the language of its menu, tooltip and notifications ([operation](operation.md#tray-app)). |
| `theme` | string | no | `system` | `system` (the desktop's own light/dark setting), `dark` or `light`. Any case; an unknown word is the default of this key. |
| `contrast` | string | no | `normal` | `normal` or `high`, for the text on the surfaces. Any case; an unknown word is the default of this key. |
| `mode` | string | no | `simple` | `simple` (everyday words first, the term in parentheses) or `expert`. One choice for the whole app, never per model. Any case; an unknown word is the default of this key. |
| `models_view` | string | no | `cards` | `cards` or `list`, for the model inventory. Any case; an unknown word is the default of this key. |
| `models_sort` | string | no | `recommended` | The order of the model inventory: `recommended`, `fit`, `decode`, `prompt`, `name`, `size` or `newest` / `oldest`. Detail below |
| `ui_size` | string | no | `standard` | How large the window draws: `compact` (90 %), `standard` (100 %) or `large` (125 %). Detail below |
| `reduced_motion` | boolean | no | `false` | `true` turns off transitions and the ticking of charts; `false` leaves the motion to the desktop's own `prefers-reduced-motion` setting. |
| `wizard_done` | boolean | no | `false` | `true` once the setup wizard has been through; the window opens on the inventory. |
| `energy_price` | number | no | none | Read once, to hand an older price over to the background service. Detail below |
| `energy_currency` | string | no | `EUR` | Read once, with `energy_price`, and removed with it: the currency of the price the window hands over. Three letters, an ISO 4217 code in shape (the code itself is not checked). Read in any case; anything else is the default of this key. A currency with no price is not kept in the file. |

Detail of the longer `Meaning` cells, one per row:

- `models_sort`, the order of the model inventory:
  - `recommended` (the models that run well on this PC first): the daemon's
    verdict `gpu`, or `system_memory` with enough free system memory, and at
    least 15 tokens per second, measured of this model's history or, without a
    measurement, the row's `speed_tier`.
  - Then within `recommended`, the most **total** parameters first
    (`total_parameters_b` of the row, else the catalog's `active_parameters_b`,
    else 0); among the rows of one model file the larger context first, then
    the faster measured decode; the rest as `fit` orders them.
  - `fit` (the verdict the daemon judged, best first; within a verdict the most
    total parameters first, then the larger file, then the name).
  - `decode` and `prompt` (the average decode or prompt speed measured on this
    PC, fastest first; a model without a measurement after every measured one,
    by name).
  - `name`, `size` (largest weights first).
  - `newest` / `oldest` by the date the model's file arrived on this PC — the
    file's modified time, which the product service sends with every catalog
    row as `artifact_modified_ms`; a row whose file has no readable date is
    listed last by the window.
  - Any case; an unknown word is the default of this key.
- `ui_size`, how large the window draws:
  - The shell zooms the whole webview by that factor — text, spacing, controls
    and with them the width in CSS pixels the page lays out at — when the window
    is built and at every change; nothing restarts, and a window built later
    takes the same factor.
  - It is the window's zoom, not a font size: the 4-px grid of the design scales
    as a whole.
  - Any case; an unknown word is the default of this key.
  - The row is under **Appearance** in the window's settings; there is no
    keyboard shortcut for it.
- `energy_price`:
  - Read once, to hand an older price over: the price lives in the background
    service ([control API](control-api.md#energy-history-and-tariff)), and the
    window sets it there; nothing writes this key any more.
  - **The first client that hands over an old price wins.**
  - When the first dashboard with an `energy` component shows that the service
    has no price yet and can keep one, the window sends this one (it then
    applies to the whole history) and removes both keys.
  - When the service already has a price (the terminal dashboard's own hand-over
    may have been first), the window sends nothing and removes both keys: it
    never overwrites a price of the service with a value from an old file, and a
    price that was removed does not come back.
  - While the service cannot keep a price (its history is held by another
    daemon, or it has no log directory) or does not know the price at all (an
    older build), the keys stay and the window asks again at the next dashboard.
  - Each outcome is a line in `desktop.log`.
  - Zero or more and at most `10`; an integer is read as a number.
  - A value that is not a price (negative, above `10`, text, `nan`) is not a
    refusal when it is read from the file, it is no price; the window refuses to
    send one.

### `window.toml`

Beside `ui.toml`: where the window was left on the desktop, so the next window — after a
close to the tray or in the next run — opens on the same monitor at the same place and
size instead of the toolkit's default place on the primary monitor. The desktop shell
writes it at every close of the window and at the end of the run, through the same atomic
private write; nothing else reads it. A place whose title bar no monitor shows at that
moment (a monitor unplugged) is not used, and the window opens where the toolkit puts it.
A missing file or one that does not read as below is no place. Deleting the file resets it.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `x` | integer | yes | none | Left edge of the outer frame, in physical pixels of the virtual desktop (negative on a monitor left of the primary one). |
| `y` | integer | yes | none | Top edge, the same way. |
| `width` | integer | yes | none | Width of the window's content (the inner size, without the frame) in physical pixels. |
| `height` | integer | yes | none | Height of the window's content in physical pixels. |

### `tui.toml`

`$XDG_CONFIG_HOME/inference-brain/tui.toml`, or
`$HOME/.config/inference-brain/tui.toml` when `XDG_CONFIG_HOME` is unset, empty or
relative. On Windows neither variable is normally set to an absolute path, so there is no
settings file and the defaults apply. The dashboard reads it at start and writes it when you change a setting
in its Settings pop-up, keeping the other settings but not comments or key order. Reading never fails: a missing,
unreadable or invalid file, or a value of the wrong type, means "not set", and an
ignored `[colors]` entry is reported in a notice.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `cost.kwh_price_eur` | number | no | none | Read once, to hand an older price over to the background service. Detail below |
| `colors.mode` | string | no | `"auto"` | `auto`, `semantic`, `accent` or `mono`, in any case. `INFERENCE_BRAIN_TUI_COLORS` wins over it. |
| `colors.accent` | string or integer | no | `"auto"` | Colour of headings, the big number and bars. |
| `colors.prompt` | string or integer | no | `"auto"` | Colour of the prompt line in SPEED. |
| `colors.speed` | string or integer | no | `"auto"` | Colour of tokens-per-second values. |
| `colors.time` | string or integer | no | `"auto"` | Colour of first-token, total and ETA times. |
| `colors.cache` | string or integer | no | `"auto"` | Colour of the cache hit rate. |
| `colors.tokens` | string or integer | no | `"auto"` | Colour of token counts. |
| `colors.energy` | string or integer | no | `"auto"` | Colour of energy and cost values. |
| `colors.gpu` | string or integer | no | `"auto"` | Colour of VRAM, power, temperature and clock values. |
| `view.comparison_pinned` | boolean | no | `false` | Show the Models comparison beside the dashboard when it fits. |

Detail of the longer `Meaning` cell:

- `cost.kwh_price_eur`:
  - Read once, to hand an older price over: the price lives in the background
    service ([control API](control-api.md#energy-history-and-tariff)), and the
    dashboard sets it there; nothing writes this key any more.
  - **The first client that hands over an old price wins.**
  - When the first dashboard with an `energy` component shows that the service
    has no price yet and can keep one, the dashboard sends this one (it then
    applies to the whole history) and removes the key.
  - When the service already has a price (the window's own hand-over may have
    been first), the dashboard sends nothing and removes the key: it never
    overwrites a price of the service with a value from an old file, and a price
    that was removed does not come back.
  - While the service cannot keep a price (its history is held in memory only,
    or another daemon holds it) or does not know the price at all (an older
    build), the key stays and the dashboard asks again at the next dashboard.
  - The Settings pop-up writes the price to the service, and an answered
    `applied: false` removes the key all the same.

A colour value is `auto`, a palette name such as `bright-magenta` (spaces and
underscores read as hyphens), a palette index from 0 to 255, one of the vivid names `hot pink`, `orange`, `teal`, `sky`, `lime` and `violet`, or `#rrggbb`.

## Tuning recipes

A tuning recipe is a small file that states: this public model, in this quantisation, run by this
engine build, answers to these knob values — and *where* that answer came from. The loader is
`src/product/recipes/tuning/` and the desktop app is its reader; the window's half of these shapes
is `desktop/ui/src/api/recipes.ts`. Every table below refuses a key it does not know. A recipe is
never a guarantee: it says what one machine did on one day with one revision, and the words beside
its values say so.

The files live in a directory of `*.toml` files: `recipes` under the product data root
([Paths](#paths)) — `$XDG_DATA_HOME/inference-brain/recipes`, else
`~/.local/share/inference-brain/recipes` (Windows: `%LOCALAPPDATA%\InferenceBrain\recipes`). The
directory is read in file-name order and is optional: a machine with no such directory has no
recipes. The repository's own `recipes/` directory ships two **examples**: an invented public
model with invented numbers, each marked `status = "example"`, so the format has a readable sample
and nothing unmeasured is offered as a fit. Copy a file into the data directory to offer it.

Three rules are the format's, and a file that breaks one is refused with the recipe and the field
named. **Provenance**: a recipe without the [`[recipes.provenance]`](#recipesprovenance) table, or
with an empty part of it, is refused — a number with no date, hardware, revision and method behind
it is an anecdote. **No local path**: no value may name a file of a machine — an absolute path, a
home directory, a drive, a share, a `..` reference; an artifact is named by its file name inside a
repository. **No private name**: no value may be a mail address, a URL, a host, an internal domain
or a private project. The names themselves are the repository's privacy gate's, which reads every
file a change adds.

The loader then reads the file's values as data: [`[recipes.knobs]`](#recipesknobs) as they are,
[`[recipes.requires]`](#recipesrequires) as "needs build X" marks with the values that work on the
upstream build, and the provenance line beside everything.

Auto-fit is the answer to "what does this mean on my card". On a machine with less device memory
than the measured card, the context is scaled by the ratio of the two, rounded down to a step of
1024 and never below 1024, and a card of less than half is asked for one slot; every change is
named, with its reason. A recipe that states no measured card, or a machine that states no device
memory, is not fitted and says which side is silent.

### `recipes/*.toml`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `id` | string | yes | none | The recipe's key: ASCII letters, digits, `.`, `_` and `-`, at most 96 bytes, as a catalog key is. The file is named for it, and a refusal names it. |
| `label` | string | no | empty | The short words of a card. |
| `summary` | string | no | empty | One sentence: what the recipe is for, and what it is. |
| `summary_de` | string | no | empty | The same sentence in German. A window in German shows it where the file has one and `summary` where it has not; it follows the rules of every free text (at most 240 characters, no path, no private name). |
| `status` | string | no | `example` | `example` or `measured`. A file that leaves it out reads as an example, never as a measurement; any other word is the file's error. |
| `model` | table | yes | none | The public model; see [`[recipes.model]`](#recipesmodel). |
| `engine` | table | yes | none | The engine and build measured; see [`[recipes.engine]`](#recipesengine). |
| `knobs` | table | no | empty | The values measured on that pair; see [`[recipes.knobs]`](#recipesknobs). |
| `throughput` | table | no | none | How fast the pair answered, the evidence the first-run recommendation of an engine reads; see [`[recipes.throughput]`](#recipesthroughput). Only a recipe whose `status` is `measured` may state it. |
| `provenance` | table | no | none | Where the numbers came from; see [`[recipes.provenance]`](#recipesprovenance). The parser leaves the key optional so the loader can refuse a file without it in words; the loader requires it. |
| `requires` | array of tables | no | empty | The "needs build X" marks; see [`[recipes.requires]`](#recipesrequires). |

### `[recipes.model]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `repo` | string | yes | none | The public model repository, `owner/name`, each side a catalog key. A URL, a host or an account is refused. |
| `file` | string | yes | none | The artifact's name inside that repository: the path from the repository root, `/` between folders (`UD-IQ4_XS/Model-00001-of-00004.gguf`), each component a catalog key; never a path of a machine. A measurement counts for the candidate of the same repository and path. |
| `quant` | string | no | empty | The quantisation, as the file's name states it (`Q4_K_M`). |
| `size_bytes` | integer | no | none | The size of the file in bytes, as the repository publishes it, 1 to 1 TiB. The window shows the size from this and from nothing else: a recipe that leaves it out has a size that is unknown, never one estimated from the quantisation, and the loader never asks the hub for it. |

### `[recipes.engine]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `backend` | string | yes | none | A backend kind of this crate: `llama-cpp`, `strata`, `polystrata`, `vllm`, `freetoken`, `ninfer`, `edge0`, `basalt`. Any other name is refused. |
| `build` | string | yes | none | The engine build the values were measured on, as the engine names it (`b11960`). |
| `flavour` | string | no | empty | The build flavour (`cpu`, `vulkan`, …). Empty is the engine's default. |

### `[recipes.knobs]`

The same keys are the shape of the upstream fallback of a
[`[recipes.requires]`](#recipesrequires) mark: there, they are the values that work without the
build the recipe needs. Every key is optional — a recipe states only what it measured — and a key
the format does not have is refused, not ignored.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `context` | integer | no | none | Context tokens the pair was measured at, 1 to 1048576. Auto-fit lowers this one first. |
| `gpu_layers` | integer or string | no | none | Layers on the GPU: a count up to 512, `all`, or `auto` (the engine's own choice). |
| `parallel` | integer | no | none | Parallel slots asked for, 1 to 64. A card of less than half the measured one is fitted to 1. |
| `batch` | integer | no | none | Prompt batch, 1 to 1048576. |
| `threads` | integer | no | none | CPU threads, 1 to 512. |
| `kv_cache` | string | no | none | The KV cache quantisation, as the engine spells it (`q8_0`). A catalog key, not a path. |
| `reasoning_budget` | integer | no | none | The reasoning budget in tokens, 0 to 1048576. |
| `temperature` | decimal text | no | none | Sampling temperature, as written. |
| `top_p` | decimal text | no | none | Nucleus threshold, as written. |
| `top_k` | decimal text | no | none | Candidates kept, as written. |
| `min_p` | decimal text | no | none | Smallest relative probability kept, as written. |

### `[recipes.throughput]`

How fast the pair answered when it was measured. The setup wizard puts the engines in the order of what
each is built for, and a measurement reorders the engines it compared with one another.

Engines are compared **on the same model** (`model.repo` and `model.file`), and a figure counts only on
a rig of the class of the PC that reads it:

- `provenance.vram_mib` within a factor of two of that PC's largest card (and of the other figure it
  is compared with);
- `provenance.gpu_count` the PC's number of cards (absent is one);
- for an engine that keeps its weights in system memory `provenance.ram_mib` within a factor of two
  of the PC's.

A figure with `engine.flavour = "cpu"` says nothing about a PC with a card. For each engine the build
the person gets speaks when there is a figure for it (the registered version, or the one the product
installs), else the newest build: builds are ordered by their numbers when both names look like
versions (`b11574`, `0.1.43`), else by `provenance.measured_on`; several figures of one build count
by their median.

The loader refuses a `[throughput]` on a recipe that is not `measured` (an example's number would be
invented) and a rate no machine has. The figure is a measurement of one machine on one day, never a
guarantee.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `decode_tokens_per_second` | decimal | yes | none | Generated tokens per second, as the method of the provenance took it: above 0 and at most 100000. |

### `[recipes.provenance]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `measured_on` | string | yes | none | The day of the measurement, `YYYY-MM-DD`, a year from 2000 to 2100. Ranges only: 31 April reads. |
| `hardware` | string | yes | none | The machine in words a person would write (`one 32 GB GPU and 64 GiB of system memory`). No path, no host, no account. |
| `backend_revision` | string | yes | none | The backend and its revision, as the engine reports it. |
| `method` | string | yes | none | How it was measured: what was asked, how often, and what was taken from the runs. |
| `vram_mib` | integer | no | none | The device memory of the measured card, in MiB. Auto-fit compares a machine's card with it; a recipe without it is not auto-fitted, and says so. |
| `gpu_count` | integer | no | none | How many cards the measurement used, 1 to 64. With `vram_mib` and `ram_mib` it is the machine as numbers: a window words it ("one 32 GB card and 64 GB of system memory") in its own language, and shows `hardware` where the numbers are missing. |
| `ram_mib` | integer | no | none | The system memory of the measured machine, in MiB, 1 to 16 TiB. |

A recipe has no key for the operating system: its figure is evidence for the same engine build on a rig of
the same class on every system, and the words of `hardware`, `backend_revision` and `method` say which system
the numbers were taken on. The shipped Strata figures were taken on Windows 11, the llama.cpp ones with the
Ubuntu build, and Edge0's on Linux with a build from source.

### `[recipes.requires]`

One `[[requires]]` entry per build the recipe needs beyond the pinned one. A window shows the mark
with its words: with a fallback it offers the upstream values, without one it says the recipe is
not available on the upstream build.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `build` | string | yes | none | The build or feature the recipe needs, as the engine names it. |
| `reason` | string | no | empty | Why it needs it. The parser leaves the key optional; the loader refuses a mark without a reason. |
| `upstream_fallback` | table | no | empty | The values that work without that build; the keys are those of [`[recipes.knobs]`](#recipesknobs). Absent or empty is "no upstream fallback". |

## Model and engine pairs

The setup recommends a **pair**: one model file in one quantisation, run by one engine, with the
answer quality it is known for, what it is for, and the memory (context) it is offered with. The
code is `src/product/pairs/` and the window's half is `desktop/ui/src/api/pairs.ts`.
`ProductSnapshot::pairs` carries the result as codes and figures; the window words them. Each purpose list carries
the overall top and its alternatives, and `by_engine`: for each engine with a pair that fits, that
engine's recommended pair and its alternatives, from the same ranking (the overall top heads the
first group). Nothing
in it calls the Hugging Face hub, starts a process or writes a file, the one measurement of this
PC's memory bandwidth ([below](#the-measured-bandwidth-of-this-pc)) excepted, which writes its
figure to a file of its own: the size and the SHA-256 of a file are the hub's, as a curator
recorded them in a candidates file.

### Where the candidates are

- **The shipped list**, `pairs/candidates.toml` in the repository, is compiled into the program. It
  holds public models only, and `scripts/check-pair-candidates.py` (needs the network; not a step of
  the gate) checks its figures against the hub and the GGUF headers, and the readers' files
  against the hub's listing.
- **A machine's own candidates** are the `*.toml` files of the directory `pairs` under the product
  data root ([Paths](#paths)): `$XDG_DATA_HOME/inference-brain/pairs`, else
  `~/.local/share/inference-brain/pairs` (Windows: `%LOCALAPPDATA%\InferenceBrain\pairs`). The
  directory is optional and read in file-name order. This is where a private model is listed
  without putting its name into Git.

Each file is read and validated on its own. A file that does not parse, breaks a rule below, or lists
an `id`, or a model on an engine, that the shipped list or an earlier file already has is left out and
named (`skipped` of the recommendation); the shipped list stays authoritative, and the others still
count. The reason of each refusal is written once to the standard error stream when the directory
changes (the field, never a private value). The reading is bounded: a file of more than 1 MiB is not
read, and a file that would take the machine's own candidates past 64 is left out. A directory that
is not there lists nothing.

### Rules of a file

Three rules are the format's, and a file that breaks one is refused with the candidate and the field
named:

- **Public only**: no value may name a file of a machine (an absolute path, a home directory, a
  drive, a share, a `..` reference) or a private place (a mail address, a URL, a host, an internal
  domain). A free text is at most 240 characters. These are the rules of the
  [tuning recipes](#tuning-recipes).
- **Shape**: `id` is a catalog key. `model.repo` is `owner/name` with both sides catalog keys.
  `model.file` is a path inside the repository (below). `backend` is a backend kind. `quality` and
  `purposes` are known words without a repeat. `1024 <= min_context <= context <= 1048576` and
  `context` is at most `header.context_length` when that is stated.
- **What one button needs**: a candidate whose engine reads the GGUF file as it comes from the hub
  (`ModelFormat::Gguf`) must state `model.size_bytes` (1 to 1 TiB), `model.sha256` (64 lowercase
  hexadecimal digits) and a `[candidate.header]` that sizes its cache, because the download refuses
  a file it cannot verify and the fit arithmetic needs the cache. For the other engines those are
  optional.

Beyond that:

- `header.dense_bytes` and `header.table_bytes` together are at most the size of the model's files
  (`model.size_bytes` plus every `extra.size_bytes`).
- A `[candidate.projector]` belongs to an engine that loads a picture reader file (llama.cpp,
  Strata and Edge0), names a `.gguf` file whose name says `mmproj`, and states its size and
  SHA-256.
- `header.expert_count`, `header.expert_used_count` and `header.dense_bytes` are stated together or
  not at all, with `1 <= expert_used_count <= expert_count`.
- A GGUF engine's `model.file` ends in `.gguf` (lowercase, as the downloader asks).
- One `(model.repo, model.file, backend)` is listed once across the shipped list and the directory.

Several quantisations of one repository are separate candidates (one file each). The list still
shows at most one of a repository. Two candidates of one model file on different engines are both
offered when one is set up by one button and the other by hand. Of two of the same kind the engine
with the better place in the engine ranking stays.

### What is derived and never stated

- **The route.** A pair is set up with **one button** when its engine reads the GGUF file as it
  comes, the candidate states its size and digest, and the engine is installed or installs by
  itself. Otherwise it is set up by hand, is listed (one such pair at most, never judged) and is
  explained by its cause:
  - The engine needs the model prepared for it: Strata does, unless the candidate states `prepare`
    steps, which the one button runs.
  - The shipped Swift 1.5 IQ3_S, IQ3_XXS and Unsloth's UD-IQ4_XS do, the last with llama.cpp's
    gguf-py, which the product fetches for it (`needs`).
  - Or its route is a guided walk or adopt-only.
- **The placement and the context.** The judge starts at `context` and halves while the result
  stays at or above `min_context`; the first context that fits is the offer. It tries, in order:
  - Every weight on the card (the daemon's own estimate: the file's size, a fixed 2 GiB allowance
    and the KV cache that `header` sizes at the engine's default precision, judged by the resident
    rule of the fit).
  - Then, for a mixture-of-experts model, its shared tensors on the card and its experts in system
    memory.
  - Then the whole model on the processor (the file, 1 GiB and the cache in system memory). This is
    the only placement of a PC with no card whose memory is known, and the last resort of a PC
    whose card holds the model in neither of the other ways, so a small card with enough memory
    still gets a model. A processor placement states `gpu_layers = 0` (no layer on the card), which
    the setup writes into the model's row.
  - The experts placement is a rule of this recommendation only, and its row states the prompt
    batch with the placement (`prefill_chunk = 2048`, and the row's `-ub 2048`, which the typed
    profile has no field for): a spelling of the launch the judge's arithmetic does not count,
    whose allowance is the fixed 2 GiB whatever the batch.
  - A dense model is never partly offloaded, and several cards are judged on the largest.
  - **A pack of an engine's own format** (a Basalt `.basalt` file) states no head shapes and none
    of this applies. It is placed by its [floor](#candidatefloor) alone, `card` when the card less
    its reserve holds the floor's card share (`memory_mib` less `ram_mib`) and system memory less
    its reserve holds `ram_mib`, with the memory (context) of the candidate unlowered, and the
    card figures of the floor as the placement's own. The place is `card` because the row the setup
    writes then states no placement of its own: the engine's expert cache decides.
- **The comfort reserves.** The judge keeps the card `max(1 GiB, a sixteenth)` and system memory
  `max(4 GiB, a quarter)` free for the desktop and everything else. They are rules of the
  recommendation, not of the fit, so a later `/models` verdict of the same row differs from this
  only by them.
- **The hardware class** (`needs_card_mib`, `needs_ram_mib`): the smallest card, and the smallest
  system memory, that hold the pair at its `min_context`, with the reserve added back.
- **Cautions** (`cautions`, empty for a clean pair): what the PC's present state speaks against,
  though the hardware holds the pair.
  - One kind so far, `commit_tight` (`needs_mib`, `free_mib`, rounded to a quarter GiB): a pair
    placed by the Pack rule whose Windows commit charge, as `launcher::fit::pack` counts it at
    launch (`commit_shortfall`), plus 4 GiB, is more than the commit the host can still grant.
  - `needs_mib` is that sum, the charge and the 4 GiB, so it always reads above `free_mib`. The
    charge is worked out from the header: dense part, cache, allowance, the engine's host process
    (a fixed 2400 MiB), every expert once and the experts the card caches once more.
  - A pair with a caution stays offered, ranks below every pair without one (it is never the top
    while one without exists) and stays in its engine's list, unless a curated `balanced` statement
    applies to this class: then the caution is shown but does not demote the pair.
  - The free commit counts where the commit limit has a ceiling: a page file of one size (the
    `PagingFiles` value of `Memory Management`, initial equal to maximum) or none counts the free
    commit. A custom size below its maximum counts the free commit plus what each file may still
    grow by (the maxima less what the files take now, and never more than the maxima less the
    initial sizes: a file that already grew has that growth in the free commit). A page file
    Windows manages, a setting that cannot be read and a host that reports no commit (Linux)
    caution nothing (`platform::pagefile`).
- **The picture reader** (`vision` of a judged pair that states a `[candidate.projector]`: `bytes`, `on`,
  `here` and, when images stay off, `cost`). The recommendation places the pair twice, the second
  time with the reader's bytes counted where the model runs (beside the weights on the card, in the
  shared tensors' part of a split placement, in system memory on the processor, and in the Pack
  rule's commit).
  - **Images are on** when the two places have the same kind, the same context and the same
    low-RAM mode, a caution in both runs or in neither, and the disk has room for the reader as
    well as the model. Otherwise they are **off**, nothing is downloaded for them, and `cost` says
    the first thing that changed: `lowers_memory` (`from` and `to`, the contexts without and with
    the reader), `no_room` (another place, a new caution or none), or `disk_short` (only the disk).
  - `here` says the reader is whole on this PC already (in the models folder where the setup puts
    it, or owned by the catalog row of the model that is here).
  - A pair whose images are on is shown as the second run places it: `placement.card_mib` and
    `placement.ram_mib` count the reader, and `download_bytes` and `download_seconds` include it
    unless it is `here`; with images off they are what they were without it.
  - An engine that starts its reader on demand holds no memory for it between pictures (Strata: the
    reader starts with the first picture and runs on the processor when the card has no room). So
    the second run counts none for it: a Strata pair is on wherever it is offered, its place and
    card figure are those without the reader, and only the disk, which still counts the file, can
    leave images off.
  - Edge0's reader is a program of its own on the processor (about 1 GB of system memory, nothing
    of the card), so its pair is on wherever it is offered in the same way, in the place it has
    without the reader. A pair set up by hand and a pair that fits nowhere state no `vision`. The
    setup decides again when it runs ([operation](operation.md#the-recommended-setup)), after the
    model is in place.
- **The speed.** A figure is **measured** when a [tuning recipe](#tuning-recipes) with
  `status = "measured"` and a `[throughput]` measured this model (`model.repo` and `model.file`) on
  this engine on a rig of this PC's class: the same class rule as the engine recommendation
  ([`[recipes.throughput]`](#recipesthroughput)). The figure is the median of the build the person
  gets, else of the newest build, marked when it is another build.
  - The figure must also have been taken the way this PC runs the model: the judge, run on the
    measured rig (`provenance.vram_mib`, `provenance.ram_mib`), must place the model as it places
    it here (every weight on the card, the experts in system memory, or the processor). So a figure
    measured wholly on a 24 GiB card is not shown for a 12 GiB card that keeps the experts in
    memory.
  - The recipes are those of the `recipes` directory and the ones the build ships
    (`pairs/measured/`): five candidates measured on one 32 GB card with llama.cpp b11960 CUDA
    13.4. Three Strata candidates on the same card with Strata 0.1.57 cuda13, Swift 1.5 IQ3_S again
    with Strata 0.1.59. Edge0 145B Q3_K on Linux with Edge0 0.2.0, and the two Basalt packs on
    Linux with Basalt 0.4.1).
  - The Basalt measurements cover one cold decode run per pack at almost empty context on an RTX
    5090 with 91 GiB of RAM, at 232 tokens/s for 27B and 247 for Flash-Next.
  - The current pins are llama.cpp `b13677`, Strata 0.1.93 on Linux and Windows, Edge0 0.3.2 on
    Linux and 0.3.1 on Windows and Basalt 0.11.0. The ranking shows when a measurement was taken on
    another build.
  - **A pack of an engine's own format is never estimated**: it states neither the bytes a token
    reads nor a cache, so its speed is a measurement of a rig of this PC's class or nothing. A pack
    placed on a PC no figure speaks for is offered without a speed; it fits, so it is not among the
    pairs that fit nowhere (`left_out.too_big`).
  - The class of system memory of a pack's figure is **the pack's own floor** (`ram_mib` of its
    `floor`) and not a factor of two around the rig: the placement has checked the PC against the
    floor. So a figure measured on a PC with more memory speaks for every PC that meets the pack's
    floors on the same class of card. The 27B pack keeps all but 2.4 GiB of token embedding on the
    card, so its speed does not depend on system memory, and it gets its figure on a PC with 32 GiB.
    Flash-Next pins 40.3 GiB, so its floor keeps a small PC out by itself.
  - The card rule is the one above: for the two shipped packs a card above about 64 GiB or below
    about 16 GiB, which the figures (a 32 GB card) are no class of, still gives no figure.
  - **This PC's own use counts as a measurement too**: a model the person has already run through
    Inference Brain counts after 2000 generated tokens over 3 sessions, and speaks with the rate
    this PC answered it at. The catalog row of the model names the file, the file on disk must have
    the size the candidate states, and the rig of the figure is this PC (its largest card, its cards,
    its system memory). It is evidence like any other: the median of the build the person gets
    decides, and a candidate whose model was never run here, or whose file is not here at that size,
    gets nothing from it.
  - The speed history is the daemon's own file ([Runtime data](operation.md#runtime-data)), read and
    never written; only the pairs read it, not the engine ranking.
  - Without one the speed is **estimated** as a decoder that waits for memory. Every token reads
    the active bytes (the whole file of a dense model, the shared tensors plus the experts in use
    of a mixture of experts) and **the cache its context has grown to** (half the context the pair
    is offered with, at most 16384 tokens, sized by the candidate's `header`).
  - Every token pays a fixed 0.6 ms of its own (the step over the layers, the sampler), at the
    bandwidth of the memory those bytes sit in. The card's bandwidth is published by its name
    (`pairs/gpus.toml` carries the maker's figure, an RTX 5090 at 1792 GB/s; a card the table does
    not name falls to the class of its memory size: 300, 400, 450, 900 or 1000 GB/s). For system
    memory it is **this PC's own measured figure** ([the measured bandwidth of this
    PC](#the-measured-bandwidth-of-this-pc), 60 GB/s assumed until it exists). A token reaches 0.85
    of the card's bandwidth and 0.95 of system memory's.
  - The constants, fitted on 16 llama.cpp figures of one rig (RTX 5090, Ryzen 7 9800X3D, DDR5,
    llama.cpp b11574) and within a third of every one of them, are assumed until a measurement on a
    PC of the class replaces them.
  - Measurements of **other** candidates taken on this PC's **own hardware** calibrate what is
    left. The median of their measured-over-estimated ratios, per placement kind, is the factor an
    estimate of that kind is multiplied by, never more than a factor of two each way. The median is
    never from fewer than two such figures, and never from a rig that is not this PC's own to the
    MiB — the same card count, the rig's card exactly this PC's largest card's MiB, and its system
    memory exactly this PC's where the placement reads system memory. This is because **a memory
    size names no card**: cards of 32 GB differ by a factor of two in bandwidth (a Tesla V100 at
    900 GB/s reports the 32510 to 32768 MiB an RTX 5090 at 1792 GB/s reports as 32607).
  - A figure of such a card is therefore shown as the measured speed of its own candidate, by the
    class rule, and calibrates nothing else here. Only a class (fast from 30, smooth from 12 tokens
    a second, else slow) is shown, always marked as estimated; an estimate is never shown as a
    number.
- **The order.** One order ranks the pairs of a purpose, by these keys in turn:
  1. a current pair before a `legacy` one;
  2. a pair that may lead before one that may not (`leads` is `anywhere`, or the pair is *backed*
     here, see below);
  3. a pair without a caution before one with a caution, where a caution does not count if a
     curated `balanced` statement applies to this class;
  4. the **score**, highest first: quality (1 to 4 points) x the speed (full from 12 tokens a
     second, the smooth line, and in proportion below it) x a factor for the context (1.0 from 32K
     tokens, 0.85 from 16K, 0.65 from 8K, 0.5 below); then the faster, then the smaller download,
     then the file order.

  - A pair under 4 tokens a second is left out unless every pair is.
  - **An engine's pick** is the first of its pairs by the keys 1 to 3, with a curated `balanced`
    statement for this class going first among those (marked `balanced` in `by_engine`), else the
    first by the score. When statements overlap, a maintainer recommendation takes priority over an
    estimated recommendation, followed by the larger card and RAM class. Only statements whose
    class the PC reaches count: its largest card and its system memory are at least the stated
    ones (`[[candidate.curated]]`). A statement never lifts a legacy pair, or a pair that may not
    lead, above one that may: such a pair is an engine's pick only when the engine has no other.

  - **The overall top** is the best of the engines' picks by the same keys, with a `balanced`
    statement here before none (a `speed` or `quality` statement does not count); it heads its
    engine's group. Its **lead** says why it is the top: the best answers at a comfortable speed
    that fit this PC, the only pair of the list that fits, or the best answers that come slowly on
    this PC (an estimate in the `slow` class, a measured figure below the smooth line).
  - **The alternatives** (at most three, each from another repository, except the first two kinds)
    are, first, the pairs of the top's own engine with a `speed` statement here (shown as faster),
    then with a `quality` statement (better answers), the best class first and even from the
    repository of the top (two quantisations). Then the first pair per role: better answers,
    faster, longer memory, smaller download, each only where the pair really has that merit
    against the top (a pair of another engine takes a role by its merit alone). Then the best of
    the rest as also good.

  - **A legacy pair** is left out of a purpose's list, overall and in every engine that has a
    current pair, while any current pair is offered, with or without a caution. An engine with no
    current pair keeps its best legacy pair alone, marked `older_model`, in the list per engine
    after the engines with a current pair. Only when no current pair is offered at all do the
    legacy pairs rank as any other, so that a small PC keeps its model. Hidden pairs are not
    counted under left out. Where no statement applies, nothing changes.
  - A pair is *backed* when it is curated for this class or measured on this very rig. "Measured on
    this rig" needs the memory of every card to be readable and equal to the measured one, and
    never holds for a PC with no card.
  - Each pair states its **basis** (`basis` on the wire): `measured` only when it is measured on
    this very rig as above, else `curated` when a statement applies to this class, else
    `estimated`. A figure from other hardware stays visible as the comparison speed of the pair and
    never makes it `measured`. The basis of the whole recommendation is `measured` when any pair it
    shows (an overall top or alternative, or an engine's pick) is, else `estimated`.
- **Left out**, counted by cause:
  - too big for the memory, too slow, not enough free disk space for the download and the 1 GiB
    the download leaves (the free space of the disk the models folder is on is read in steps of a
    quarter of a GiB, rounded down, so that the snapshot does not change with every write).
  - an engine that cannot be used on this PC: one whose route is unavailable (no card of its
    makers), and one built for a single card architecture that no card of this PC reports (Basalt
    runs on NVIDIA Blackwell, compute capability 12.0, and on no other. A card that reports no
    capability is not taken for it, as the install recipe refuses it too).
  - When nothing is left, the list says why: memory not read, the least demanding candidate needs
    more than there is (in system memory when that was read, else on the card), the disk, or no
    candidate.
  - When no memory of the PC was read, nothing is judged and nothing is counted.
- **Without a card of a stated memory** every candidate is judged on system memory, and the
  recommendation says so. The cards are what the hardware inventory lists: the rows of `nvidia-smi`,
  and on Linux the AMD and Intel cards of `sysfs` behind them; an Intel card states no memory, so a
  PC whose only card is one is judged on system memory. The graphics built into a processor
  is never among them, and on Windows no card of those makers is recognised yet.

### `pairs/*.toml`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `schema` | integer | yes | none | The version of this format: `1`. Any other number is refused. |
| `candidate` | array of tables | yes | none | The candidates of the file, at least one; see [`[candidate]`](#candidate). |

### `[candidate]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `id` | string | yes | none | A catalog key: ASCII letters, digits, `.`, `_` and `-`, at most 96 bytes. It becomes the requested model key and is listed once across the shipped list and the directory. |
| `label` | string | yes | none | The short words of a card. Not empty. |
| `summary` | string | yes | none | One sentence: what the model is for. Not empty, at most 240 characters, public. |
| `summary_de` | string | no | empty | The same sentence in German; a window in German shows it where the file has one and `summary` where it has not. |
| `backend` | string | yes | none | A backend kind of this crate: `llama-cpp`, `strata`, `polystrata`, `vllm`, `freetoken`, `ninfer`. |
| `quality` | string | yes | none | The curator's judgement of the answers, an order within the list and not a measurement: `basic`, `good`, `strong` or `very_strong`. |
| `purposes` | array of strings | yes | none | What the model is for: `general` (everyday use), `coding`. At least one, without a repeat. |
| `context` | integer | yes | none | The memory (context) offered, in tokens, 1024 to 1048576, at most `header.context_length` when that is stated. |
| `min_engine_version` | string | no | none | Minimum numeric runtime version or build (for example `b13465`). Setup installs the current recipe when the installed build is older or unknown. |
| `min_context` | integer | yes | none | Below this the pair is not offered, 1024 up to `context`. |
| `model` | table | yes | none | The model file on the hub; see [`[candidate.model]`](#candidatemodel). |
| `projector` | table | no | none | The picture reader the model reads images with; see [`[candidate.projector]`](#candidateprojector). Only for an engine that loads a picture reader file (llama.cpp, Strata, Edge0): the setup downloads it only when images are turned on. |
| `header` | table | no | empty | The figures of the GGUF header; see [`[candidate.header]`](#candidateheader). Required in effect for a one-button candidate. |
| `extra` | array of tables | no | empty | Further files of the candidate: a pack's lookup table and tokenizer files, further GGUF shards, files of a prepared model's preparation, and the other files of a **model folder**. Detail below |
| `prepare` | array of tables | no | empty | The tool steps that make the downloaded model ready for its engine; see [`[candidate.prepare]`](#candidateprepare). Only for a prepared engine. A candidate with a step is set up by one button, and must state `floor`, the size and digest, and the experts in `header`. |
| `row_args` | array of strings | no | empty | Arguments of the model's row, with the placeholders `{model}`, `{work}`, `{extraN}` and `{reserve}` (the engine's memory reserve on the largest card, in MiB, so the option that takes it is spelled by the candidate). Only for a prepared engine; for a prepared candidate it is the whole row (nothing of the placement is added). |
| `floor` | table | no | none | The memory the pair needs at the least (required when `prepare` has a step); see [`[candidate.floor]`](#candidatefloor). Accepted for prepared engines, model folders, Basalt packs and native Strata Qwen4 packs. The latter state physical hardware classes from the publisher’s sizing guide. |
| `low_ram` | table | no | none | A lower floor at which the pair still runs in its engine's low-RAM mode, with arguments added to its row; see [`[candidate.low_ram]`](#candidatelow_ram). Only with `floor`. |
| `standing` | string | no | `current` | Whether the maintainer still stands behind the model: `current` or `legacy`. A legacy pair is left out of a purpose's list while any current pair is on it, and those hidden pairs are not counted under left out (the list per engine keeps the best one of an engine with no current pair as `older_model`); otherwise it stays, behind every current pair. |
| `leads` | string | no | `anywhere` | Where the pair may be the overall top: `anywhere` or `where_backed`. Detail below |
| `curated` | array of tables | no | empty | The maintainer's statements of the pair's role on a class of hardware; see [`[candidate.curated]`](#candidatecurated). |

Detail of the longer `Meaning` cells, one per row:

- `extra`:
  - A native Strata Qwen4 pack lists its lookup table and tokenizer files here. On a discrete GPU
    the setup selects the Q8 table when host RAM covers the table, spilled weights and upstream
    headroom.
  - Further files of a prepared model, read by its preparation as `{extra0}`, `{extra1}`, ...; see
    [`[candidate.extra]`](#candidateextra). An engine whose models are prepared (Strata) can list
    files for its preparation here.
  - A model that comes in several GGUF shards names the first in `model` and the others here. For
    plain GGUFs, list every subsequent shard in order with its own size and digest. Setup verifies
    all shards before registering the first with the chosen placement.
  - For a **model folder**: a candidate of an engine that reads the Hugging Face layout (vLLM,
    FreeToken) whose `model.file` is a `.safetensors` file names every other file of the folder
    here (the other shards, `config.json`, the tokenizer files).
  - Such a candidate is set up by one button: the setup downloads the files side by side into
    `models/<owner>/<name>/` and the row names that folder.
- `leads`:
  - The pair may be the overall top only where it is *backed*, that is measured on this very rig
    (same card count and card memory to the MiB, at least 15/16 of the measured system memory when
    it places weights there) or curated for a class this PC reaches.
  - Elsewhere it ranks behind every pair that may lead, but stays offered.

### `[candidate.extra]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `file` | string | yes | none | The file's name inside the model's repository, a path from the repository root. Detail below |
| `size_bytes` | integer | yes | none | Its size in bytes, as the hub lists it. |
| `sha256` | string | yes | none | Its SHA-256 as the hub lists it. Detail below |

Detail of the longer `Meaning` cells, one per row:

- `file`:
  - A path from the repository root that ends in `.gguf` (lowercase, as written); same rule as
    `model.file`. A model folder's files end in `.safetensors`, `.json` or `.txt` instead, the
    kinds the downloader fetches for a folder.
  - Every `extra` file counts as model weight, a further shard of the model: its size is added to
    the model's in the window, the disk check and the judge, so a file that holds no weights does
    not belong here — a folder's configuration and tokenizer files excepted, which its engine
    cannot start without (a few MB).
- `sha256`:
  - A small file of a folder that the hub keeps in git has no SHA-256 there (only a git object
    id): the curator states the SHA-256 of the bytes whose git object id is the hub's, and the
    download of that file is checked against it.
  - The Hugging Face search derives it the same way for a folder no candidate sets up: it holds the
    bytes to the listing's git object id and takes their SHA-256 ([Hugging Face downloads](operation.md#model-downloads-from-hugging-face)).

### `[candidate.prepare]`

A prepared engine's candidate is refused when:

- a placeholder is not `{model}`, `{work}` or `{extraN}` (N without a leading zero) of a listed
  `[[candidate.extra]]`;
- `tool` is not `tools/` and then names that are catalog keys;
- `makes` is not `{work}/` and then such names;
- an argument has a `..` part;
- an argument (of a step or of `row_args`) has a `/` or `\` and does not start with a placeholder,
  so a tool is never pointed at a path of its own choosing;
- a required step follows an optional one.

`{reserve}` is for `row_args` only, and `{runtime}` (the folder of the engine's runtime, for a
file of its `data/`) for a step's `args` only.

A step runs with the runtime's Python (`-E -s`) and the app's environment less `STRATA_GGUF_PY`,
`STRATA_MTP_REVISION`, `STRATA_SOURCE`, `STRATA_ALLOW_UNPINNED`, `HF_ENDPOINT` and `MODELSCOPE_ENDPOINT`:
with them Strata's tools would import another gguf-py, fetch another revision or source of the MTP
layers, or skip the check of their digests. They are not settings of the product; the job's log names
each variable the product sets for a step.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `tool` | string | yes | none | The tool of the engine's runtime, `tools/<name>`. |
| `args` | array of strings | no | empty | Its arguments, with the placeholders above. |
| `makes` | string | yes | none | The file the step makes. Detail below |
| `needs` | array of strings | no | empty | What the step needs that no runtime the product installs carries, and the product fetches before anything else of the setup. Detail below |
| `optional` | boolean | no | `false` | The model runs without this step: when it fails (or its need cannot be fetched), it and the optional steps after it are left undone, the job's log says why, the setup goes on and the row is written all the same; the next setup asks them again. Optional steps come last. A row argument that names what they make must cope without it, as Strata's `--mtp` does ([Strata models](#strata-models)). |
| `download_bytes` | integer | no | none | What the step fetches from the network, in bytes (Strata's `mtp_fetch.py`). The setup shows the step's progress against it (the bytes below the folder of its `makes`), and a model that is already here but whose setup would still run this step says it downloads these bytes, not the model's. |

Detail of the longer `Meaning` cells, one per row:

- `makes`:
  - A step is skipped when the file and its marker `<makes>.done` (written after the tool
    succeeded) exist. A file without the marker is removed and made again, and a tool that ends
    without making the file fails the preparation.
  - When the file is in a folder that a `row_args` option names for the engine's launch check
    (Strata's `--pack` and `--mtp`), the step is also made again while a file of that folder is
    missing or empty, the made file included, unless a later step makes it (the draft layers:
    `rt/dense.txt` with `dense.bin` and `experts.bin`).
- `needs`:
  - One word so far, `gguf-py`: llama.cpp's Python package, which Strata's
    `iq_pack.py --compat-bf16` dequantizes with. The one button fetches it pinned before the model
    download ([backend installers](backend-installers.md#strata-on-windows-with-an-nvidia-card)),
    so a failed fetch (no connection to raw.githubusercontent.com, a file that is not the pinned
    one) ends the setup with the URL or the file named and nothing of the model downloaded.
  - The preparation checks it again and runs every step with `STRATA_GGUF_PY` set to it. Another
    word is refused when the file is read.
  - A need of an optional step is fetched right before that step instead, and failing to fetch it
    is that step's failure.

### `[candidate.curated]`

The maintainer's experience is a basis for a recommendation beside a measurement: a statement says
that on a PC with at least this card and this system memory the pair plays a role. It is data, so a
change needs no code. A candidate that states none ranks as before. A statement is refused for a
role that is not one of the three, for a `card_mib` or `ram_mib` outside `1..=16777216`, for a
`stated_on` that is not `YYYY-MM-DD`, and when the same role is stated twice for the same class;
the same role for different classes is a ladder and is allowed.

```toml
standing = "current"
leads = "where_backed"

[[candidate.curated]]
role = "balanced"
card_mib = 32000
ram_mib = 90000
stated_on = "2026-11-11"
```

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `role` | string | yes | none | `speed` (shown as faster), `balanced` (the engine's pick) or `quality` (shown as better answers). |
| `card_mib` | integer | yes | none | The statement holds for a PC whose largest card has at least this much memory, MiB. |
| `ram_mib` | integer | yes | none | ... and whose system memory is at least this much, MiB. |
| `stated_on` | string | yes | none | The day the maintainer said so, `YYYY-MM-DD`. |
| `label` | string | no | `maintainer` | How the window labels the pair the statement backs: `maintainer` ("the maintainer's recommendation") or `estimated`, for an order the maintainer agreed to but has not stated as his own judgement of the class; the pair then reads as estimated and still ranks as stated. Another word is refused. |

### `[candidate.floor]`

The recommendation places a prepared model with its shared tensors on the card and the rest in
system memory (`experts_in_memory`), when both thresholds are reached; without a floor there is
none. The pair's hardware class (`needs_ram_mib`, `needs_card_mib`) follows the floor.

The card figure the offer states (`placement.card_mib`) is what the row the setup writes keeps on
the card, by the same Pack rule the model list judges that row with. Its engine fills what the
card has left with experts, so a 32 GB card reads as used in full and the offer and the model's
card say one figure.

The floor of a folder entry (an Edge0 candidate) is also what the Hugging Face search judges another
model folder by: moved by how much more or less expert weight that folder has than the entry's
`experts.bin` (`size_bytes`), so the folder's estimate is never kinder than the entry's own floor.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `ram_mib` | integer | yes | none | The system memory the PC must have, MiB. |
| `memory_mib` | integer | yes | none | System memory plus the largest card, MiB. |

**The floor of a Basalt pack** (a `.basalt` file, one file of the engine's own format) is the memory
its load holds, **measured**, and the comment above its entry in `pairs/candidates.toml` says on
what:

- the hardware (one RTX 5090, 32 GB, with 91 GiB of system memory);
- the engine revision (Basalt 0.4.1);
- the configuration (the published pack as the engine loads it, the cache not counted; the
  Flash-Next pack through the row of
  [examples/basalt.models.toml](../examples/basalt.models.toml));
- the method (the memory the pack holds when it is ready).

The 27B pack holds 16.0 GiB on the card and 2.4 GiB in RAM, the Flash-Next pack 27.5 GiB on the
card and 40.3 GiB of page-locked RAM. A pack states no head shapes the judge could size a launch
from, so `needs_card_mib` (`memory_mib` less `ram_mib`) and `needs_ram_mib` are all it answers
with. A pack may state a floor and nothing else of a preparation.

**The recommendation places a pack by this floor**
([the placement](#what-is-derived-and-never-stated)): the card less its reserve (a sixteenth, at
least 1 GiB) must hold `memory_mib` less `ram_mib`, and system memory less its reserve (a quarter,
at least 4 GiB) must hold `ram_mib`. So the 27B pack needs a card of about 17.1 GiB and 6.4 GiB of
system memory, Flash-Next a card of about 29.3 GiB and 53.7 GiB of system memory.

A PC below either stays among the pairs that fit nowhere with these needs. The `curated` statements
then apply: on a PC with a Blackwell card of 31000 MiB and 60000 MiB of system memory Flash-Next is
the engine's pick, with less system memory (30000 MiB) the 27B pack. It is offered only on a PC
with a card of compute capability 12.0.

The floor does not count the cache, which comes on top and grows with the memory (context); the
offer states the candidate's own, and the start's memory check and the engine decide a launch.

### `[candidate.low_ram]`

A machine below the pair's `floor` that reaches this one runs the pair in its engine's low-RAM
mode:

- the setup adds `row_args` to the row it writes (Strata's `--resident-experts`, which keeps in
  system memory only the experts the card's cache does not hold and reads the rest from the file);
- the recommendation places it with that hold (the Pack rule's mapping: system memory says only
  those experts);
- and a speed measured with every expert in RAM is not shown for it (it is estimated).

The pair's hardware class follows this lower floor. Both figures are at most the floor's.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `ram_mib` | integer | yes | none | The system memory the PC must have in the low-RAM mode, MiB. |
| `memory_mib` | integer | yes | none | System memory plus the largest card in the low-RAM mode, MiB. |
| `row_args` | array of strings | yes | none | The arguments added to the row in the low-RAM mode: plain words, no placeholder and no path. |

### `[candidate.model]`

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `repo` | string | yes | none | The public model repository, `owner/name`, each side a catalog key. |
| `file` | string | yes | none | The file's name inside that repository, the path from the repository root. Detail below |
| `quant` | string | no | empty | The quantisation, as the file's name states it (`Q4_K_M`). |
| `licence` | string | yes | none | The licence the hub states for the repository (`apache-2.0`). Not empty. |
| `size_bytes` | integer | no | none | The size of the file in bytes, as the hub lists it, 1 to 1 TiB. Required in effect for a one-button candidate. For a model in shards this is the first shard, which `model.file` names; the size the window shows, downloads and checks the disk for, and the judge places, is that of all the files (this and every `extra`). |
| `sha256` | string | no | none | The SHA-256 of the file as the hub lists it (the LFS object id): 64 lowercase hexadecimal digits. The download is refused when the file does not match, so a one-button candidate needs it. |

Detail of the longer `Meaning` cells, one per row:

- `file`:
  - The path from the repository root, `/` between folders
    (`UD-IQ4_XS/Model-00001-of-00004.gguf`), and a bare name for a file at the top.
  - Every component is a name of ASCII letters, digits, `.`, `_` and `-` (at most 96 bytes) that
    is not only dots, not a Windows device name (`CON`, `NUL`, `COM1`, with or without an
    extension) and not ending in a dot.
  - An empty component, `.`, `..`, a leading `/`, a backslash, a colon or a space is refused when
    the file is read.
  - It ends in `.gguf` for an engine that reads GGUF files, and in `.safetensors` for a model
    folder (see `extra`).
  - The download keeps the folders below the repository's folder in the models folder, so the
    shards of a split model stay together and equal names in two folders never meet.
    `scripts/check-pair-candidates.py` lists the repository recursively.

### `[candidate.projector]`

The picture reader (the projector file, `mmproj-….gguf`) of a model that reads images. A candidate
that states one is judged with and without the reader, and the setup turns images on and downloads
the reader when that changes nothing of how the pair is placed
([the picture reader](#what-is-derived-and-never-stated)); a candidate that states none reads no
images here.

The engine must load a reader file: it is refused for an engine that reads images without one (the
weights carry it, or the engine decides by the model). The reader of an engine whose reader is a
program of its own on the processor (Edge0's, started from the engine's launch template) counts
nothing of the card, so such a pair has images on on every class it is offered on and only a full
disk leaves them off.

For a candidate that is a model folder (Edge0's, named by its `experts.bin`) the reader lies
inside the folder: it is downloaded to `<models>/<owner>/<repo>/<file>`, beside the folder's own
files, and `edge0-145b-q3k` pins the `mmproj-BF16.gguf` of revision `a19f88cc` of its repository
(907,543,008 bytes).

```toml
[candidate.projector]
file = "mmproj-F16.gguf"
size_bytes = 668227264
sha256 = "7035e9cb8d7c6a9681d07eef9a364783e86ea4cd73faab2eabb4f43a101830c7"
```

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `repo` | string | no | the model's repository | The public repository of the reader, `owner/name`, when it is not the model's own (the Unsloth Qwen3.8 Flash-Next candidate takes the projector of ISTA-DASLab's repository, which the engine's maker qualified). |
| `file` | string | yes | none | The reader's name inside that repository, a path as `model.file` is, ending in `.gguf` (lowercase) with `mmproj` in its name. |
| `size_bytes` | integer | yes | none | Its size in bytes, as the hub lists it, 1 to 1 TiB. The judge counts it and the download is checked against it. |
| `sha256` | string | yes | none | Its SHA-256 as the hub lists it (the LFS object id): 64 lowercase hexadecimal digits. The download is refused when the file does not match. |

### `[candidate.header]`

The model file's own metadata, by the names of its keys. Every key is optional in the parser; a
one-button candidate must state enough of them for the cache of its model to be sized
(`block_count`, `head_count_kv` and the size of a key head and of a value head, from `key_length`
and `value_length`). Except for a per-layer `head_count_kv` list, whose entries may be 0 for a
layer without attention, each stated figure is a whole number from 1 to 4294967296.

| Key | Type | Required | Default | Meaning |
| --- | --- | --- | --- | --- |
| `context_length` | integer | no | none | The context the model supports. |
| `block_count` | integer | no | none | The layers. |
| `head_count` | integer | no | none | The attention heads of a layer. |
| `head_count_kv` | integer or list of integers | no | none | The key/value heads of a layer: one integer shared by every layer, or one integer per layer as a hybrid-attention GGUF such as NemoChonk states (0 for a layer with no attention). A list has one entry per layer (`block_count`); the cache is sized from the sum of its entries. |
| `key_length` | integer | no | none | The size of a key head. |
| `value_length` | integer | no | none | The size of a value head. |
| `dense_bytes` | integer | no | none | The bytes of the tensors that are not routed experts and not a table (all of a dense model's), summed over every shard. The judge puts this on the card. |
| `table_bytes` | integer | no | none | The bytes of a lookup table that is neither dense nor an expert (a per-layer embedding table), summed over every shard; none when the model has no table. The engine reads it from disk (it is neither on the card nor held in system memory) and a token reads one row of it, so the judge and the speed estimate leave it out. With `dense_bytes` it is at most the size of all the files. |
| `expert_count` | integer | no | none | The routed experts of a mixture-of-experts model; stated with `expert_used_count` and `dense_bytes`. |
| `expert_used_count` | integer | no | none | The experts that work on each token, 1 up to `expert_count`. |
| `sliding_window` | integer | no | none | The window of the sliding-window layers, where the file states it. Without the pattern that says which layers slide, every layer is counted at the full context, as the daemon counts it. |
| `kv_lora_rank` | integer | no | none | Stated by a model with multi-head latent attention, whose cache is a latent vector. |
| `full_attention_interval` | integer | no | none | Stated by a hybrid-attention model (Qwen3.5, Qwen3.6): only every n-th layer, those where `(i + 1) % n == 0`, holds a KV cache. Without it every layer is counted. At most `block_count`. |
| `ssm_conv_kernel` | integer | no | none | The convolution kernel of the recurrent layers (`ssm.conv_kernel`). The four `ssm_*` figures are stated together, and only with `full_attention_interval`; they size the fixed state per sequence the recurrent layers hold. |
| `ssm_state_size` | integer | no | none | The state size of the recurrent layers (`ssm.state_size`). |
| `ssm_group_count` | integer | no | none | The group count of the recurrent layers (`ssm.group_count`). |
| `ssm_inner_size` | integer | no | none | The inner size of the recurrent layers (`ssm.inner_size`). |

### The context table

How far a model's memory may be stretched is a fact of the model, and the build ships it as a
table of its own, `pairs/context.toml` (compiled into the program like the candidates,
`src/product/pairs/reach.rs`; the rules and the match are `src/launch/context_reach.rs`).

The owner's rule is binding: **the upper end of a model's memory is per model, by evidence.** A
model whose file states a length gets that length.

The Memory slider of the model page offers more only where the table holds a `yarn` record for the
model's family that lists the row's engine, with its source and the sentence of it that carries
the claim. An engine that can take the rope words (llama.cpp and Strata can) offers nothing by
itself.

A model in no family, and one whose family has only a `native` record, ends at the length its file
states, and the page says so ("A longer memory is not known to be supported for this model.").

A model whose family has a `yarn` record for another engine only says "A longer memory is
described for this model, but this engine does not offer it."

A row written by hand keeps the ceiling its own rope words give it and is never rewritten by the
table.

The file is `schema = 1` and a list of `[[family]]`, each with its records `[[family.reach]]`. A file
that does not parse or breaks a rule below is not read at all (the build then offers no extension;
`product::pairs::reach_tests` loads the shipped file first and fails on it).

| Key of `[[family]]` | Type | Required | Meaning |
| --- | --- | --- | --- |
| `id` | string | yes | A catalog key (lower case, digits, `.`, `-`, `_`), unique in the file. |
| `label` | string | yes | The name the page shows, at most 60 characters. |
| `trained_context` | integer | yes | The length the makers train the model at, 1024 to 4294967295: where an extension starts. |
| `header_context` | integer | no | The `<arch>.context_length` the model's files state when it is not `trained_context` (Qwen3: the files state 40,960, the makers train 32,768). At least `trained_context`. The guard of the match; absent means `trained_context`. |
| `architecture` | string | no | `general.architecture` of the family's files. A guard of the match when the file states one. |
| `repos` | list of strings | one of `repos`, `names` | Hub repositories, `owner/name`: the base model, its quantisations, fine-tunes and packs. No repository is in two families (compared without case). |
| `names` | list of strings | one of `repos`, `names` | Names as a header writes them (`general.base_model.<n>.name`, `general.name`), compared whole and without case. No name is in two families. |
| `candidates` | list of strings | no | Ids of `pairs/candidates.toml` that are this family. Test glue: the test checks each exists, that its repository is in `repos` and that its `header.context_length` is the family's. |
| `note` | string | no | What the file says about the family beyond its records. |
| `reach` | list of tables | yes | At least one record. |

| Key of `[[family.reach]]` | Type | Required | Meaning |
| --- | --- | --- | --- |
| `method` | `"native"` or `"yarn"` | yes | `native`: the length the makers state is the model's own and nothing longer is described (`max_context` is `trained_context`, no `original_context`); this is also how "256K only" is recorded. `yarn`: a longer memory through YaRN scaling (`max_context` above `trained_context`, `original_context` equal to it). |
| `max_context` | integer | yes | The longest memory the source supports, tokens, at most 4294967295. |
| `original_context` | integer | `yarn` only | The length the correction starts from: `rope.original_context` (`--yarn-orig-ctx`). |
| `engines` | list of backend kinds | yes | The engines the source covers. Detail below |
| `basis` | `"maker"`, `"engine"` or `"measured"` | yes | Who vouches: the model's makers (card, paper, shipped configuration), the engine's makers (their own document for this model), or a run recorded in this repository. The page words each differently. |
| `source` | string | yes | An `https://` address of the primary source; for `measured`, a path inside this repository. |
| `quote` | string | yes | The sentence of the source that carries the claim, at most 300 characters. No personal names or handles: the privacy gate reads this file. |
| `scale_stated` | boolean | no | Default `true`. `false` for a `yarn` record whose source states how far the memory reaches and no factor ("extendable up to 1M tokens using Yarn"): the factor of each stop is worked out here, the page says so ("YaRN; the makers state no factor, ×4 is worked out here") and credits the makers with the reach only. |
| `checked` | string | yes | The day the source was read, `YYYY-MM-DD`. |
| `note` | string | no | What the record does not say: a derived figure, a method the engines lack. An `engine` record's note says the engine's makers call the feature experimental, because the page repeats it. |

Detail of the longer `Meaning` cells, one per row:

- `engines`:
  - For a `maker` record whose source names none of them (the card names vLLM, transformers or no
    engine at all), the engines that take the recipe's three parameters as they are.
  - Listing those is this product's inference from the engines having the words, not the makers'
    statement, and the record's note says so and names what the source does list.
  - For `yarn` every kind must declare the three rope fields with a typed place in the profile
    (today `llama-cpp` and `strata`).

**The match.** A row belongs to the first family, in the file's order, that the first of these keys
names and whose guards hold:

- the row's own hub repository (`[models.source].repo`, else `model_ref`) is in `repos`;
- else a base model its file names (`general.base_model.<n>.repo_url`, reduced to `owner/name`,
  with or without a slash behind it or a page below it) is;
- else a name is in `names`.

The guards:

- the file's `<arch>.context_length` is the family's `header_context` (else `trained_context`);
- its `general.architecture` is the family's when both state one;
- and, for a family with a `yarn` record, the file states no
  `<arch>.rope.scaling.original_context_length` other than `trained_context`.

llama.cpp's `--rope-scale` replaces the factor a header states, it does not multiply it, so a file
that already scales from another original length gets no extension on top (no family, the slider
ends at the file's length).

The architecture alone matches nothing: Swift 1.5 and Edge0 145B are both `qwen4exp`, and only
Swift's family has a `yarn` record. A fine-tune that names its base model in its header belongs to
the base's family.

**The stops.** The slider offers the record's `original_context` times 2, 4, 8 and so on up to
`max_context`, those past the length the file states, and writes the smallest power of two that
covers the stop as `rope.scale`.

A maximum a *maker* record states as a round figure just below a stop (1,000,000 or 1,010,000
against 4 x 262,144 = 1,048,576, within 5 %) is that stop: the makers' own factor is 4.0. An
`engine` or `measured` record states the length it reached, and that is its last stop.

A maximum just above a stop (within 5 %) is refused by the table: it would need the next power of
two, a factor no source states. Where several `yarn` records list the engine, the one that reaches
furthest speaks (its last stop, so the makers' 1,000,000 and the engine's 1,048,576 are equals); of
equals the makers' (`maker`) before a recorded run (`measured`) before the engine's own document
(`engine`), then the file's order; the page cites that record.

What the slider writes is `context_per_slot` and the three fields of
[`[models.profile.rope]`](#modelsprofilerope), and on an engine whose fit rule names a window of
the KV cache (Strata: `kv_resident`) a window of 32,768 tokens when the row states none, which
stays when the slider goes back.

Going back to the file's length or below takes the three fields out of a `managed` row again,
whether they were typed or raw arguments: a row whose rope words are the slider's own (its profile
or its own arguments, at a stop, from the record's original length). A `custom` row keeps its
words, and so does a row whose words come from a preset: going back takes out only what the row
itself states, so such a row reads `custom` and the slider changes the memory only.

The saved conversation of a row with the fields and one without never share a state: the cache
identity is a fingerprint of the launch.

### The measured bandwidth of this PC

The estimate needs the bandwidth of the memory the bytes sit in. The card's is published, by its
name (`pairs/gpus.toml`). The bandwidth of **system memory** is measured on this PC, once, because
PCs differ by a factor of five and more (DDR4 dual channel about 35–40 GB/s, a DDR5 dual-channel
desktop about 60, a workstation with eight channels about 200):

- **The measurement** reads one 512 MiB buffer of words with half the logical processors (at least
  one), over three passes, and counts the fastest: the figure is bytes over seconds, in GB/s. It
  takes a few hundred milliseconds. A buffer that cannot be reserved answers an error; nothing
  aborts, and no privileged access is needed.
- **Once per hardware fingerprint**: the operating system and its architecture, the logical
  processor count and the system memory in MiB, as the hardware inventory states them. The figure is
  kept in `hardware/memory-bandwidth.json` under the product data root ([Paths](#paths)):
  `{ "fingerprint": …, "gbps": …, "measured_ms": … }`, written atomically and private to the user,
  read bounded (a file of more than 64 KiB is not a record). A fingerprint that has a figure is
  never measured again; another fingerprint — more memory, another processor count — is measured
  anew, and its figure replaces the file's.
- **Never while a model serves.** It runs on one background thread of the product service, at most
  one at a time, started by the first ranked snapshot that has no figure for this hardware. The
  desktop core tells the service how to ask whether a model serves, and a service nobody told says
  that one does, so the shipped product measures when the shell says no model serves. The snapshot
  that starts the measurement is computed at once with the fallback, 60 GB/s; the next snapshot has
  the figure.
- **Bounded.** A figure below 5 or above 2000 GB/s is not a system memory: it is said once on the
  standard error stream and written nowhere, and the fallback stays.

The pairs estimate reads the figure through `Pools::system_gbps`; the rig of a *measurement* (a
figure a tuning recipe took on another PC) has no figure of its own and is estimated on the
fallback, as it always was.

## Validate before launch

```bash
./start-inference-brain.sh --print-env
./start-inference-brain.sh --doctor
./start-inference-brain.sh --doctor example-gguf
./start-inference-brain.sh --doctor --strict
./start-inference-brain.sh --doctor --inventory
```

`ib print-env` (the launcher spells it `--print-env`) prints the resolved
catalog path, default model and port, overlay status, backend runtimes, control
socket, and log directory as `KEY=value` lines.

`doctor` builds the launch of each model it gates and checks that the launch is
valid and its artifacts are present. It always gates the fallback model, and
beside it the default model, or the model named on the command line
(`doctor MODEL`, a key or alias), which replaces the default. `--strict` gates
every row. `--inventory` reports availability without treating uninstalled
optional models as failures. `--strict` and `--inventory` are mutually
exclusive; doctor rejects the combination. Checks include composed model and
preset arguments, required local artifacts, projectors, adapters, split GGUF
shards, and backend runtime files. They do not start inference or prove model
quality, throughput, or capacity.

Beside each row's `model` line the inventory prints a `request_telemetry=` line: `engine`
with the source its request figures come from, or `gateway_only` with the reason the
backend kind declares for an engine whose figures are not read (only the public port's
own request counts exist then; see [Request telemetry](control-api.md#request-telemetry)).

The launches `doctor` builds use the default preset. When one of them carries a
note (an argument of the preset that the backend ignores, see [Adapter
differences](#adapter-differences)), `doctor` prints it on stderr as
`note: model KEY: ...` and leaves its report on stdout as it was. `--inventory`
validates no launch: the preset and preflight notes come only from the models a
run gates.

Two rules need a fact of the model file, and `doctor`, `dry-run` and `launch`
judge them as warnings:

- `R-02`: the block of a K/V cache type the launch states does not divide the
  attention head the file states. A quantised type holds 32 values per block, a
  `turbo*` type 128 and the engine pads the head to a multiple of that first,
  `f16` and the like divide every head.
- `R-10`: the launch asks for speculative decoding by MTP and the file
  announces no MTP head.

Each finding is one `note:` line on stderr naming the numbers of the file,
`note: model KEY: R-02: head size 80 is not a multiple of q8_0's block of 32`
from `doctor` (which reports every row) and the same line without `model KEY:`
from `dry-run` and `launch` (which report the one model). It is kept on the
plan beside the findings of its arguments. A finding changes nothing about the
launch and fails no run. `R-10` reads:

```text
note: model KEY: R-10: the file states no `nextn_predict_layers` and its tensors hold no `blk.N.nextn.*` head
```

The model file is read only when a rule could fire on the launch:

- it states a K/V cache type (the profile's `kv`, or `-ctk` and `-ctv` in any
  spelling);
- or it asks for MTP (`speculative.mode = "mtp"`, or `draft-mtp` among the
  `--spec-type` items, whether as a comma list or as repeated options; a list
  that names `none` asks for no speculation at all, whatever else it names, so
  it fires no rule).

Then the reader opens a GGUF artifact that exists, walks its header and
key/value table, and for MTP its tensor names too, and stops. It never reads
the weights. The key/value table carries the tokenizer, so it is megabytes
(6 to 16 MB for the current models), read once per run and row.

The run that has nothing to print reads no file: the product service's `doctor`
report keeps no notes and so reads none, and neither does a row that states no
cache type and asks for no MTP.

Several launches say nothing. A launch that names a draft model of its own
(`speculative.model`, or `-md`, `--model-draft`, `--spec-draft-model`,
`--spec-draft-hf`, `-hfd`, `-hfrd`, `--hf-repo-draft`) loads the MTP head from
that file, so the main file's lack of one is no finding and `R-10` is not
judged. A row whose artifact is missing, is not named like a GGUF, is not a
launch that resolves, or is not a file the reader can parse gets no note at
all: the state of the file is unknown, never "missing". A head count a model
states per layer (a hybrid model's) counts only when every layer that attends
agrees on it. The rules read the arguments of the launch and not its
environment, and judge a split model by the shard the row names.

Not judged:

- the cache types of an MTP head that runs on the main file (`-ctkd`, `-ctvd`,
  `--cache-type-k-draft`, `--cache-type-v-draft`, `--spec-draft-type-k`,
  `--spec-draft-type-v`) are not checked against the head;
- the sliding-window head sizes (`attention.key_length_swa`,
  `attention.value_length_swa`) are not read by these rules (the [memory
  estimate](control-api.md#memory-preflight) reads them);
- the daemon, which resolves its launches under its lock, does not evaluate
  either rule when it starts a model: only `doctor`, `dry-run` and `launch`
  read the file.

A model with a local weights file of at least 1 MiB on an engine whose weights
sit in VRAM, launched with every layer on the card, also gets the memory
preflight's finding as a note (`model KEY may not fit: ...` or `model KEY
cannot fit: ...`, see [Control API](control-api.md#memory-preflight)).

The gate of that note is the engine's `weights_in_vram` and the launch's own
offload, and it has not moved: the preflight judges no Strata, PolyStrata, vLLM
or FreeToken launch, whose weights it does not place on the card.

Those rows get a **fit verdict** from the control plane. It is judged by the
engine's rule (the flags of the resolved plan, the dense part, the routed
experts and the per-layer table of the model file, the share of the card, the
`--gpu` and the placement knobs of a FreeToken row) — information for a card,
refusing nothing (see [Control API: the fit verdict](control-api.md#the-fit-verdict-in-the-model-rows)).

The doctor judges it against the whole card and all the RAM of the machine and
says so in the note. It reads the card once per run, and not at all when the
report is read by the product service. A model that fits or cannot be judged
gets no note, and a note never fails the doctor.

Catalog and overlay edits are rechecked while the daemon runs. Invalid changes
leave the last valid configuration installed and expose
`configuration.last_error`. Existing control commands remain available; a valid
edit that cannot be installed blocks affected lifecycle mutations with a
configuration conflict instead of silently using stale policy.

The running daemon names the files it layered its catalog from: `GET /status`
carries `configuration.catalog_path`, `configuration.local_config_path` and
`configuration.user_catalog_path`, each absolute as the daemon resolved it
([Control API](control-api.md#the-catalog-the-daemon-runs-on)). A client that
attached to a daemon it did not start edits the catalog that daemon names
(`catalog_path`) and writes its roles to the [user catalog](#user-catalog) that
daemon layers (`user_catalog_path`), the file it names and not the one its own
environment would, and no other catalog.

`local_config_path` is the overlay of the machine, which no app writes. A
daemon that names no catalog — one from before the status named its catalog,
whose status carries no path — gets no catalog write from the desktop window,
which says so, and a daemon that names no user catalog gets no role edit. The
public inference port publishes no path at all.

### Worker pools

A model row whose `preferred_roles` contains `swarm` declares a worker pool:
one server with several parallel slots that a client fans work out over. Doctor
holds every such row to these rules, whichever model it checks, and needs no
weights on this machine for them:

- The launch states its slot count explicitly: at least 2, and no more than the
  backend serves (NInfer: 8).
- It carries no single-slot option (llama.cpp: `--kv-stream-arena-mib`,
  `--kv-stream-stage-mib`, `--slot-save-path`).
- `prompt_cache = false` is set on the row.

`--inventory` prints one `worker_pool` line per pool with its `parallel_slots`,
`slot_context` (`unknown` when it cannot be derived), `context`, and
`worker_pool_rules_valid`, followed by `worker_pool_problems` when a rule is
broken. The normal and strict runs fail on a broken rule; the inventory only
reports it. The published numbers are described in the
[control API](control-api.md#model-rows-and-parallel-slots).

The public inference port admits a pool's streams **by the gateway's quota**: 4
at a time, and never more than the count the row states. The pool shares its
context, so its slots are not equal and one request may hold what another leaves;
the number is therefore the gateway's own standing, not the engine's, and the
port says so in the two places a client reads it — the model row's
`slot_admission` is `emulated`, and one `gateway_slots_admitted` row per launch
names the quota. A pool is not pinned: the gateway writes no `id_slot` into a
pooled launch's bodies, and a client's `id_slot` names the quota nothing. The
rule, its four words and the 503 `slots_full` that answers a full line are in
[the inference endpoint](control-api.md#parallel-streams-the-slot-ledger).

**A launch the port pins states its count.** The launch the port numbers is one
whose arguments **state** `parallel_slots` of two or more (`[models.profile].slots`,
which renders the backend's own flag): its row reads `pinned`, and the port writes
the slot it chose into a request that named none, wrote `-1` or wrote `null`.

A llama.cpp row that states no count runs the engine's default of four slots and
is admitted **by count**, and a row that states one slot is admitted by that one.
In both cases the engine places its own requests, no byte of any body is
rewritten, and the conversation cache — live exactly where the launch states one
slot or none — is never handed a slot number the port invented
([Hibernation](hibernation.md#parallel-streams-and-the-slot-ledger)).

`swarm` is the catalog's **token**: the word a row is tagged with and the word
`doctor` reads. The public inference port publishes that token nowhere. Its rows
carry the ability named `worker_pool`, **derived** from the token and the slot
facts together: the entry tagged `swarm`, **and** `effective_slots` of 2 or more
(of the running launch for the model that serves, of the default preset for every
other). A row tagged `swarm` whose launch runs one slot is not marked
worker-pool capable, and neither is an untagged row whose launch runs several —
the llama.cpp row that names no `-np` runs the engine's default of four slots and
is an ordinary model of one server. The rows the port marks are the rows
`doctor` holds to the rules above. The keys of those rows are in
[the gateway's own model list](control-api.md#the-gateways-own-model-list).
