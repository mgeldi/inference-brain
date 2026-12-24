# The Engines screen

"Engines" (under "Advanced" in the sidebar) shows every engine in one place: which are installed,
which version the app installs, and which models use each. An engine is the program that runs a
model; [the overview](overview.md#the-engines) says what each one is for.

![The Engines screen](../../images/engines.png)

Engines are installed one at a time and only when you ask. The setup installs the one it needs.

The engines come in two tiers. **llama.cpp, Strata, Basalt and Edge0** are the core: they are set up with a
model by one button, started and measured. **vLLM, FreeToken, PolyStrata and NInfer** carry
the tag **"Preview"**: they run, but are less tested and mostly need a model of your own. None is
hidden.

## The overview

The strip at the top ("Engines at a glance") shows each engine's state: "Running now", "Ready",
"Needs repair" or "Not installed", and how many models use it. The table lists each engine's
builds with:

- **Build**: the build (for llama.cpp, for example, a CUDA, Vulkan or CPU build).
- **Status**: "Tested" (the version Inference Brain tested), "Untested", "Installation checked"
  (download and install checks passed) or "A model answered on this PC".
- **Runs on**: the graphics card or the processor. "Runs on the processor here" comes with the
  reason, for example missing CUDA libraries.
- **Models**: the models that use this build.

A click on a row shows its details on the right: version, origin ("Installed by Inference Brain",
"Adopted"), the program, the model files it reads, and "Project page".

## Models for one engine

Open **Engines** and choose **“Models”** in the engine’s group. Choosing it beside Basalt opens **“Models for Basalt”**. You can browse the catalog before installing the engine.

- **“Added models”** lists your cards for this engine. Choose a model name to open its usual management page. Cards marked **“Archived”** or **“Unavailable”** stay in the list so you can find their recovery options.
- **“Model catalog”** shows the files and quantizations available for this engine. Look for **“Upstream recommendation”** to find a model or quant the engine’s developers recommend. **“Upstream option”**, **“Community build”** and **“Inference Brain selection”** identify the other sources. Select the source label to open its reference. For example, Basalt’s Gemma 4 12B IT FP8 release uses `Gemma-4-12B-it-F8.basalt`.
- Choose **“Add model”** beside the edition you want. For a downloadable file, the app opens its Hugging Face listing with the file and engine selected. Review the size and licence, then choose **“Download”**. vLLM entries open the registration form with the model ID filled in. The first start downloads the weights. For a shared setup recipe, **“Review setup”** opens the wizard with that model and engine selected. Review its plan before starting the setup.

When the runtime is missing or needs an update, a notice above the catalog links to that engine’s management page. For Basalt, choose **“Manage Basalt”** to install, adopt or update it. Entries marked **“Review setup”** use the wizard’s hardware and disk checks.

For Qwen4-35B-A3B on Strata, choose **Compact** for a 12–16 GB graphics card, **Balanced** for 24 GB, or **Ultra** for 32 GB or more. Setup includes the host-memory lookup table and tokenizer, and converts the pack once for the engine (about two minutes for Compact), which needs about 9 GB of free space on the models drive. A pack that has not been converted yet does not start; its message says to set the model up again. The native packs serve up to 524,288 tokens. Setup also fetches the picture reader (0.9 GB) and switches images on; a pack you added yourself gets them in the model’s settings. On llama.cpp the Q4_K_M and higher-precision Q8_0 releases use three shards and support images with the matching projector. The model's native context is 1,048,576 tokens. Setup starts with a shorter context to leave room for inference. [Strata pack guide](https://huggingface.co/strata-engine/Qwen4-35B-A3B-Strata) · [Qwen model card](https://huggingface.co/Qwen/Qwen4-35B-A3B)

Under **llama.cpp**, the model picker also lists the community editions **Uncensored** (OpenUncensored, Q4_K_M) and **Uncensored Heretic** (OS-Software, UD-Q4_K_XL). Both publishers report running their files on llama.cpp. FreeToken supports their GGUF format. PolyStrata supports the Heretic edition’s two-shard layout. Strata prepares that edition from the first shard and its matching PLE shard. These editions are separate choices from the original Qwen model. A local GGUF can have a different name. The app reads its tokenizer, decoder geometry and native context from the header and preserves its declared sampling settings. [OpenUncensored model card](https://huggingface.co/OpenUncensored/Qwen4-35B-A3B-Uncensored-GGUF/blob/81a0b3d826fcfb27cdc3a04ee91df94218a451d7/README.md) · [OS-Software model card](https://huggingface.co/OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-GGUF/blob/2d7f32140f9d4198ff2569f598b63867f9874def/README.md)

PolyStrata selects UD-IQ2_XS at 16 GB of RAM, UD-Q2_K_XL at 20 GB, UD-Q3_K_XL at 24 GB, and UD-Q4_K_XL at 32 GB and above. For higher precision you can choose UD-Q6_K_XL at 40 GB or UD-Q8_K_XL at 48 GB. These are upstream sizing estimates. Select the first shard to download both. Linux NInfer uses the single published Qwen4 artifact. FreeToken supports Qwen4 GGUF and the publisher-listed FP8 and NVFP4 model folders. [PolyStrata sizing guide](https://github.com/simplexai-labs/PolyStrata/blob/v0.2.20-poly.17/docs/models/qwen4.md) · [FreeToken model guide](https://github.com/FlashML-org/FreeToken/blob/v0.2.5/docs/models.md)

For Qwen4, vLLM documents a dedicated container image, which is outside the managed model catalog. Basalt ships a pack of the model itself: since version 0.7.1 the app offers **Qwen4-35B-A3B** in the Basalt catalog, the **NVFP4** file `Qwen4-35B-A3B-NVFP4.basalt` with the MTP and DFlash 2 drafters and the picture reader inside. Its row starts with `--kv int8 --vision dynamic`, so the model reads images from the first start. The pack needs about 21 GiB on the card and 2 GiB of system memory; the n-gram table it holds is read from the SSD. The model's native context is 1,048,576 tokens. [Basalt model guide](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/qwen4-35b-a3b.md) · [vLLM deployment guide](https://vllm.ai/blog/2026-12-04-qwen4-35b-a3b)

Basalt 0.11.0 also lists three community STQ packs for **Qwen4-35B-A3B** in **Browse by engine**. Choose the 16 GB, 12 GB or 8 GB variant for a single Blackwell GPU. They start with NVFP4 KV and dynamic vision. [Basalt STQ pack guide](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/qwen4-35b-a3b.md#community-stq-packs)

**Mistral 5 Nano Preview** is available on Basalt, llama.cpp and Strata under the Mistral 5 Ecosystem Open-Weight License. On Basalt, the pack `Mistral-5-Nano-Preview-MXFP4.basalt` from `jesdga/Mistral-5-Nano-Basalt` holds the 95B-A7B MXFP4 weights, tokenizer, chat protocol, MTP drafter and picture reader in one 55.15 GiB file; it needs Basalt 0.9.0 or later and its row starts with `--kv int8 --vision dynamic`. Upstream sizes the load for one 32 GB Blackwell card with system RAM about the size of the file; the model's native context is 1,048,576 tokens. On llama.cpp, the official GGUFs `NemoChonk-Nano-95B-A7B-Preview-MXFP4.gguf` and `NemoChonk-Nano-95B-A7B-Preview-Q2_K.gguf` from `ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF` need build b13677 or later, which the app installs; the Q8_0 picture reader is fetched when images fit. On Strata, choose the pack Compact (35.5 GiB) or Ultra (47.2 GiB) of `strata-engine/NemoChonk-Nano-95B-A7B-Preview-Strata` in the model list: the installed Strata sets it up itself, with images. [Basalt model guide](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/mistral5.md) · [Mistral 5 model card](https://huggingface.co/mistralai/NemoChonk-Nano-95B-A7B-Preview)

**Muse 1.5 Glimmer** is available on Strata (engine 0.1.91 or later), llama.cpp and Basalt 0.10.0. On Strata the first Muse model fetches its own engine (580–890 MB, depending on the system and CUDA variant). A `dflash-…` file of the same repository beside the model speeds it up.

**Abliterated and uncensored editions** of the three models are listed beside the originals in **“Model catalog”**:

| Model | llama.cpp | Strata | Basalt |
| --- | --- | --- | --- |
| Qwen4-35B-A3B | both editions | both editions | both editions |
| Muse 1.5 Glimmer | both editions | both editions | uncensored |
| Mistral 5 Nano Preview | both editions | original only | uncensored |

These are community builds by other publishers. All of them read images once the picture reader is there.

Strata can also prepare the two-shard Qwen4 GGUFs: the original, the abliterated and the uncensored ones. Select the first shard and keep the PLE shard beside it. Preparation needs about 27 GB of additional disk space for a Q4 file. Chat uses the tokenizer stored in the file. For the single-file OpenUncensored Q4_K_M release, choose llama.cpp.

For Strata’s Qwen3.8 Flash Next, the catalog identifies the supported IQ3_S split by its first shard. Models the app has no recipe for, such as Strata’s Qwen3.6 and Ornith, are prepared by the installed Strata’s own setup. Strata’s Hy4 SQ-64, SQ-96 and SQ-128 packs require a separate engine and Engram data. Basalt’s Hy4 NVFP4 pack contains those weights in its own format.

A model can have separate cards for two engines. An Inkling 2 Mini GGUF added to llama.cpp can still be added to Strata. Choose **“Add existing file”** to use the same local file. Each card keeps its own engine and setup. The model file stays on disk while another card uses it. For other compatible files and model folders, see [adding your own models](adding-models.md).

## Install an engine

1. Click the engine in the list. The panel on the right says "… is not installed".
2. Press **"Install the tested version"**. A dialog shows the version, the download size, where it
   comes from and what it needs.
3. Press **"Install"**. “Downloading” shows the amount received. When the size is known, the bar
   shows the percentage downloaded and the app estimates the remaining download time from the
   measured speed. Each archive goes through “Verifying checksum” and “Unpacking”. After the last
   archive, “Checking” and “Finishing” show the final steps. An engine that compiles locally
   shows **"Building on this PC"** during compilation.

No model is loaded by an install. If you cancel, what was downloaded is kept, and a new try
continues where it stopped (an engine built on this PC, below, keeps nothing). Some installs are
large: vLLM and FreeToken on Windows bring their own Python and CUDA libraries (several gigabytes).
The Basalt install brings the Python its server runs under as well, and the CUDA 13 runtime
libraries: beside the program on Windows, in a folder of the install on Linux.

Some engines need a supported NVIDIA card and driver. The app refuses an install the driver of
this PC is too old for and says which driver is needed. NInfer needs an RTX 5090 (on Windows its
port, on Linux the build below). Basalt needs an NVIDIA Blackwell GPU with compute capability 12.0
and a compatible driver from the R580 branch or newer. On a multi-GPU PC, select the Blackwell
card first for Basalt. On a PC with a single
RTX 4090, the Engines screen shows **“Incompatible”** and omits the install and folder selection
actions. Updating the driver cannot change the card’s compute capability. If the GPU or driver
details are unavailable, the app explains this when you try to install Basalt.

llama.cpp's CUDA build needs driver 620 or newer on Windows; with an older driver the app installs
the Vulkan build and says that a driver update brings CUDA. A CUDA build installed before keeps
running; after the driver update the row offers "Switch to the CUDA build".

## Engines that are built on this PC (Linux)

Edge0 and NInfer have no Linux program from their makers, so on Linux the app builds
them. **"Install the tested version"** then downloads the source, builds it on this PC, checks the
result and keeps it in the app's own folder; the dialog says so: "Inference Brain downloads the
source, builds it on this PC, checks it and keeps it for itself. No model is loaded." The engine's
panel shows the same before you press anything.

While the compiler works the row says **"Building
on this PC"**, with no percentage. **"Cancel"** stops the compiler and every program it started and
removes what it made.

A download that is cut off in the middle continues on the next try, but a file that
came in whole is not kept: after a cancel or a failure while the engine is being built, the next try
downloads the source again (about 346 MB for Edge0 and 13 MB for NInfer). The
message after a cancel says so: **"Nothing was kept. A new try downloads the source again and builds from
the start."**

The app builds with the tools that are already on the PC. It installs no compiler or CUDA Toolkit
and never asks for administrator rights; install what is missing with the system's package manager.
The "Needs" line of the panel says what the engine needs:

- **Edge0**: "Linux on a 64-bit PC and an NVIDIA RTX 20, 30, 40 or 50 series card
  with driver 580.65 or newer." and "The CUDA Toolkit 13 (nvcc), CMake 3.24 or newer, Ninja and a C++
  compiler must be installed on this PC. Inference Brain installs none of them."
- **NInfer**: "Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer." and
  "The CUDA Toolkit 13.1 or newer (nvcc), CMake 3.28 or newer, Ninja, a C++20 compiler, pkg-config
  and the development packages of FFmpeg, hwloc, liburing, libjpeg and libcurl must be installed on this PC.
  Inference Brain installs none of them." Its model must be a version 3 `.ninfer` artifact.

A PC that lacks one of them is refused in the first second, before anything is downloaded, and the
message names what is missing: see [an engine does not
install](troubleshooting.md#an-engine-does-not-install). "Adopt existing…" stays offered beside the
install.

A build takes several minutes and keeps every processor core busy, so a model that runs meanwhile
answers more slowly. On the project's PC (an RTX 5090, 16 processor threads) the install took about
4 minutes for Edge0 (256 seconds), 2.5 minutes for PolyStrata (158 seconds) and 3.5 minutes for NInfer
(213 seconds), from the click to a working engine; a PC with fewer cores needs several times as long.
Keep a few gigabytes of disk free while it runs (NInfer's build folder alone is about 3.5 GB); the build folder
is deleted afterwards, whether the build worked, failed or was cancelled.

The engine then uses the CUDA libraries of that CUDA Toolkit, so **keep the toolkit installed**. If
it is removed or replaced by another major version the engine no longer starts; **"Repair"** or
**"Reinstall the tested version"** in the row's menu builds it again. A build is made for the graphics
cards this PC has, so do the same after you change the card. Edge0's model folder (about 98 GB) is
not part of the install.

## Adopt an engine that is already on this PC

If an engine is already installed (for example by LM Studio, or by hand), press **"Adopt
existing"**, choose the engine's folder, and Inference Brain finds the server program in it.
Nothing is copied, moved or changed; Inference Brain never deletes adopted files.

## Update, repair, roll back, remove

The row's menu ("More actions for …") holds:

- **Update**: installs a newer tested version of this build. The current one is kept, so "Roll back"
  can restore it. The build keeps its registration and its models: they run on the new version, and
  an engine with several builds is updated only in the row you chose.
- **Repair**: installs the tested version again over a broken one.
- **Roll back to …**: returns to the version kept before the last update.
- **Switch to the …**: for llama.cpp, changes between its builds (for example CUDA and Vulkan).
- **Remove…**: removes the engine. Tick "Also delete its files" to free the disk space. An engine
  that models use cannot be removed until they use another one; "Move all … to … and remove" does
  both in one step when another build of the same engine is there.
- **Copy program path**.

Updating Strata installs Control 0.1.93 and Qwen CUDA engine 0.1.93 from the 0.2.41 release feed. Strata 0.1.69 on Linux and 0.1.70 on Windows continue to run their earlier catalog entries. Qwen4 and Muse 1.5 Glimmer need the newer runtime and an engine of their own. The update fetches the ones your models use, so they keep starting afterwards.
Existing model files and prepared packs stay in place. Each historical speed measurement names
the engine version used for that run. Upstream distributes separate executables for the
Strata versions of Hy4-Flash and Inkling 2 Mini.

The app installs the PolyStrata 0.2.20-poly.17 release binary on Linux and Windows. On Linux, it needs the CUDA 13 runtime libraries (libcudart and cuBLAS), glibc 2.34 or newer and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.65 or newer. Choose "Update" to install it alongside an older version. "Roll back" returns to the previous version.

The app installs vLLM 0.35.0 on Linux and 0.34.0 on Windows. The native Windows port includes PyTorch 2.14
and was tested by its maintainers on an RTX 3090. The WSL2 instructions install the Linux build.
FreeToken uses version 0.2.5 on Linux and the matching Windows beta build. The Windows build runs GGUF
models; a Hugging Face model folder needs the CUDA Toolkit and the MSVC build tools there. On Linux, FreeToken
needs Python 3.10 to 3.13 and vLLM needs Python 3.11 to 3.14. An existing installation keeps
its version until you press "Update". Use "Roll back" to return to the previous build.

Basalt's version 0.11.0 is the one the app installs, on Linux and on Windows, from the release
archive of its makers; it is never built on this PC.

The archive holds neither a Python
environment nor CUDA libraries, so the install brings the Python the server runs under, its PDF reader,
and the CUDA 13 runtime libraries. The DLLs go beside the program on Windows, and on Linux the three
libraries go in a folder of the install that the engine is started with, so the PC needs no CUDA 13 of its
own.

Basalt requires an NVIDIA Blackwell GPU with compute capability 12.0 as its main card.
Inkling 2 Mini, Tencent Hy4-Flash and Qwen4-35B-A3B have their own Basalt packs. The Qwen4 file,
`Qwen4-35B-A3B-NVFP4.basalt`, is built from Qwen's own checkpoint and holds the picture reader and
both drafters. The Hy4 file,
`Hy4-flash-NVFP4.basalt`, includes the Engram table, vision module and drafter. The SQ-64,
SQ-96 and SQ-128 names refer to Strata’s Hy4 packs.

## Newer, untested versions

Under "Versions", the switch **"Offer newer, untested versions"** lets the app offer newer versions
of the engines it installed. It is on unless you turn it off. An offer is never installed by itself.

**A new model usually needs only an engine update.** When a maker adds support for a model, update the
engine here, find the model under "Hugging Face", download it for that engine and start it. The app
needs no update for that. What it does not have for such a model is a recommended setup of its own.

With the switch on, the app checks the makers' releases in the background: when the Engines screen
opens, whenever you click an engine, when an install or an update has finished, when you press
**"Check now"** beside the switch, and once a day while the window is open. A dot with a number
beside "Engines" in the sidebar says how many engines have an update. A check that is already running is not queued up again: one may
wait behind it, so a burst of clicks is two checks. The card under the switch says what the last
check came to — the offer with its engine and version, that there is nothing newer with the time it
looked, that the last check got no answer, or that this hour's checks are used up with the time the
next one may start. GitHub answers sixty requests an hour to one address, so the app starts at most
six checks in an hour and reuses what the last check already read while the newest release has
not moved.

The app looks up newer versions of **llama.cpp**, **Basalt**, **Strata** and **PolyStrata**, and on
Windows also of **NInfer**, **Edge0**, **vLLM** and **FreeToken**: their makers publish the builds on
GitHub, and the app reads the newest one, checks its digest and offers it. A newer vLLM or FreeToken may
also fetch packages from the Python package index. For every other engine it says so, instead
of claiming that a check found nothing newer. A newer **tested** version of an engine is offered in
its row, where "Update" installs it.

Strata publishes its Control bundle and its engine packages separately, and a release may pair a
newer Control with the engine package of an older release. Where that is the newest Strata there is,
the app offers it as **"Control <version>"**: the engine stays the version you have, and the update
installs the newer Control beside it.

## When an engine has no model on offer

The setup recommendations depend on this PC’s hardware. You can still open the engine’s **“Models”** catalog to inspect its published files, or [add a compatible local model](adding-models.md).
