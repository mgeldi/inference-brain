# Troubleshooting

Most messages in the app say what happened and the one next step. "Details are in the logs" means
the full reason is in the log files ([below](#where-the-logs-are)).

## A download or setup was interrupted

Nothing is lost when the app closes, the network drops or you cancel an engine install:

- **A model download** keeps the part that came in. On **Models** an "Interrupted download" shows
  **"Continue"** (picks up where it stopped) and **"Discard"** (deletes the partial file).
- **A one-button setup** keeps the files that came in whole. On **Models**, "Suitable for this PC",
  press **"Continue"** for that model.
- **An engine install** keeps a download that was cut off; installing again continues where it stopped.
  An engine that is built on this PC (Edge0 and NInfer on Linux) does not keep a file that came
  in whole, so a cancel or a failure while it is being built downloads the source again.
- **"Cancel setup"** is different: it deletes what was newly downloaded on purpose.

If the checksum of a download does not match, the file is deleted and nothing is added. Try again
later; a damaged transfer is the usual cause.

## A model does not fit

When you start a model that does not fit, a dialog opens before anything is stopped: "… does not
quite fit right now" (other programs use the memory it needs) or "… does not fit this PC". The
model that runs keeps running. The dialog offers the ways out that work here:

- **"Start with … instead of … memory"**: a smaller memory (context). The model forgets sooner;
  nothing else changes, and you can raise it again later.
- **"Move part of the model to system memory"**: it runs, but slower.
- **"Ask … to free memory first"**: only when you set up a hook for another program (Settings,
  Expert, "Hooks before start").
- **"Start anyway"**: may stop with "out of memory" or push other apps off the card.

To fix it for good, lower the memory (context) on the [model's page](model-page.md) until the
estimate says "Fits", or choose a smaller version (quant) of the model. Close programs that use the
graphics card a lot (games, video editing) before you start a large model.

In the setup, "The memory check stopped the start. A smaller memory (context) helps." comes with
the button "Lower the memory".

## The screen flickers or stutters while a model runs

Windows, your browser and the model share the graphics card. When the model fills the card to the
last megabyte, Windows has no room left to draw the screen, and the picture can flicker, stutter or
go black for a moment.

The setup therefore leaves a **reserve** of graphics memory free for the screen and the browser:
for the Strata models it sets up, at least about 2.7 GB (on every card; a twelfth on very large
cards), and 4 GB for Edge0. What helps:

1. **Lower the memory (context)** of the model on its page. That frees graphics memory for any
   engine.
2. **Close programs that use the graphics card**, such as games or video players, while a large
   model runs.
3. **For a Strata model**, Models may show "Reserve for screen and browser: … MiB stated, the setup
   uses … MiB." Then the model leaves less free than the setup would. Raise it on the model's page,
   Expert, "Raw arguments": the value after `--vram-reserve-mib` is the reserve in MiB. Use at
   least the figure the message names. A larger reserve leaves less room for the model's memory.

## Port 8081 is in use

"Port 8081 is already used by another program on this PC." means another program took the address
Inference Brain answers on. Either close that program, or choose another port: switch Settings to
"Expert", open "Gateway", change "Port". Then give your apps the new address (Start shows it).

## The background service does not answer

The banner "The background service (daemon) is not answering" means the part of Inference Brain
that runs the models does not respond. Press **"Try again"**. If it stays, "Open logs" and look at
`daemon-start.log` (why it did not start) and `daemon-last-words.txt` (why it stopped).

"Another Inference Brain owns the daemon" at the start means an earlier copy is still running.
Quit it from its notification-area icon, or end it in Task Manager, then start again.

Right after you sign in to Windows the notification area can still be busy. Inference Brain then says
"Inference Brain is running without its tray icon" and starts all the same: the window opens, the icon
is asked for again in the background, and until it is there closing the window minimises it instead
of hiding it. Nothing to do.

## A card says "Does not start like this"

Under Models a card says why its engine cannot start it as it is, and offers no start but the ways
that help; the sentence names exactly the buttons beside it. Its model page says the same, and so
does Start when it is the default model, in every state (also when it was stopped last), there
without "Remove …"; the setup does not offer such a card as a choice:

- "Does not start like this: Strata needs the model prepared. …": a Strata card without its pack,
  for example from an older version. **"Finish setup"** on the card prepares it (a few seconds for the
  GSQ-RCO files); then it starts.
- "Does not start: Strata supports native Qwen4 packs, Inkling 2 Mini and Qwen3.8 Flash Next models; this file is another model (…)":
  Strata cannot run the file at all (a gpt-oss file an older version let through, for example).
  **"Add with llama.cpp"** makes it a model of llama.cpp, or **"Remove …"** takes the card away.
  Where llama.cpp is not installed yet the card offers **"Set up llama.cpp"**, which opens Engines;
  then the card offers "Add with llama.cpp".
- "Does not start like this: the model folder for Edge0 lacks experts.bin. …": the folder is missing
  the file named (for vLLM `config.json` or the weights). **"Set up Edge0 145B Q3_K"**
  downloads the released model with one button (only while it is not set up on this PC yet),
  **"Choose another folder …"** takes a complete
  folder, **"Remove …"** takes the card away.
- "The model file is damaged or no model": download or copy the file again.

When the default model is such a card, a request from an app that names no model loads the fallback
model while the default cannot start.

## A model stopped or did not start

"The model stopped unexpectedly and stayed stopped." or "The model did not start." on Start: press
**"Why?"** for the reason the engine gave, or "Open logs". Common causes: the engine is missing
(install it under Engines), the model file was moved (choose it again from the card's menu), or the
graphics card ran out of memory (see [a model does not fit](#a-model-does-not-fit)).

"… did not fit on the graphics card": the engine counted that the memory (context) has no room beside
the model, and the message says how much was missing. Other programs use the card too, so a long memory
that fitted yesterday can be too long today. **"Why?"** offers a smaller memory: "Start with …" saves it
for this model and starts it. The size is an estimate; if it is still too long, the new message has
new figures.

## The test on Start fails

- "The model reached the test's 128-token limit without a visible answer": the model spent the test
  thinking. Set "Thinking" to "Off" or "Short" on its page and test again. Apps are not limited to
  128 tokens.
- "The background service did not accept the key of this test": restart the background service.
  After a new key, Settings, "Connection" offers "Restart now"; otherwise quit Inference Brain from
  its notification-area icon and open it again.
- "The key for apps was not found in the system key store": restarting the background service the
  same way creates a new one; give it to your apps.

## An app is turned away

"An app was turned away: it sent no valid key" in "Recent": the app's key is wrong or old. Copy the
key again from Start and enter it in the app. After "Generate new …" every app needs the new key.

## An app sends an image and gets an error

The app shows this sentence, or a shorter message that carries it:

> … runs with images off, so it cannot read the image in this request. Switch on "Understand
> images (Vision)" on the model's page in Inference Brain, or send the request without the image.

The name at the start is the model the image was meant for. It runs without its picture reader, so
Inference Brain refused the request before anything else happened: nothing was sent to the model
and no other model was started. Activity lists the refusal. To let the model read images:

1. Open the model's [page](model-page.md) (Models, then the model) and switch on **"Understand
   images (Vision)"**.
2. Press **"Apply and restart"** (**"Save"** if the model is not running). The picture reader needs
   extra GPU memory; the page says how much.
3. Send the image again.

Or send the request without the image.

If the sentence says "… does not read images. Send the request without the image, or use a model
whose entry in GET /v1/models says "vision": true.", the model or its engine cannot read images, and
there is no switch for it. Choose a model that can: Models tags the models that read images with
"Images", and an app that reads the model list finds `"vision": true` on them.

## An engine does not install

The message names the cause and the next step, for example:

- "The download was interrupted. Check the internet connection and try again; it continues where it
  stopped."
- "Not enough disk space. Free some space and try again."
- "The NVIDIA driver … is too old for Strata. It needs … or newer. Update the driver and try again."
- "A model runs on this engine right now. Stop the model, then install again."

On Linux, Edge0 and NInfer are built on this PC ([how that works](engines.md#engines-that-are-built-on-this-pc-linux)).
The first four messages below come before anything is downloaded and name what to fix; the app
installs no compiler or CUDA Toolkit, so fix it with the system's package manager and press
"Install" again:

- "Building this engine needs tools that are missing on this PC: nvcc, ninja. Install them with the
  system’s package manager and try again." The names are programs: `nvcc` is the CUDA Toolkit, `cmake`
  is CMake, `ninja` is Ninja, `g++` or `c++` is the C++ compiler and `pkg-config` is `pkg-config`.
  - `nvcc` is also looked for in `$CUDA_HOME/bin`, `$CUDA_PATH/bin` and below `/usr/local` and
    `/opt` (`cuda`, `cuda-13.4`), because the background service often has no `/opt/cuda/bin` in
    its `PATH`.
- "CMake 3.22.1 is too old to build this engine. Version 3.24 or newer is needed. Update it and try
  again." The tool and its version are named; Edge0 needs CMake 3.24, NInfer 3.28 and a
  CUDA Toolkit 13.1.
- "The CUDA compiler nvcc 13.2.51 on this PC produces faulty code for RTX 50 series cards. Update the
  CUDA Toolkit to one whose nvcc is 13.2.86 or newer and try again." The number after "nvcc" is the
  compiler's own build number (`nvcc --version` prints it after the `V`), not the version of the toolkit.
  CUDA 13.2.0 and 13.2.1 (nvcc 13.2.51) give wrong answers on the RTX 50 series; CUDA 13.2.2 (nvcc
  13.2.86) and a toolkit outside the 13.2 line are fine.
- "The install plan no longer matches this PC. Open the engines list again and start the installation
  from there." The plan for an engine that is built on this PC is made from the PC's cards when you open
  the list, and an install runs only that plan. It is shown when the cards changed in between, or when a
  program other than the window asked for an install of its own.
- "Building this engine needs development libraries that are missing on this PC: hwloc, liburing.
  Install them with the system’s package manager and try again." NInfer only. Install the
  development packages (often named `-dev` or `-devel`) of the libraries it names.
- "Building the engine failed. Details are in the logs." The compiler ran and stopped. The job's log
  (`jobs/<name>.log` in the logs folder, "Open logs") holds the compiler's own output; its last lines
  say why. If you cannot tell, [make a diagnostic package](#make-a-diagnostic-package).
- "The installation took too long and was stopped. Try again." A build step ran past its time limit,
  which is several times what the project's 16-thread PC needs; a PC that is busy with a model or has
  few cores may need a second try.

## "Page file too small."

Windows may not be allowed to grow its page file far enough for a large model. Open Windows
Settings, System, About, "Advanced system settings", Performance "Settings", "Advanced", "Virtual
memory", "Change", and tick "Automatically manage paging file size for all drives". Or choose a
smaller model.

## Where the logs are

On Windows: `%LOCALAPPDATA%\InferenceBrain\logs`. Open the folder with:

- the menu at the top left of the sidebar, "Open logs";
- the notification-area icon, "Open logs";
- Activity, "Logs", "Open logs".

The files that matter most:

| File | What it holds |
| --- | --- |
| `desktop.log` | What the window and the notification-area icon did, and errors they met. |
| `daemon-start.log` | Why the background service did not start. |
| `daemon-last-words.txt` | Why the background service stopped after it ran. |
| `jobs\<name>.log` | What an engine install wrote. |

The background service's own lines, including the engines' output, are also in Activity, "Logs".
Logs can contain the text of your prompts: keep them private.

## Make a diagnostic package

For a bug report, make one ZIP file with everything that helps:

1. Settings, "Diagnostics", "Diagnostic package".
2. Tick "Include the logs" if the problem shows in the logs (usually yes). Tick "Include the
   request history" only if the recipient may see which calls apps made.
3. Press **"Create package …"** and choose a folder. The line "Saved to" shows where the file is,
   with "Copy path".
4. Look through the package before you share it: known secrets are removed, but a log can hold text
   the scrubber does not know.

The package is never uploaded. Send it the way you were asked to (for example attached to an issue
on the project page).
