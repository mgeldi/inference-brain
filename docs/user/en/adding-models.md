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
   [glossary](glossary.md#quant). The line "Why this one" explains the pick.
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

A repository that is a whole model folder for the Edge0 engine (it holds `model.json`,
`experts.bin` and two GGUF files among about seventy files) is not a set of versions. Its result
carries the tag **"Edge0 folder"** and the size of the whole folder ("98.1 GB in 68 files"); it has
no "Images" tag, no bar and no version to pick, and nothing is downloaded from it here, because no
single file of the folder is a model. The open page says how to add it: press **"Set up"** on
**"Edge0 145B Q3_K"** under Models, "Suitable for this PC" (the one Edge0 folder that has a setup
entry), or add a folder that is already on this PC with **"Add model"**, **"On this PC"**, "Choose
folder". The verdict beside the size is the setup entry's own ("Folder fits this PC" or "Too big for
this PC"), and "Fit not known" for a folder no entry sets up. Hugging Face keeps the small files of
such a folder in git and publishes no checksum for them, so this app does not download a folder
whose files it cannot check.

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
| Edge0 | The released Edge0 model folder, as provided. A folder on Hugging Face is not downloaded from the Hugging Face tab (see above). |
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
