# The Models screen

"Models" lists the models on this PC, each with a verdict on whether it fits, and below them the
models that would suit this PC.

![The Models screen with two installed models and suggestions](../../images/models.png)

## The list

At the top: "Add model" ([adding models](adding-models.md)), a filter ("All", "Ready to start",
"Needs attention", "Archive"), a search field ("Name, key or repo"), the sort order and the view
("Cards" or "List"). The line "Judged for a … graphics card and … of memory" says which hardware
the verdicts are for.

Each model shows its name, size, engine, memory (context), the tag "Images" when it reads images
(see [Understand images](model-page.md#understand-images-vision)) and a **bar**: the part on the graphics
card, the part in system memory (slower) and the part that does not fit. All bars use one scale,
with a mark at the card's limit. The legend under the cards explains the colours.

### The verdicts

| Verdict | Meaning | What to do |
| --- | --- | --- |
| Fits the graphics card | The whole model and its memory fit on the card. | Nothing. |
| Also uses system memory | Part of the model goes to system memory. It runs, but slower. | Fine for large MoE models; otherwise lower the memory on its page. |
| Does not fit · … too much | With its current settings the model needs more memory than this PC can give it. | Lower the memory (context) on the model's page, move part to system memory if the engine can, or choose a smaller version. |
| Engine missing: … is not installed | The engine for this model is not on this PC. | "Set up …" opens Engines. |
| Not on this PC | The model's file is not there (moved or deleted). | "Choose file…" in its menu, or remove the card. |
| The model file is damaged or no model | The file cannot be read as a model. | Download it again, or remove the card. |
| Not judged yet | The background service has not worked it out yet. | Wait a moment. |

"Reserve for screen and browser: … MiB stated, the setup uses … MiB." appears on a Strata model
whose setting leaves less graphics memory free for Windows than the setup would. It still starts;
see [troubleshooting](troubleshooting.md#the-screen-flickers-or-stutters-while-a-model-runs).

A quiet line such as "⌀ 120 t/s decode · 98 t/s prompt · 4 sessions" is the average speed this
PC measured for the model; "Not measured yet" until it has run.

### The buttons

- **Load** starts the model when none runs; **Switch** replaces the running model with this one.
- A click on the card opens [the model's page](model-page.md).
- The menu ("More actions for …") holds:
  - **Set as default**: the model that loads when none was chosen yet.
  - **Make it faster (load MTP · …)**: downloads the draft layers of a model that has them (see
    [glossary](glossary.md#mtp)).
  - **Remove…**: takes the model off the list. Its file stays on this PC unless you tick "Also
    delete the model file"; the dialog then says "Its picture reader goes with it, unless another
    model uses it too." A loaded model must be unloaded first.
  - **Archive…**: keeps the card as a reference (settings, speed history) and deletes the model's
    files, the folder prepared for its engine (Strata) included. An archived card can be brought back with "Download again" or "Choose file…".

If a start is refused, a box "… could not be loaded" says why, for example that the engine is
missing ("Set up the engine") or the file is gone.

## Suitable for this PC

Below the list, "Suitable for this PC" shows the recommended models and the tested suggestions for
this PC, each with its size and fit:

- **Set up**: the same one-button setup as in the [first start](first-start.md): engine, download,
  start.
- **Download**: download a tested model from Hugging Face.
- **Open**: the model is already here; open its page and its recipe.
- **Continue**: a setup or download that was interrupted when the app closed goes on from the files
  already there.
- **Search all models**: opens the Hugging Face search.

## Downloads

Running downloads show their progress on the card ("Downloading … of …", "Cancel download"). A
download that the app's end cut off shows "Interrupted download" with **"Continue"** (picks up where
it stopped) and **"Discard"** (deletes the partial file).
