# The first start: the setup

On the first start the window opens on the **setup**. It checks your PC, recommends a model with a
matching engine, installs both and starts the model. At the end you get the three values an app
needs. You can leave the setup at any time with "Set up later" at the top; "Start setup" on the
Start screen brings you back.

The setup has seven steps. The usual way uses four of them; the steps "Engine", "Model" and
"Memory and speed" are marked "Only with ‘Choose manually’".

| Step | What it is for |
| --- | --- |
| Check this PC | Graphics card, memory, driver |
| Recommendation | Model and engine together |
| Engine | The program that runs models (only with "Choose manually") |
| Model | Matches the graphics card (only with "Choose manually") |
| Memory and speed | Can be changed later (only with "Choose manually") |
| Loading | Download and start |
| Done | Address for apps |

## Step 1: Check this PC

"A look at this PC" shows what the check found: the graphics card, its driver, the memory, and
WSL2 (only needed for some engines). If no graphics card is found, the step says models would run
on the processor, much slower.

Under "Installs from other programs" the setup lists what it found of LM Studio, the Hugging Face
cache or a `llama-server` already on this PC. Those files stay where they are and are not copied;
you can pick them later in the model step.

When the setup already has a recommendation for your PC, the window opens straight on step 2, with
a short line about your PC at the top ("PC details" shows the rest).

## Step 2: The recommendation

![The recommendation for this PC](../../images/setup-recommendation.png)

"Recommended for this PC" shows one top pick and up to three alternatives. Choose what you mostly
want under "Mostly for": "Everyday use" or "Coding".

Each suggestion carries a role:

- **Recommended**: the top pick. Its "Why" line says why: the best answers at a comfortable speed
  that fit this PC, the best answers that fit but come slowly, or the only model that fits.
- **Better answers**, **Faster**, **Longer memory**, **Smaller download**, **Also a good fit**:
  alternatives, each with the reason it is there.
- **Set up by hand**: a pair the setup cannot install by itself (for example an engine that needs
  a prepared model). It has no button; "Choose manually" leads there.

Under "Other engines" you find one suggestion per engine.

The last entry of the list is **"None of these – I’ll set it up myself"**. With it chosen, the button
reads **"Continue to engines"** and takes the same way as "Choose manually": choose the engine and
the model yourself, a model of your own too.

Below the list it says how many models were left out and why, such as "2 models of the list need
more memory than this PC has." Those models are listed under "Choose manually" with their engine,
with a warning (see below).

### What the facts mean

| Fact | What it says |
| --- | --- |
| Answers | How good the answers are, as the maintainer ranks the models: Basic, Good, Strong, Very strong. |
| Answer speed | How fast the answer is written, in tokens per second (a token is about three quarters of a word). See below. |
| Basis | What the speed rests on: "Measured on the same hardware", "Maintainer's recommendation" or "Estimated". Nothing is measured yet for a 24 GB card with about 48 GB of system memory; the order there (Swift IQ2_XS on top, IQ3_XXS as "Better answers") reads "Estimated". |
| Memory (context) | How much text the model keeps in view, in tokens. "lowered from … to fit" means the setup chose less so that it fits your card. |
| Runs on | "Graphics card · X of Y" when it fits the card, "X GB graphics card · Y GB system memory" when part of it stands in system memory (the experts of a large model, or the share a Basalt pack pins there from 4 GB), "Processor · X of Y system memory" when it runs on the processor. "Low-memory mode" means part of the model is read from the SSD while it answers, which can slow it down. |
| Download | The size of the files still to download. "None · the model is on this PC" when it is already here. |
| Images | Only for a model that can read images. "Reads images (Vision) · picture reader …, in the download" means the setup turns images on and fetches the picture reader with the model; "… picture reader already on this PC" means it is here. "Off at first · …" says why not: with the picture reader the memory would drop from … to …, it does not fit beside the model on this PC, or there is no room on the disk for it. Images can then be switched on on the model's page. A suggestion with images on carries the tag "Images". Edge0's picture reader runs on the processor and takes nothing of the card or of the memory the model needs, so the setup turns images on for an Edge0 suggestion on every PC; only a disk without room for the picture reader leaves them off. |
| Engine | The engine and whether it "installs by itself" or is already installed. |
| Licence | The licence the model's author states. Read it before you use the model. |

### Estimated or measured: the speed labels

- **"Fast · estimated", "Smooth · estimated", "Slow · estimated"**: nobody has measured this model
  on hardware like yours. The setup works the class out from the model's size and your card and
  memory. It is a guess, not a promise.
- **"N tokens/s · measured on the same hardware"**: this model was measured on a PC with the same
  card and memory class. The figure is a real measurement, but your PC can still differ.
- **"N tokens/s · measured on …" or "comparison measurement"**: measured on another PC, shown for
  comparison.
- After you have used a model on this PC for a while (at least three sessions and 2000 generated
  tokens), the setup and the Models screen show the speed **your own PC** measured.

If Windows cannot grow its page file enough for a model, the suggestion carries the caution "Page
file too small." with what helps: set the page file to "automatically manage" in the Windows
settings, or choose a smaller variant.

### Set up and start

Press **"Set up and start"**. The setup installs the engine, downloads the model, checks it and
starts it, in that order.

![The setup downloads and checks the model](../../images/setup-progress.png)

- You may close the window: the setup carries on in the notification area.
- **"Cancel setup"** deletes only what was newly downloaded. Files that were already on this PC,
  and the engine, stay.
- If a part fails, the setup says which one. **"Try again"** continues where it stopped; what is
  done stays done.
- If the picture reader could not be fetched, the model is ready all the same: the setup says "The
  model is ready. The picture reader could not be fetched; “Understand images” on the model’s page
  tries again." and shows what the tool said. It says the same when the setup left images off after
  all because the disk no longer had room for the picture reader once the model was down. If the
  draft layers (MTP) could not be set up either, the setup says both, each with what the tool said.
- If the memory check stops the start because the model does not fit, the button is
  **"Lower the memory"**: it takes you to the memory step, where you choose a smaller memory
  (context).
- If you quit the app during a download, the part that came in is kept. "Continue" under Models,
  "Suitable for this PC", goes on from there.

When it is done, "Continue" leads to the last step.

## "Choose manually": your own choice

"Choose manually" lets you choose the engine and the model yourself. Use it when you want a
particular engine, a model file you already have, or a model from Hugging Face.

### Engine

"Choose an engine" lists every engine, the best fit for this PC first, each with a "Why" and a
"Note" line. Engines that cannot run here are listed under "Not available on this PC" with the
reason. Choose one and press **"Install and continue"**, or "Continue" if it is already installed.

During “Downloading” you can see how much has arrived. When the total size is known, the bar
shows the percentage downloaded. Once the app can measure the transfer rate, it shows the speed
and, for a known size, the estimated download time remaining. “Verifying checksum”, “Unpacking”
and “Checking” describe work on this PC. For engines with several archives, another download may follow.

On a PC with a single RTX 4090, Basalt is unavailable even if an engine folder already exists.
The wizard omits the folder picker for Basalt.

If an engine is already on this PC (for example LM Studio's llama.cpp), you can use it instead:
"Use the llama-server found on this PC" or "Adopt an existing installation". Nothing is copied or
moved.

### Model

"Choose a model" shows, under "Offered for … on this PC", the models the setup can download for
that engine. The bars show how much of a model fits on the graphics card. The labels:

| Label | Meaning |
| --- | --- |
| Fits as measured | Fits the card with the memory (context) that was measured. |
| Fits with … of memory | Fits when the memory is set to this size. |
| Also uses system memory | Part of the model goes to system memory; it runs, but slower. |
| Needs the … build | The model needs a special build of the engine. |
| Fit not worked out yet | The size is not known yet. |

The models of this engine that probably do not fit this PC come after the ones that fit, with a
short warning and the figures, such as "Probably does not fit: needs 73 GB of system memory, this PC
has 47 GB". They are never recommended. "Set up" asks once; **"Set up anyway"** sets one up, "Cancel"
leaves it. Such a model may fail to load or be very slow.

Below that you can take a model you already have ("A file you already have"). The picker asks for
what the engine you chose reads: a GGUF file, a `.ninfer` file, a `.basalt` file or a model folder;
the button is **"Choose a file"**, or "Choose a folder" for engines that read folders. Or press
**"Search Hugging Face"** to find one. Then press **"Take this model"**.

**A model of your own for Strata.** Strata starts only models prepared (packed) for it. Inference
Brain prepares a GGUF file of your own when it is added; for the GSQ-RCO files of ISTA-DASLab and
Swift 1.5 that takes a few seconds, for other files (such as Unsloth's) a few minutes. Strata runs
Qwen3.8 Flash Next models only (the original, Swift 1.5, the Coder and Unsloth's files). Any other
file, Qwen3.6-35B-A3B included, is refused when it is added, with the reason; it runs with
llama.cpp.

If the chosen engine cannot read the file as it is, the step says so; go back and choose
llama.cpp, or see [adding models](adding-models.md).

### Memory and speed

Two settings are enough to start; both can be changed later on the model's page:

- **Memory (context)**: how much text the model keeps in view. More memory needs more graphics
  memory. The slider has the stops "Chat", "Report" and "Book".
- **Preset**: "Quality", "Balanced" or "Speed" (see [a model's page](model-page.md)).

The estimate beside it shows whether it fits the card. Press **"Set up"**.

## Loading

"Setting up" shows the engine, the download and the start. It takes a few minutes. You can close
the window or press "Continue in the background"; the address and the key are already fixed, so
you can set up your apps now.

## Done

The last step shows the three values an app needs: **Address**, **Model** and **Key**, each with a
copy button, and a "Test" that sends one short message. How to use them is in
[connect an app](connect-apps.md).

The step also asks for your electricity price (to show costs later; "Later" skips it) and says
that Inference Brain now starts with Windows. **"Go to the overview"** opens the Start screen.

Next: [the Start screen](home.md).
