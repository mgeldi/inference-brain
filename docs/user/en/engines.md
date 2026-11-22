# The Engines screen

"Engines" (under "Advanced" in the sidebar) shows every engine in one place: which are installed,
which version the app installs, and which models use each. An engine is the program that runs a
model; [the overview](overview.md#the-engines) says what each one is for.

![The Engines screen](../../images/engines.png)

Engines are installed one at a time and only when you ask. The setup installs the one it needs.

The engines come in two tiers. **llama.cpp, Strata and Edge0** are the core: they are set up with a
model by one button, started and measured. **vLLM, FreeToken, PolyStrata, NInfer and Basalt** carry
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

Edge0, PolyStrata and NInfer have no Linux program from their makers, so on Linux the app builds
them. **"Install the tested version"** then downloads the source, builds it on this PC, checks the
result and keeps it in the app's own folder; the dialog says so: "Inference Brain downloads the
source, builds it on this PC, checks it and keeps it for itself. No model is loaded." The engine's
panel shows the same before you press anything. While the compiler works the row says **"Building
on this PC"**, with no percentage. **"Cancel"** stops the compiler and every program it started and
removes what it made. A download that is cut off in the middle continues on the next try, but a file that
came in whole is not kept: after a cancel or a failure while the engine is being built, the next try
downloads the source again (about 159 MB for Edge0, 166 MB for PolyStrata and 11 MB for NInfer). The
message after a cancel says so: **"Nothing was kept. A new try downloads the source again and builds from
the start."**

The app builds with the tools that are already on the PC. It installs no compiler or CUDA Toolkit
and never asks for administrator rights; install what is missing with the system's package manager.
The "Needs" line of the panel says what the engine needs:

- **Edge0 and PolyStrata**: "Linux on a 64-bit PC and an NVIDIA RTX 20, 30, 40 or 50 series card
  with driver 580.65 or newer." and "The CUDA Toolkit 13 (nvcc), CMake 3.24 or newer, Ninja and a C++
  compiler must be installed on this PC. Inference Brain installs none of them."
- **NInfer**: "Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer." and
  "The CUDA Toolkit 13.1 or newer (nvcc), CMake 3.28 or newer, Ninja, a C++20 compiler, pkg-config
  and the development packages of FFmpeg, hwloc, liburing and libcurl must be installed on this PC.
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

- **Update**: installs a newer tested version. The current one is kept, so "Roll back" can restore
  it.
- **Repair**: installs the tested version again over a broken one.
- **Roll back to …**: returns to the version kept before the last update.
- **Switch to the …**: for llama.cpp, changes between its builds (for example CUDA and Vulkan).
- **Remove…**: removes the engine. Tick "Also delete its files" to free the disk space. An engine
  that models use cannot be removed until they use another one; "Move all … to … and remove" does
  both in one step when another build of the same engine is there.
- **Copy program path**.

Updating Strata installs the Qwen CUDA engine and Control 0.1.65 from release 0.2.19.
Existing model files and prepared packs stay in place. Each historical speed measurement names
the engine version used for that run. Upstream distributes separate executables for the
Strata versions of Hy4-Flash and Inkling 2 Mini.

PolyStrata's version 0.1.45-poly.9 is the one the app installs on Windows, and builds on Linux. Its makers built its
Windows engine but did not run it on Windows (they checked the same source on Linux); its row says
so. It also leaves 30 % of the processors to other programs, and when the model's parts outside the
graphics card do not fit in the free memory, it keeps the most used of them there and reads the
rest from the SSD. A PolyStrata 0.1.45-poly.7 you already have keeps running until you press
"Update", and "Roll back" returns to it.

vLLM's version 0.33.0 is the one the app installs on Windows, from the Windows port of vLLM. The
makers of that port tested it on an RTX 3090 only, not on an RTX 50 series card; its row says so
(0.29.0, the version before, had been run on an RTX 5090 by a tester). It brings PyTorch 2.14. A vLLM
0.29.0 you already have keeps running until you press "Update", and "Roll back" returns to it. The
steps for vLLM in WSL2 install vLLM's Linux build, which stays at 0.29.0 for now.

Basalt's version 0.5.5 is the one the app installs, on Linux and on Windows, from the release
archive of its makers; it is never built on this PC. The archive holds neither a Python
environment nor CUDA libraries, so the install brings the Python the server runs under, its PDF reader,
and the CUDA 13 runtime libraries: the DLLs beside the program on Windows, and on Linux the three
libraries in a folder of the install that the engine is started with, so the PC needs no CUDA 13 of its
own. Basalt requires an NVIDIA Blackwell GPU with compute capability 12.0 as its main card.
Inkling 2 Mini and Tencent Hy4-Flash have their own Basalt packs. The Hy4 file,
`Hy4-flash-NVFP4.basalt`, includes the Engram table, vision module and drafter. The SQ-64,
SQ-96 and SQ-128 names refer to Strata’s Hy4 packs.

## Newer, untested versions

Under "Versions", the switch **"Offer newer, untested versions"** lets the app offer newer versions
of the engines it installed. Tested versions stay pinned; an offer is never installed by itself.

## When an engine has no model on offer

"No model on offer" means Inference Brain has no model it can download for that engine on this PC
(PolyStrata, NInfer and Basalt, for example). You add one by hand under "Models" with "Add model":
see [adding models](adding-models.md).
