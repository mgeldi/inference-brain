# Add more models and engines

You can have many models on this PC. One runs at a time; an app switches by naming another one
([running models](running-models.md)).

## A model the app recommends

1. Open **Models**. Below your list, "Suitable for this PC" shows the recommended models and tested
   suggestions for this PC.
2. Press **"Set up"** for a recommended model: the app installs its engine if needed, downloads the
   model and starts it, as the [first start](first-start.md) does. Or press **"Download"** for a
   tested suggestion.

## A model from Hugging Face

1. Open **Models** and press **"Add model"**, then the tab **"Hugging Face"**. (In the setup the
   same search is behind "Search Hugging Face".)
2. Type the name of a model or an author and press **"Search"**. Only repositories with GGUF files
   are listed, so this route is for engines that read GGUF files (llama.cpp first of all).
3. Open a result. Under **"Version (quant)"** the app has picked the version that fits this PC
   ("Chosen by file size"). A smaller quant is a smaller file with slightly worse answers; see
   [glossary](glossary.md#quant). The line "Why this one" explains the pick. On a PC with no
   graphics card the pick keeps 4 GiB of the system memory free, or 5 % of it on a large PC.
4. Check the **Licence**. A model whose page records no licence is not downloaded. A **"Gated"**
   model needs a Hugging Face token of an account the author approved: "Add a token" saves it in
   the Windows Credential Manager.
5. Press **"Download"**. The app contacts huggingface.co, downloads the file, checks it against the
   checksum Hugging Face publishes, moves it into the models folder and adds it to your models. You
   can close the panel; the download goes on.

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
no bar and no version to pick. The folder holds the picture reader of the model (`mmproj-BF16.gguf`),
so the result and the open page carry the tag **"Images"**, as those of any other model that reads
images. The verdict beside the size is "Folder fits this PC" or "Too big for this PC" where a setup
entry of the app states the memory of this very folder (a measurement), and **"Likely fits this PC"** or **"Likely does not fit this
PC"** for every other folder: the app worked it out from the folder's file sizes by the rule of the
memory check at the start, with the engine's own memory as measured for the model the app ships
(context 131,072 tokens), and it is not measured on this PC. "Fit not known" stays for a PC whose
memory the app cannot read.

The open page has **one button**, **"Download and set up (105 GB)"**, and says above it what it
does:

- where the folder comes from ("From huggingface.co/Edge0/Edge0-145B-NVFP4."), the size in files
  and the fit;
- the engine: "Edge0 is installed."; or, when it is not, how it gets onto this PC: "Edge0 is not
  installed yet and is set up first (on Linux it is built from source, a few minutes)." where the
  app compiles it from pinned source (Linux), "Edge0 is not installed yet and is set up first
  (30.0 MB to download)." where it downloads a verified archive (Windows), and just "Edge0 is not
  installed yet and is set up first." for the moment before the app has read its install plan;
- how every file is checked: "Every file is checked against what Hugging Face states for it
  (commit cf4c3d9)." A file that Hugging Face keeps in LFS is checked against the SHA-256 it
  publishes. A small file it keeps in git has no SHA-256 there: the app fetches its bytes at that
  commit, checks their length and the git object id Hugging Face lists for the file, and checks
  the download against the SHA-256 of exactly those bytes. A git object id guards against a damaged
  or changed transfer; it says nothing about who made the file, and neither does the SHA-256 Hugging
  Face publishes. Every file is checked before the model is added to your models: a file that is
  already in the models folder under the right name and size is read through and must match too,
  and the setup stops without touching it if it does not. The added model records the folder and
  the repository it came from, not the checksums; the setup's log names the commit and says how
  many files were checked;
- what the button does: "Downloads the 20 files of the folder into your models folder, checks each
  one, sets up the Edge0 engine if it is missing, adds the model and starts it."

Files that are already whole in the models folder are not downloaded again ("… of it is already in
the models folder and is not downloaded again."), and neither is what an interrupted download left
unfinished: the size on the button is what is still to download, and when every file is there the
button says **"Set up"**. The disk check is made on that size plus 1 GiB of room, the same check the
setup makes when you press, so a download that was interrupted can always be continued on a disk
that has room for the rest. When the app judges that the
folder likely does not fit this PC, the button waits for the box **"Download it anyway"**.

The button is off, with the reason above it, when the model page records no licence; Hugging Face
names no commit for the repository ("Hugging Face names no commit for this repository, so its files
cannot be checked."); the folder lacks a file Edge0 needs ("The folder lacks … which Edge0
needs."); Edge0 does not run on this PC; the models disk has less room than the download needs
("Not enough disk space: … still to download, … free."); or another setup is running.

Press it and the page shows the same progress card as the first start: "Reading the folder's file
list …", then the three rows **Engine** (on Linux "Building the engine on this PC", a few
minutes; on Windows the download of the engine), **Model** ("Downloading · 26.3 of 105 GB · 25 %" over all files of the folder, then
the checking and "Adding the model") and **Start**. **"Cancel download"** stops it. What that leaves
depends on where the setup was: while the folder's file list is read, or while the engine is set
up, nothing of the model had been downloaded; while a file is coming down, the file that is being
downloaded is deleted. The files that are whole stay in the models folder, and a new press
continues from them. At the end the page says "Edge0-145B-NVFP4 is added to your models."
as for a single file; **"Done"** opens the model's page ([model page](model-page.md)), where
Start and Load are, and "Back to results" returns to the list. If another model runs, the Start
row says "Not started: another model is running". A setup that fails after the model was added
(the start) says "The model was added but not started". Closing the panel does not stop the setup,
and opening the Hugging Face tab again shows the setup that runs, with its progress and its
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

A folder that is already on this PC is added without any download with **"Add model"**, **"On this
PC"**, "Choose folder".

## A model file you already have

Use this for a model you downloaded yourself, for example in LM Studio.

1. Open **Models**, press **"Add model"**, tab **"On this PC"**.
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
| llama.cpp | Any GGUF file (also split into parts). The safe choice for your own files. |
| PolyStrata | A single GGUF file (split parts allowed) of a MoE model; the app prepares the tokenizer folder the engine needs. |
| Strata | A GGUF file of a Qwen3.8 Flash Next model (the original, Swift 1.5, the Coder, Unsloth's files; split parts allowed). Strata needs a pack prepared from it: the app writes it when the file is added (seconds for the GSQ-RCO files, minutes for others) and chooses the settings for this PC. Other models, Qwen3.6-35B-A3B included, are refused with the reason; choose llama.cpp for them. |
| Edge0 | The released Edge0 model folder, as provided. The Hugging Face tab downloads and sets up such a folder (see above). |
| Basalt | A single `.basalt` file: the weights, the tokenizer, the chat template, the drafter and the picture reader are inside it, and nothing is unpacked from it. There is no second file to choose, and no other engine reads the file. |
| NInfer | A `.ninfer` file of format version 3. |
| vLLM | A model folder as Hugging Face publishes it: `config.json` and the tokenizer beside the `.safetensors` files. |
| FreeToken | A model folder in the format FreeToken reads. |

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

Settings, General, **"Models folder"** changes where the app looks for model files. A model's page
shows its file's path in the "File" card ("Copy path").

## Remove a model

In the model's menu on Models: **"Remove…"** takes it off the list and keeps the file unless you
tick "Also delete the model file"; the dialog then says "Its picture reader goes with it, unless
another model uses it too." and the model's picture reader goes with it. **"Archive…"** deletes the model's files but keeps the card with
its settings and speed history, so "Download again" can bring it back. A file outside the models
folder is never deleted by the archive; the folder prepared for its engine in the models folder
(Strata's `.prepared`) is. The dialog lists every file with its size, shard by shard.
