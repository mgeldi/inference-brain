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

## Memory (context)

"Memory" is how much text the model keeps in view at once: the conversation and any files you send.
More memory needs more GPU memory. The value is in tokens (a token is about three quarters of a
word).

- The slider has the stops **Chat**, **Report** and **Book**. The line below it says what that
  holds, for example "About … words per request, a whole book."
- **Exact size (tokens)** takes any whole number up to what the model reads.
- "Running with … now." shows the memory the running model was started with when it differs.

For a Strata model the slider reaches what the model file reads (for Qwen3.8 Flash Next and Swift 1.5
"256K", 262,144 tokens), a model of your own that was prepared when it was added too. The pack does
not depend on the memory: another value only needs a restart. The estimate beside it says whether it
fits; a long memory takes room on the card from the experts, so the model runs a little slower.

Some engines do not offer the memory on this page. The page then says "This engine does not offer
a memory setting here. It runs with the memory the model is set up with." If an expert setting
sets the memory, the page says "Set by raw argument" and points to Expert.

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

Lets the model read images in requests. The picture reader needs extra GPU memory. A model that
cannot read images says "This model does not read images."

## Thinking (Reasoning)

Some models think before they answer. "Off" answers at once; "Short" thinks briefly; "Thorough"
thinks as long as it needs, best for hard tasks and slower. This is the default for requests that
name no level; an app can ask for another level in each request. A model that does not think says
so; an engine without the setting says "Apps can ask for thinking in each request, or the model
decides."

## The memory estimate

The card on the right ("Memory", "Estimate") shows how the model, its memory and the engine fill
the graphics card and the system memory, beside what other programs use. Its verdict:

| Verdict | Meaning |
| --- | --- |
| Fits | Everything fits on the card, with … free. |
| Not enough free now | It fits the empty card, but other programs use too much right now. |
| Larger than the graphics card | The engine moves the rest to system memory. It runs, slower. |
| Does not fit | … too much. |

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
needs `[TOOL_CALLS]`) is refused with that token: vLLM would stop at its start with it.
