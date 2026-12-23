# A model's page

A click on a model in "Models" opens its page. It holds the settings of that one model ("Applies to
this model only") and an estimate of the memory it needs.

![A model's page with the memory (context) and the memory it needs](../../images/model-detail.png)

At the top right, "Simple" and "Expert" switch the detail level. Simple holds the everyday
settings described here; Expert adds the engine's own settings and raw arguments.

## The head

The model's name, its state ("Not loaded", or the state it runs in, "with … memory"), and:

- **Start** when no model runs, **Switch to this model** when another one runs, **Save and start**
  when you changed something.
- **Unload**: stops the model and frees the graphics card.

For a recognized Basalt pack, the file card shows the compatible Basalt version from the catalog. The memory estimate describes whether the selected settings fit this PC.

## Memory (context)

"Memory" is how much text the model keeps in view at once: the conversation and any files you send.
More memory needs more GPU memory. The value is in tokens (a token is about three quarters of a
word).

- The slider has the stops **Chat**, **Report** and **Book**, and **Bookshelf** at a million tokens
  for a model that reaches that far. The value reads "256K", "512K" or "1M". The line below it says
  what that holds, for example "About … words per request, a whole book." or "…, several books."
- **Exact size (tokens)** takes any whole number up to what the model reads, or up to the end of the
  extended memory where one is offered (below).
- "Running with … now." shows the memory the running model was started with when it differs.

For a Strata model the slider starts from what the model file reads (for Qwen3.8 Flash Next and Swift
1.5 "256K", 262,144 tokens), a model of your own that was prepared when it was added too, and carries
on past it where the page offers an extended memory (below). The pack does not depend on the
memory: another value only needs a restart. The estimate beside it says whether it fits; a long
memory takes room on the card from the experts, so the model runs a little slower.

Every engine takes the memory at its start (llama.cpp, vLLM, NInfer, FreeToken, Strata, PolyStrata,
Edge0 and Basalt), so the slider moves on every model page, and a change applies at the next start
(a running model restarts for it).

The slider stops at the length the model's own header states, or further where an extended memory is
on offer (below): the GGUF of a llama.cpp, Strata or PolyStrata model, the `config.json` of a vLLM
or FreeToken folder, the skeleton of an Edge0 folder (262,144 tokens for Edge0 145B, "256K", with
nothing longer on offer). Where the file states none, the slider offers its whole ladder and
**Exact size (tokens)** takes any whole number the engine accepts.

For Basalt v2 packs, the slider reads the context length from the pack itself. Inkling 2 Mini
Uncensored offers **1M** (1,048,576 tokens) on its model page, including for previously added files.
Selecting 1M uses the model's native context and needs no YaRN settings.

The slider shows tokens per request. In Basalt 0.6, 128K gives each request a limit of 131,072
tokens even when several requests run at once. Older Basalt versions divide the launch context
across slots by default. The editor allows up to 1,048,576 tokens per request. The pack, its RoPE
settings and available memory determine which length can run. A request longer than its slot allows
receives HTTP 400 with the limit.

A page of an engine that offers no memory setting would say "This engine does not offer a memory
setting here. It runs with the memory the model is set up with."; none does today. If an expert
setting sets the memory, the page says "Set by raw argument" and points to Expert.

### Memory beyond the trained length

How far the slider goes depends on the model. It ends where the model's makers describe it reaching
(for the Qwen cards "extensible up to 1,000,000 tokens" is the stop "1M", the ×4 stop of their
recipe), never where an engine merely could go.

- **A model whose file states a long length** (524,288 or 1,048,576 tokens) has the longer slider
  with the stops "512K" and "1M". Nothing is marked: that is the model's own length.
- **A model with an extended memory on offer.** For some models and engines there is a described
  way to stretch the memory past the length the model was trained for (YaRN scaling).
  - The slider then carries on past a mark at that length, with the stops of twice and four times
    the length the model was trained for: "512K" and "1M" for most, "64K" and "128K" for Qwen3 4B
    to 32B (trained for "32K", whose file states "40K"). The stops after the mark are in italics,
    and the value carries the badge "Extended" while the memory is stretched.
  - The line under the slider names the length the model was trained for ("Past the 32K this model
    was trained for.") and says who describes the extension. "Its makers describe this extension
    …", "The engine’s makers describe this extension for this model … and call it experimental" or
    "Measured with this model and engine up to …", each with its YaRN factor, and "In very long
    conversations the answers can still get worse."
  - Where the source states only how far the memory reaches and no factor (the Qwen3 Coder card),
    the factor is worked out and the line says so: "(YaRN; the makers state no factor, ×4 is
    worked out here)".
  - The model card is quoted wherever it reaches as far as the engine's own document. The
    information bubble next to "Memory" adds where the extension is described, and that it also
    changes answers slightly in short conversations.
  - A stop after the mark needs no flag and no Expert setting: the bar at the bottom ("Save", or
    "Apply and restart" while the model runs) writes the setting, and for a Strata model the page
    names what goes with it ("Also set: … of the memory cache stay on the GPU, the rest goes to
    system memory.").
  - Moving the slider back to the trained length or below takes the stretch away again. Switching
    it on or off restarts the model and starts its saved conversation anew; a conversation saved at
    a million tokens is large (about 14 GB on Strata, against the 16 GB the app keeps by default),
    so it pushes older saved conversations out.
- **A model with nothing known beyond its own length**, such as Edge0 145B, ends at that length. At
  the last stop the page says "A longer memory is not known to be supported for this model."
- **A model whose makers describe a longer memory that this engine does not offer** (a Qwen3 model
  on vLLM or FreeToken, say) ends at the length its file states. At the last stop the page says
  "A longer memory is described for this model, but this engine does not offer it."
- **A model file that already scales its own rope** (a fine-tune or a re-conversion whose header
  states another original length) is offered no extension on top of it: the product's setting would
  replace the file's own. So the slider ends at the length the file states and the page says "A
  longer memory is not known to be supported for this model."
- **A row you stretched by hand** in Expert (rope-scaling words in its arguments) is shown where it
  is, with the badge "Extended", and opening the page changes nothing. Where its words are not what
  the slider writes, the page says "Extended by hand in Expert. The slider changes the memory only."
  The same holds for rope-scaling words a preset sets: moving the slider back never takes out words
  the row does not state itself, so such a row is not treated as the slider's own.

The setup assistant's memory step offers the length the model was trained for and no more; the
model's page offers the rest once the model is set up.

Apps can read each model's memory: see [connect an app](connect-apps.md#model-names).

## Preset

The preset bundles several engine settings:

| Preset | What it does |
| --- | --- |
| Quality | A full-precision memory cache, with look-ahead (MTP) where the model has it. The most exact answers. |
| Balanced | A compact memory cache and look-ahead (MTP). Nearly the same answers, noticeably faster, less memory. |
| Speed | Like Balanced, but it looks further ahead. The fastest. |

Look-ahead (MTP) does not change the answers: the engine checks every guess. A model file without
an MTP head says "This model file has no look-ahead head (MTP)". A running model that is set up
without its draft layers, with "Make it faster" on offer, says so at the top of the page, with that
button in the note. Each choice shows what it costs
in GPU and system memory. If you changed one of the bundled values in Expert, the preset shows
"Custom settings"; "Back to “Balanced”" undoes that. Some engines do not offer presets; the page
then says so.

## Understand images (Vision)

Lets the model read images in requests. A picture reader that stands on the graphics card needs
extra GPU memory; one that runs on the processor does not. Every model that can read images has this
switch, on and off. The line under it says what stands behind it:

| Line | What it means |
| --- | --- |
| "Reads images in requests. The picture reader takes … of GPU memory." | Images are on. |
| "Off. Switched on, the picture reader takes … of GPU memory." | Images are off, and the picture reader is already on this PC. |
| "Off. Switching on fetches the picture reader (…); it then takes that much GPU memory." | The picture reader is not here yet. Switching on downloads it. |
| "Off. Switching on looks for this model’s picture reader and fetches it." | The app looks beside the model file and in the repository the model came from. |
| "Reads images in requests. The picture reader starts with the first picture and holds no GPU memory otherwise." | Images are on, on an engine that starts the picture reader on demand (Strata). |
| "Off. Switched on, the picture reader starts with the first picture and holds no GPU memory otherwise." | Images are off, the picture reader is already on this PC, and Strata starts it on demand. |
| "Off. Switching on fetches the picture reader (…); it starts with the first picture and holds no GPU memory otherwise." | The picture reader is not here yet, and Strata starts it on demand once it is. |
| "Reads images in requests. The picture reader runs on the processor and takes no GPU memory." | Images are on, on an engine whose picture reader a helper program runs on the processor (Edge0). |
| "Off. Switched on, the picture reader runs on the processor and takes no GPU memory." | Images are off, the picture reader file is already on this PC, and Edge0 runs it on the processor. |
| "Off. Switching on fetches the picture reader (…); it runs on the processor and takes no GPU memory." | The picture reader file is not here yet, and Edge0 runs it on the processor once it is. |
| "Lets the model read images in requests. The picture reader takes extra GPU memory." | The size of the picture reader is not known, on or off. |
| "Off. Whether this model file carries a picture reader is not known here; without one the model may not start with images on." | For an engine whose picture reader is inside the model file (NInfer and Basalt). |

The difference is the engine's: llama.cpp keeps the picture reader on the graphics card for as long
as the model runs, which is why its lines name the GPU memory it takes.

Edge0 reads pictures with a helper program beside the engine (the picture reader of Strata,
`strata-vision`), which runs on the processor and needs about 1 GB of system memory and no GPU
memory. The picture reader file (`mmproj-BF16.gguf`, about 0.9 GB) is part of the released model
folder. Its lines say that and name no figure of GPU memory.

Strata starts the picture reader with the first picture and stops it after two minutes without one,
so it holds no GPU memory otherwise (with a full card it reads on the processor). Only a Strata
model set up to decode two or more requests at once (`--batch` or `--slots` of 2 or more) keeps it
on the card, and then the lines name the memory again.

A Qwen4 or Muse model you add for Strata has images on from the start when the graphics card has
room: 16 GB or more for Qwen4; for Muse, enough for the model, its picture reader and 5 GB more.
Muse keeps its picture reader on the card while it runs. A file that is already on this PC gets images
by itself only when its picture reader lies beside it; otherwise turn the switch on once.

Basalt carries its picture reader inside the model file and reads it from there: the switch names
no reader file, downloads nothing and starts no helper program. With images on it writes the
engine's `--vision dynamic`, which runs the reader inside the engine on the model's card and holds
no GPU memory at rest. A row can also name a card (`--vision 1`) or the processor (`--vision cpu`)
in Expert.

The switch is a change like the others: the bar lists "Images on" or "Images off", and, where the
picture reader has to be downloaded, "Images on · fetches …". A running model restarts for it, and
the bar says so before anything happens ("Apply and restart", "restart about … s", "memory is saved
first"). While the picture reader comes down the bar shows "Downloading the picture reader · … of
…" with a progress bar; the restart follows. The estimate on the right already counts a picture
reader that stands on the graphics card; Edge0's adds nothing to it.

If no picture reader can be found, the bar says "No picture reader was found for this model. Choose
its projector file (mmproj-….gguf)." and offers **"Choose file…"**: the file you pick is used and
the change is sent again.

Other refusals:

- "This Edge0 install has no picture reader program (strata-vision). Reinstall Edge0 under Engines,
  then switch images on." (it names the engine of the model's row, Edge0 or Strata; an Edge0
  install from before the picture reader program was part of it needs **"Reinstall the tested
  version"** in its menu on [Engines](engines.md), the same version with the program added; nothing
  is downloaded before that)
- "This llama.cpp build cannot read images for this model yet. Use a newer build, or add the model
  on another engine." (Muse 1.5 Glimmer on the tested llama.cpp: its text works there, its images on
  Strata and Basalt)
- When the download itself failed: "Downloading the picture reader failed. Details are in the
  logs."
- Any other failure says "An error occurred. Details are in the logs." with **"Open logs"**; a
  cancel says nothing and leaves the change staged.
- A reader that still has to be found shows "Looking for the picture reader…" until the bytes start
  to come.
- If other changes were applied with the switch and only the switch failed, the model restarts with
  them all the same, and the bar says "The other changes are applied; images were not switched."
  with the reason; the images change stays staged, to be tried again.

Two cases have no switch, and the line says why:

- "This engine does not read images." (PolyStrata: its server turns an image away on all three of its
  interfaces)
- "No switch: this engine decides by the model whether it reads images." (vLLM, FreeToken)

A model that reads images carries the tag "Images" in the [Models list](models.md). An app that
sends an image to a model with images off is turned away with a sentence that names this switch;
the event shows under [Activity](activity.md) as "… was sent an image it does not read".

## Thinking (Reasoning)

Some models think before they answer. "Off" answers at once; "Short" thinks briefly; "Thorough"
thinks as long as it needs, best for hard tasks and slower. This is the default for requests that
name no level; an app can ask for another level in each request. A model that does not think says
so.

How an engine takes it differs, and the page follows the engine:

| Engine | Choices | What the start line gets |
| --- | --- | --- |
| llama.cpp, NInfer | Off, Short, Thorough | the mode and the budget of thinking |
| Strata, PolyStrata | Off, Short, Thorough | the level (`--reasoning-effort`, "Thorough" is the highest) |
| Edge0 | Off, Short, Thorough | the level, as a word of the engine's own command line (`--strata-arg --reasoning-effort <level>`; "Thorough" is the engine's `high`) |
| Basalt | Off, Short, Thorough | the level (`--reasoning-effort`: `none`, `low`, `medium`, `high`, `xhigh` or `max`; "Off" is the engine's `none`, "Thorough" its `xhigh`) |
| vLLM | Off, On | the chat template's default keywords (`--default-chat-template-kwargs '{"enable_thinking": …}'`) |
| FreeToken | none | nothing: "FreeToken has no thinking setting at start. Apps can ask for thinking in each request, or the model decides." |

For the engines that take a level, "Short" is the level `low` and "Thorough" the highest the engine
has.

vLLM knows only on and off: the page says "This engine knows thinking only as on or off, with no
levels." It writes the keyword `enable_thinking`, which the chat templates of the Qwen3 family
read; a template that reads another keyword is not moved by it, and a row that states its own
keywords stays in Expert. A model whose row states nothing shows "Not set: the engine’s default",
and the model decides. Apps can ask for thinking in each request on every engine; the request beats
this default.

## The memory estimate

The card on the right ("Memory", "Estimate") shows how the model, its memory and the engine fill
the graphics card and the system memory, beside what other programs use. Its verdict:

| Verdict | Meaning |
| --- | --- |
| Fits | Everything fits on the card, with … free. |
| Not enough free now | It fits the empty card, but other programs use too much right now. Detail below |
| Larger than the graphics card | The engine moves the rest to system memory. It runs, slower. |
| Does not fit | … too much. |

Detail of the rows marked "Detail below", one per row:

- Not enough free now: For a model that keeps part of itself in system memory (Strata, PolyStrata,
  Edge0) the same words say the system memory is short: "needs … of system memory · … free now, …
  must stay free · the system may otherwise close other programs". The PC keeps 4 GiB of its system
  memory free, or 5 % of it where that is more, and the line appears when the programs running now
  leave the model less than that. At a long memory, such as 1M on Strata, the cache the engine pins
  in system memory is part of what it needs.

The card follows the memory slider a moment after the last key press or drag, not at every step; until
then its figures are for the memory before, and the bar's buttons (**Apply and restart**, **Save**) wait for
them.

Under "Ways out" the card offers fixes, such as "Memory to …" (a smaller memory that fits) or
"Move the rest to system memory". The estimate is worked out from the file size, the settings and
the memory this PC reports; it stays an estimate until the model has run.

vLLM always takes a fixed share of the card when it starts, so the card looks nearly full however
small the model is.

## Applying changes

A change does not apply at once. The bar at the bottom lists it ("Memory 128K → 200K") and offers:

- **Apply and restart**: saves and restarts the running model with the new settings. "restart
  about … s" says how long; "memory is saved first" means the conversation is kept.
- **Save**: for a model that is not running; it applies at its next start.
- **Discard**: forgets the change.

If another client switches models while this page is open or while the save is in progress,
the changes are kept for the edited model’s next start. The other model keeps running.
If a restart fails and the daemon loads its fallback, the page names the model now running.
The saved settings remain in the catalog.

## The other cards

- **Engine**: the engine build that reads this model. Choosing another one asks first ("Switch
  engine?"); the speed history starts fresh on the new engine.
- **File**: where the model file is, with "Copy path".
- **Recipe**: tested settings for this model, measured on a named PC. "Use these settings" stages
  them; you then apply them with the bar.
- **Electricity cost**: an estimate per million answer tokens, once you set an electricity price.

## Expert

Expert shows the engine's own settings: memory placement, KV cache precision, speculative decoding,
parallel slots, reasoning budget, sampling, the vision projector, the raw arguments, the context
probe and the names of the model, among them the name apps use. These are for people who know the
engine. A raw argument the app sets itself (the port, the memory, the model file) is refused with
a sentence that says where to set it instead. An option llama.cpp no longer has (for example
`--no-mmap`) is refused with the option that replaced it (`--load-mode none`). For vLLM, a
`--tool-call-parser` whose token the model's tokenizer does not have (for example `mistral`, which
needs `[TOOL_CALLS]`) is refused with that token. The Llama JSON parser shipped with vLLM 0.34
accepts bare JSON, so it works with tokenizers that omit `<|python_tag|>`.

Use **Slots** to set how many requests can run in parallel. **Set slot count** starts an
explicit setting when the engine chooses the count. If a raw slot-count argument is
present, applying a new count replaces that argument. The context shown is the limit per
request. With a shared cache, concurrent requests draw from the same pool as they grow.
