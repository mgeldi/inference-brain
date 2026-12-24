# Add more models and engines

You can have many models on this PC. One runs at a time; an app switches by naming another one
([running models](running-models.md)).

Open **Models → Browse by engine** and choose an engine to see its model catalog.

## Choose by engine

When you already know which engine you want, start at **Engines → Models** in its group. Its catalog shows the published models and quants alongside the cards you have already added for that engine. See [Models for one engine](engines.md#models-for-one-engine).

## A model the app recommends

1. Open **Models**. Below your list, "Suitable for this PC" shows the recommended models and tested
   suggestions for this PC.
2. Press **"Set up"** for a recommended model: the app installs its engine if needed, downloads the
   model and starts it, as the [first start](first-start.md) does. Or press **"Download"** for a
   tested suggestion.

## A model from Hugging Face

1. Open **Models** and press **"Add model"**. One window holds everything: the models the app knows,
   Hugging Face and your own files. (In the setup the same search is behind "Search Hugging Face".)
2. The list shows each model once, with the engines that run it on this PC, whether it fits and its
   size. "Ready to use" stands first, then "Engine update needed" and "Engine not installed yet".
   Models that only run on engines this PC cannot use are left out; a line under the list says how
   many. For example, Basalt needs an NVIDIA Blackwell card.
   - Type to filter the list by model, edition, quant or engine. "Engine" and **"Only what fits"**
     narrow it further. Typing sends nothing.
   - Press Enter or **"Search Hugging Face"** to look there too: the hits appear under the list. The
     search finds GGUF, Strata, Basalt and NInfer files, what is trending first.
   - An exact `owner/repository` or a huggingface.co link opens that model directly.
   Click a model to choose its **Edition** (the original or, for example, an uncensored one), its
   **Engine** and its **Version**. An engine that does not run here is greyed out, with the reason.
3. Check the selected file and download size. For a general GGUF search the app suggests a quant by
   file size. A listed model starts with the largest version that fits. If the engine needs an update, the window
   names the required version. Open **Engines** to update it before downloading the model.
   Searching by repository also identifies listed Basalt packs. For example, “Listed as compatible with Basalt 0.6.0 or later” is the catalog requirement for the selected file.
   When several installed engines read the file, **"Engine"** under the versions says which one runs the
   model. llama.cpp is preselected for a GGUF file; choose Strata there, for example, for a model that a
   Strata update has just added.
4. Check the **Licence**. A model whose page records no licence is not downloaded. A **"Gated"**
   model needs a Hugging Face token of an account the author approved: "Add a token" saves it in
   the Windows Credential Manager.
5. Press **"Download"**. The app contacts huggingface.co, downloads the file, checks it against the
   checksum Hugging Face publishes, moves it into the models folder and adds it to your models. You
   can close the window; the download goes on.

If the engine refuses the finished file, the window shows its reason and keeps the file. **"Add with …"**
hands it to another installed engine that reads it, without a second download. Strata, for example, runs Mistral 5
Nano Preview only from its own `.strata` packs; its GGUF files run with llama.cpp.

For a reviewed community build, the catalog compares the published SHA-256 of every weight shard with the version checked for the selected engine. If the publisher replaces a shard, the window identifies the change. During download, the app verifies the bytes of each shard, including a file already present in the download folder.

A repository that lists a picture reader (a projector file) carries the tag **"Images"**, in the
results and when it is open. After the download one line says what became of the picture reader:
"Reads images: the picture reader was fetched with it." (images are on), "Images are off: the
picture reader does not fit easily. “Understand images” on the model’s page switches them on." or
"The picture reader could not be fetched. The model works without it; “Understand images” on its
page tries again." Images can be switched on later on the model's page ([Understand images
(Vision)](model-page.md#understand-images-vision)).

If the chosen version is larger than the graphics card, the app warns you and asks "Download it
anyway". It then runs only with part of it in system memory, slower, or not at all.

### A whole model folder (Edge0)

A repository that is a whole model folder for the Edge0 engine (it holds `model.json`,
`experts.bin` and two GGUF files among many other files) is not a set of versions. Its result
carries the tag **"Edge0 folder"** and the size of the whole folder ("105 GB in 20 files"); it has
no bar and no version to pick.

The folder holds the picture reader of the model (`mmproj-BF16.gguf`), so the result and the open
page carry the tag **"Images"**, as those of any other model that reads images.

The verdict beside the size is "Folder fits this PC" or "Too big for this PC" where a setup entry
of the app states the memory of this very folder (a measurement), and **"Likely fits this PC"** or
**"Likely does not fit this PC"** for every other folder. The app worked it out from the folder's
file sizes by the rule of the memory check at the start, with the engine's own memory as measured
for the model the app ships (context 131,072 tokens), and it is not measured on this PC. "Fit not
known" stays for a PC whose memory the app cannot read.

The open page has **one button**, **"Download and set up (105 GB)"**, and says above it what it
does:

- where the folder comes from ("From huggingface.co/Edge0/Edge0-145B-NVFP4."), the size in files
  and the fit;
- the engine: "Edge0 is installed."; or, when it is not, how it gets onto this PC:
  - "Edge0 is not installed yet and is set up first (on Linux it is built from source, a few
    minutes)." where the app compiles it from pinned source (Linux),
  - "Edge0 is not installed yet and is set up first (30.0 MB to download)." where it downloads a
    verified archive (Windows),
  - and just "Edge0 is not installed yet and is set up first." for the moment before the app has
    read its install plan;
- how every file is checked: "Every file is checked against what Hugging Face states for it
  (commit cf4c3d9)."
  - A file that Hugging Face keeps in LFS is checked against the SHA-256 it publishes.
  - A small file it keeps in git has no SHA-256 there: the app fetches its bytes at that commit,
    checks their length and the git object id Hugging Face lists for the file, and checks the
    download against the SHA-256 of exactly those bytes.
  - A git object id guards against a damaged or changed transfer; it says nothing about who made
    the file, and neither does the SHA-256 Hugging Face publishes.
  - Every file is checked before the model is added to your models: a file that is already in the
    models folder under the right name and size is read through and must match too, and the setup
    stops without touching it if it does not.
  - The added model records the folder and the repository it came from, not the checksums; the
    setup's log names the commit and says how many files were checked;
- what the button does: "Downloads the 20 files of the folder into your models folder, checks each
  one, sets up the Edge0 engine if it is missing, adds the model and starts it."

Files that are already whole in the models folder are not downloaded again ("… of it is already in
the models folder and is not downloaded again."), and neither is what an interrupted download left
unfinished: the size on the button is what is still to download, and when every file is there the
button says **"Set up"**. The disk check is made on that size plus 1 GiB of room, the same check the
setup makes when you press, so a download that was interrupted can always be continued on a disk
that has room for the rest. When the app judges that the
folder likely does not fit this PC, the button waits for the box **"Download it anyway"**.

The button is off, with the reason above it, when:

- the model page records no licence;
- Hugging Face names no commit for the repository ("Hugging Face names no commit for this
  repository, so its files cannot be checked.");
- the folder lacks a file Edge0 needs ("The folder lacks … which Edge0 needs.");
- Edge0 does not run on this PC;
- the models disk has less room than the download needs ("Not enough disk space: … still to
  download, … free.");
- or another setup is running.

Press it and the page shows the same progress card as the first start: "Reading the folder's file
list …". Then the three rows **Engine** (on Linux "Building the engine on this PC", a few
minutes; on Windows the download of the engine), **Model** ("Downloading · 26.3 of 105 GB · 25 %" over all files of the folder, then
the checking and "Adding the model") and **Start**.

**"Cancel download"** stops it. What that leaves depends on where the setup was: while the folder's file list is read, or while the engine is set
up, nothing of the model had been downloaded; while a file is coming down, the file that is being
downloaded is deleted. The files that are whole stay in the models folder, and a new press
continues from them.

At the end the page says "Edge0-145B-NVFP4 is added to your models."
as for a single file; **"Done"** opens the model's page ([model page](model-page.md)), where
Start and Load are, and "Back to results" returns to the list.

If another model runs, the Start row says "Not started: another model is running". A setup that fails after the model was added
(the start) says "The model was added but not started".

Closing the panel does not stop the setup,
and opening "Add model" again shows the setup that runs, with its progress and its
cancel, even while it is only reading the folder's file list; while another folder's setup runs,
this page says "Another setup is running."

Where something is wrong the app says so before anything is downloaded, under "The folder was not
set up":

- "The repository changed on Hugging Face since it was listed. Search again, then start the
  download."
- "Edge0 as this app sets it up does not run this model (…). Nothing was downloaded." (the model
  list is the one of the Edge0 version the app installs, not of one that may be installed already)
- "… cannot be written: …" for a file name the app cannot write as a file, and (on Windows) "A file
  of the folder would have a path of … characters, and Windows opens at most …": put the models
  folder higher in the filesystem, then start again.
- "… cannot be checked: Hugging Face publishes no SHA-256 for it. Nothing was downloaded."
- "… did not arrive as Hugging Face lists it. Nothing was written. A damaged download or a file
  that changed on Hugging Face can cause this; try again later."
- "Not enough disk space: … still to download, … free."

A folder that is already on this PC is added without any download with **"Add model"**, **"File on
this PC"**, "Choose folder".

## A model file you already have

Use this for a model you downloaded yourself, for example in LM Studio.

1. Open **Models**, press **"Add model"**, then **"File on this PC"**. Pasting a path into
   the search field and pressing Enter opens the same form.
2. **Model file or folder**: "Choose file" for a `.gguf` file, "Choose folder" for a folder model.
3. **Name**: how it is shown in the lists; the short key apps can use is made from it.
4. **Engine**: the engine that runs it. Only installed engines are offered; install one first under
   [Engines](engines.md) if needed.
5. **Memory (context)**: in tokens. You can change it later on the model's page.
6. Press **"Add model"**.

Nothing is copied, moved or deleted: the model stays where it is. If the file is already the model
of another card, the app says so and offers "Open that card". A file that is only named like a
GGUF, is empty or is incomplete is refused with a sentence that says which.

### Which engine reads which file

| Engine | What you can add |
| --- | --- |
| llama.cpp | Any GGUF file (also split into parts). The safe choice for your own files. The current build also reads Mistral 5 Nano Preview's MXFP4 and Q2_K GGUFs and Muse 1.5 Glimmer; with the matching picture reader they also read images. |
| PolyStrata | A GGUF for the strata-poly engine. The app extracts its tokenizer on local add and after a verified Hub download. The 0.2.20-poly.17 build adds text support for Inkling 2 Mini (Unsloth UD-Q4_K_XL) and Groot 19B-A3B 261023 (Bartowski Q4_K_M). |
| Strata | Choose Qwen4 in the Strata engine catalog to download the pack together with its lookup table, tokenizer and draft layer. Detail below |
| Edge0 | The released Edge0 model folder, as provided. "Add model" downloads and sets up such a folder (see above). |
| Basalt | One `.basalt` pack. Detail below |
| NInfer | A version 3 `.ninfer` artifact. The Linux RTX 5090 build accepts compatible Qwen4 v3 conversions and fine-tunes. Select the local `.ninfer` file. DFlash2 and vision require their corresponding components in that artifact. The build also supports Inkling-2-Mini, distributed as `neroued/Inkling-2-Mini-NInfer/inkling2_mini.ninfer`. |
| vLLM | A Hugging Face model folder with its config, tokenizer and weights. vLLM 0.34 adds chat models including Ripple-65B Preview, MiniMax-M3.1-Flash, Mistral Large 4 and ZAYA1. Check each model’s hardware requirements. |
| FreeToken | An FTW or Hugging Face model folder, or a supported GGUF model file. The setup wizard offers both file and folder selection. Gemma 4 E2B and E4B support text in 0.2.3. Flint and Ripple-65B Preview also have GGUF loaders. For DeepSeek V4.1 Flash, the Engram weights must be embedded in the GGUF or its shard series. A separate Engram file is not loaded by FreeToken 0.2.5. |

Detail of the rows marked "Detail below", one per row:

- Strata: A model that is not named here is given to the installed Strata’s own setup, which prepares
  every model that version supports. Qwen3.8 Flash Next GGUFs are prepared into packs. Muse 1.5 Glimmer GGUFs run as they are,
  also edited ones. For Qwen4-35B-A3B choose a two-shard GGUF or a Compact, Balanced or Ultra
  .strata pack; v3 and abliterated packs work too when the lookup table and the `tokenizer` folder of
  the original repository lie beside them. For Inkling 2 Mini choose a released
  SQ-10, SQ-15 or SQv2-20 .strata pack, or the GSQ-RCO IQ3_S or Unsloth UD-Q4_K_XL GGUF. On the
  first Inkling add, managed Strata downloads its separate native engine (444–663 MB, depending on
  the system and CUDA variant) and tokenizer data (26 MB). This integration runs text chat with
  drafting off. Strata’s upstream setup supports the separate vision shard and optional DFlash 2
  drafter.
- Basalt: The official Inkling 2 Mini MX8 pack requires Basalt 0.5.6 or later. The Uncensored MX8
  pack by ykarout requires 0.6.0 for its embedded DFlash2 drafter. Basalt 0.6.1 adds the official
  Qwen3.6-35B-A3B NVFP4 pack. Basalt 0.7.1 adds the official Qwen4-35B-A3B NVFP4 pack, which reads
  images and needs about 21 GiB on the graphics card. Basalt 0.9.0 adds the official Mistral 5 Nano Preview MXFP4 pack
  (`Mistral-5-Nano-Preview-MXFP4.basalt`), which holds its MTP drafter and picture reader inside; it
  needs a 32 GB Blackwell card and system RAM about the size of the 55.15 GiB file. Basalt 0.6 also
  reads Gemma 4 IT 12B, 26B A4B and 31B, and ERNIE 5.5 Flash Preview. The 26B A4B and 31B packs
  include vision. The 12B and ERNIE packs are text-only. ERNIE downloads about 167 GB and upstream
  recommends 192 GB of system RAM with a 16–32 GB GPU.

With vLLM 0.34 or later installed, open **Models → Add model**, set **Engine** to vLLM and choose a model. This registers its Hugging Face model ID. vLLM downloads the weights on the first start. Choose **“File on this PC”** for weights already on your PC.

For another chat or vision-language checkpoint that vLLM supports, including models from earlier releases, type its exact `owner/repository` ID and choose **“Add … by ID for vLLM”**. Custom IDs use the normal vLLM arguments. The listed releases set their reasoning and tool parsers.

Liquid’s LFM3 example uses a 4,096-token context. ZAYA1 uses BF16 and a float32 Mamba cache. Ripple’s BF16 weights alone occupy about 130 GB. MiniMax-M3.1-Flash requires a block size of 128, set by the release choice. Its documented configurations use four datacenter Blackwell GPUs or eight Hopper GPUs with hardware-specific KV and attention settings. The selected Mistral Large 4 FP8 checkpoint has about 1.06 TB of weights. For multi-GPU deployments, set the matching tensor parallelism and other raw arguments under **Expert** before starting. [Liquid’s vLLM guide](https://docs.liquid.ai/deployment/gpu-inference/vllm) · [MiniMax serving configurations](https://recipes.vllm.ai/MiniMaxAI/MiniMax-M3.1-Flash) · [Mistral Large 4 serving configurations](https://recipes.vllm.ai/mistralai/Mistral-Large-4-1T-A52B)

The Engines screen shows the same under "Model files" for each engine.

## More engines

Open [Engines](engines.md), click an engine that is "Not installed" and press "Install the tested
version". Or adopt one you already have with "Adopt existing". A model moves to another engine on
its own page, in the "Engine" card.

## Where models are kept

| What | Where on Windows |
| --- | --- |
| Downloaded models | `%LOCALAPPDATA%\InferenceBrain\models\<author>\<repository>\<file>` |
| Downloads not finished yet | `%LOCALAPPDATA%\InferenceBrain\staging\` |
| Engines | `%LOCALAPPDATA%\InferenceBrain\` (in their own folders) |
| Models you added from elsewhere | where they were; the app only remembers the path |

**"Open models folder"** at the top of Models shows the folder in the file manager, with everything that lies
in it. Settings, General, **"Models folder"** changes where the app looks for model files. A model's page
shows its file's path in the "File" card ("Copy path").

## Remove a model

In the model's menu on Models: **"Remove…"** takes it off the list and keeps the file unless you
tick "Also delete the model file"; the dialog then says "Its picture reader goes with it, unless
another model uses it too." and the model's picture reader goes with it. Roles that point to the model
are removed too; the dialog names them. If you deleted or moved the file yourself, "Remove…" just
clears the entry, and offers "Also delete what was prepared for it" when the engine had a prepared
folder. **"Archive…"** deletes the model's files but keeps the card with
its settings and speed history, so "Download again" can bring it back. A file outside the models
folder is never deleted by the archive; the folder prepared for its engine in the models folder
(Strata's `.prepared`) is. The dialog lists every file with its size, shard by shard.
