# The Engines screen

"Engines" (under "Advanced" in the sidebar) shows every engine in one place: which are installed,
which version the app installs, and which models use each. An engine is the program that runs a
model; [the overview](overview.md#the-engines) says what each one is for.

![The Engines screen](../../images/engines.png)

Engines are installed one at a time and only when you ask. The setup installs the one it needs.

The engines come in two tiers. **llama.cpp, Strata and Edge0** are the core: they are set up with a
model by one button, started and measured. **vLLM, FreeToken, PolyStrata and NInfer** carry the tag
**"Preview"**: they run, but are less tested and mostly need a model of your own. None is hidden.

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
3. Press **"Install"**. Progress shows as "Downloading", "Verifying", "Unpacking", "Checking" and
   "Done".

No model is loaded by an install. If you cancel, what was downloaded is kept, and a new try
continues where it stopped. Some installs are large: vLLM and FreeToken on Windows bring their own
Python and CUDA libraries (several gigabytes).

Some engines need a supported NVIDIA card and driver. The app refuses an install the driver of
this PC is too old for and says which driver is needed. NInfer's Windows port needs an RTX 5090.
llama.cpp's CUDA build needs driver 620 or newer on Windows; with an older driver the app installs
the Vulkan build and says that a driver update brings CUDA. A CUDA build installed before keeps
running; after the driver update the row offers "Switch to the CUDA build".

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

Updating Strata keeps the models already set up for it: the new version prepares a model with the same
tools, so nothing is prepared or downloaded again. The measured speeds the setup shows for Strata's
models were taken with the version before (0.1.57), and the setup names that version beside them.

PolyStrata's version 0.1.45-poly.9 is the one the app installs on Windows. Its makers built its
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

## Newer, untested versions

Under "Versions", the switch **"Offer newer, untested versions"** lets the app offer newer versions
of the engines it installed. Tested versions stay pinned; an offer is never installed by itself.

## When an engine has no model on offer

"No model on offer" means Inference Brain has no model it can download for that engine on this PC
(PolyStrata and NInfer, for example). You add one by hand under "Models" with "Add model":
see [adding models](adding-models.md).
