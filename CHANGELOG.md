# Changelog

All notable changes of Inference Brain are listed here, newest first. The project is pre-1.0:
a minor version may change the catalog format, the control API or the command line, and the
release notes say so.

## 0.13.0 (2026-12-26)

Verified on one Windows 11 PC with an RTX 5090: Basalt refused a 30B model at a context of 1M, and the model started with
the context Inference Brain offered. The new button was tested automatically only, and on Linux this release was only
compiled.

- **A model whose context does not fit says so, and offers one that does.** The message said only "stopped unexpectedly".
  With Basalt it now names how much memory was missing, and "Why?" starts the model with a smaller context.

## 0.12.0 (2026-12-25)

Verified on one Windows 11 PC with an RTX 5090, in the installed app: switching between Mistral 5 Nano and Qwen4 35B on
Basalt starts the next engine after 1.6 instead of 3.4 seconds (five switches each; loading the model takes as long
as before), and the files are not read again. The other changes were tested automatically only, and on Linux this
release was only compiled.

- **A busy Hugging Face no longer costs you a download.** After "too many requests" or a server error the
  download waits and asks again, and whatever the hub answers, the part that came in is kept for "Continue".
- **An engine update no longer locks models out.** After an update of NInfer its listed models could not be added
  any more. A new llama.cpp is offered even when its files are built with another CUDA 13 version.
- **One model with a setting its engine refuses no longer stops the app from starting.** The other models work,
  and starting that one says what is wrong.
- **You can leave a page while it is still working.** "Apply and restart" and "Download again" stopped after their
  first step when you opened another page. They now finish, and a refusal is said wherever you are.
- **Models load and unload while an engine is being installed.** They waited for the whole download before.
- **Switching models on Windows no longer waits two seconds for nothing.** The next model starts as soon as the
  memory the last one was measured to hold is free again.
- **The app does less while it runs.** It no longer reads the engines' and models' files again every five seconds, and a
  download sends the window only its own figures, not everything the app knows. The memory and load figures keep
  moving while one model makes room for the next.
- **A split model downloads to the end with the window closed.** The app fetched its files one by one from the open page,
  so a closed window ended the download after the current file. It is one download now.
- **vLLM and FreeToken install on a slow line.** The install was ended after one hour and began again from nothing. It has
  twelve hours now, and a second try goes on with the packages that arrived.
- **An engine whose files were in use can be installed again.** Removing it left a folder behind that every later install
  of the same version refused to touch.
- **Changes made in the app keep your comments.** Adding, editing or removing a model, and saving settings, rewrote the
  whole catalog file: comments were gone and the keys sorted. Only what changed is written now.
- **A start is no longer lost to one odd character.** An engine that printed a letter in Windows' own encoding ("ü") was
  no longer listened to, and its model could stay on "starting" for good.
- **The public port no longer gets stuck in "waking".** A request that came while the card was being measured was
  refused, and the ones after it waited until a model was started or stopped by hand.
- **Settings opens at once after the start.** It could show "This page ran into a problem" when it was opened before the
  app had read its catalog.

## 0.11.0 (2026-12-25)

Verified on one Windows 11 PC with an RTX 5090, in the installed app: the new window with its Hugging Face search,
a model removed after its file was deleted by hand, Strata's reason for a refused file, and the folder button. A PC
without a Blackwell card was only simulated. On Linux this release was only compiled.

- **Removing a model always works.** A role that pointed to the model blocked its removal ("role … names
  model …, which the catalog does not have"), whether or not the file was still there. The roles now go
  with the model and the dialog names them; so do the fallback, the approval model and the hooks' skip
  lists, and an archived card is never made the new default. A role left behind by an older version no
  longer blocks adding a model.
- **"Add model" is one large window.** One search finds the models the app knows and, with Enter, everything on
  Hugging Face. Each model is listed once, sorted by what works on this PC right away, with its engines, whether
  it fits and its size. A click leads to its editions, engines and versions; a pasted link or file path works too.
- **Engines that cannot run on this PC no longer get in the way.** Basalt without a Blackwell card, for example, is
  gone from the model list and greyed out with the reason wherever engines are chosen.
- **Files you deleted or moved yourself are no problem.** The dialog says the file is gone, clears the
  entry, and offers to delete the folder that was prepared for the engine.
- **Mistral 5 Nano Preview is in Strata's model list**, with both packs, Compact and Ultra. It ran on Strata since
  0.9.0 but had to be searched on Hugging Face.
- **A download an engine refuses is not lost.** "Add with llama.cpp" hands the file to another installed engine
  without downloading it again. Strata now gives its real reason: for a GGUF of Mistral 5 Nano it said "no model file
  was found", although it only runs its own `.strata` packs of that model.
- **"Open models folder"** at the top of Models shows everything that lies in the folder.
- **Clearing one role of a one-line `roles = { … }` table** no longer removes the others.

## 0.10.1 (2026-12-24)

Verified on one Windows 11 PC with an RTX 5090, in the installed app. On Linux this release was only compiled.

- **Stop means stop.** A program that cancels a request now stops the model at once. The gateway used to
  read the abandoned answer to its end, and the next request waited for it. Measured with Mistral 5 Nano
  Preview on Basalt: the first token after a cancelled answer came after 9.5 seconds and now after 0.14.
  An engine that ignores a closed connection still finishes first; only Basalt was measured.

## 0.10.0 (2026-12-24)

Verified on one Windows 11 PC with an RTX 5090, in the installed app: an older build found 0.9.0 on GitHub,
downloaded, checked and installed it, and started again as 0.9.0. On Linux this release was only compiled:
the update there was not run. 0.9.0 has no update function yet, so 0.10.0 itself is installed by hand once.

- **Unload and Pause in the window.** Two buttons at the foot of the sidebar. "Unload" frees the graphics
  card, and the next request loads the model again. "Pause" unloads the model and loads nothing until it is
  turned off. The tray's "Pause model loading" is the same switch, so it now unloads the model too.
- **Who asked during the pause.** A program that asks for a model while loading is paused is turned away, and
  a notification names it, on Windows and on Linux.
- **Updates from inside the app.** Inference Brain looks once a day for a new version and says so, in the
  window and with a notification. One click downloads it, checks its SHA-256 against the release's list,
  installs it and starts the app again. The daily look can be turned off in Settings. A portable copy or
  a system package is told about the version and is not replaced. The installer is still not code-signed:
  the check shows that the file is the one the release page offers, not who built it.
- **The size column of the suggested models** shows one total. A model with separate draft layers used to run
  into the next column.

## 0.9.0 (2026-12-24)

Verified on one Windows 11 PC with an RTX 5090, in the installed app, with models on Basalt, Strata,
llama.cpp and FreeToken. On Linux this release was only compiled: the tests for Unix alone were not run.
The Windows installer is not signed, so SmartScreen warns. A model that nearly fills the graphics memory can
need its settings lowered by hand before it starts.

- **Live graphs.** The answer-speed graph of the start page is the one of Activity and moves by itself:
  its window glides with the clock, new values flow in, and a running answer shows its speed at the end
  of the line. A window that only lost the focus keeps its graphs moving; it used to freeze after a minute.
- **Less work in the background.** On Windows the graphics driver is read directly. The app used to start
  the helper program `nvidia-smi` twice a second, around the clock, and more often while a model ran.
- **Less memory.** A window that is minimised, or that nobody has clicked for a minute, gives its memory
  back (Windows). In the measured case it went from 525 to 162 MB.
- **The window opens at once on Windows.** Every start, and every small file written to the data folder,
  set the access rights of everything below that folder again. With several engines installed that was
  240,000 files and 20 seconds before the window came. The rights are now set only where they are missing.
- **Pages open at once.** The code of a page is loaded before the first click on it. The first click on
  Roles or Energy took 0.3 seconds and now takes about 8 milliseconds.
- **Updates show themselves.** A dot with a number beside "Engines" says how many engines have an update.
  The app looks once a day while its window is open and newer versions are offered.
- **Why a model did not start.** "Why?" shows the engine's own reason again. Newer Basalt versions write it
  to another output, and the app said that the model had reported no error.
- **A found model gets the right engine.** A GGUF model from the search went to the first installed engine
  in the alphabet that reads it, so to FreeToken instead of llama.cpp when both were installed: slow, and
  without images. llama.cpp now comes first, then the other engines, then those in preview.
  The search also asks which engine a file is for when several installed ones read it, so a model that an
  engine update brings can be added to that engine from the search.
- **What the model is doing.** While a long prompt is read, the start page and Activity say so. The speed
  of a running answer is read twice a second instead of every two seconds.

## 0.8.0 (2026-12-24)

Verified on one Windows 11 PC with an RTX 5090, in the installed app: all eight engines answered, and
Qwen4-35B-A3B, Mistral 5 Nano Preview and Muse 1.5 Glimmer answered text and images in their original,
abliterated and uncensored editions, each on at least one engine. The formatter, the lints, the Rust, interface
and browser tests passed there. Two of the Python checks fail on that PC because of how its uv writes the lock
files. On Linux this release was only compiled: the tests for Unix alone and the engine recipes were not run.

- **A new model needs an update of its engine, not of this app.** Update the engine, search the model on Hugging
  Face, download it and start it. Checks for exact versions and known models that stood in the way are gone.
  Strata prepares a model this app has no recipe for with its own setup: Mistral 5 Nano Preview runs on
  Strata that way, with images. A Basalt pack that holds a picture reader reads images from the start.
- **Every engine is updated inside the app on Windows.** PolyStrata, Edge0, vLLM and FreeToken joined Strata,
  Basalt, llama.cpp and NInfer. "Offer newer, untested versions" is on until you switch it off, and only the engines you
  installed are asked about, at most six times an hour.
  Updates of Strata, Basalt, llama.cpp and PolyStrata were tried; the others had no newer release to try yet.
- **The Hugging Face search finds the packs of every engine**, most wanted first. Packs for Strata and NInfer
  were missing, and so was a model whose task the app did not know.
- **Basalt is a core engine now**, beside llama.cpp and Strata, and no longer named a preview. PolyStrata,
  NInfer, vLLM and FreeToken keep the word: images, the choice of graphics cards or the Windows port are not
  complete there.
- **Qwen4-35B-A3B on Strata reads images.** The images switch was missing for every Qwen4 model on Strata.
  It is there now for the native packs and the GGUF files, and fetches the 0.9 GB picture reader when the
  model's own repository has none.
- **The Qwen4 packs made for Strata can be set up again.** Compact, Balanced and Ultra stopped while they were
  prepared, on Windows and on Linux, because of a mistake in the conversion step.
- **Muse 1.5 Glimmer runs on Strata, with images.** Its separate engine is fetched with the first model, which
  can be the original, an abliterated or an uncensored GGUF. Basalt runs it with images too, and so
  does the new llama.cpp. An older llama.cpp runs its text and keeps images off instead of failing at the start.
- **New Qwen4 and Muse models on Strata read images from the start** when the graphics card has room. Until now
  the switch on the model page had to be turned on first.
- **Abliterated and uncensored editions are in the model catalog** for Qwen4-35B-A3B, Muse 1.5 Glimmer and
  Mistral 5 Nano Preview, beside the originals. Strata also takes v3 and abliterated `.strata` packs of
  Qwen4 now, where only three exact files were accepted before; each edition keeps its own conversion.
- **An update of Strata no longer leaves models without their engine.** Qwen4, Muse and Inkling 2 Mini run on
  engines that live in the Strata folder, and an update started a new folder without them. The update fetches
  the ones your models use.
- **Mistral 5 Nano Preview downloads on llama.cpp again.** The publisher replaced its files, so both setups
  asked for ones that are gone. They use the new MXFP4 file, Q2_K in place of IQ2_M and the Q8_0 picture reader.
- **Uncensored Mistral 5 Nano files on llama.cpp keep their thoughts out of the answer** and accept tools and
  images. Some of these files come with a cut-down chat template; they start with the right one now.
- **Large mixture-of-experts models on llama.cpp get images by themselves.** A model larger than the graphics card,
  such as Mistral 5 Nano, was added with images off although its picture reader had room.
- **An abliterated or uncensored model is named as one.** Many of these files still carry the original model's
  title, so two editions looked the same in the model list.
- **New Qwen4, Muse and Mistral 5 Nano models start with 64K of memory.** They started with 32K, on Basalt
  with 8K, and agent programs that work with tools often refuse a model below 64,000 tokens. The setups still offer
  less on a PC that has no room for it, and Mistral Q2_K and the STQ packs for small cards keep their value.
- **A model that fails to start no longer blocks the default one.** Requests that waited for it were told that
  the default model had failed, and that healthy model was then held back for 30 seconds.
- **The Windows installer stops the running background service** before it replaces the program. An update over
  a running app could keep the old `ib.exe`.
- **FreeToken and vLLM on Windows.** FreeToken's Windows package runs GGUF models only, but the setup
  recommended Qwen3 4B in another format, which could not start. It is no longer offered there. The vLLM
  model list asked for 0.35.0, while 0.34.0 is the newest for Windows, so no model could be added from it.
- **Smaller fixes.** Engine programs are recorded with Windows path separators. A file on this PC shows no "0 B"
  while it is checked, and the warning for a large download says what it compares. The JSON library is updated
  for three security advisories.
- **Newer versions are offered again.** The list of Strata 0.2.41 has a new form, which stopped the lookup for
  every engine. An engine whose list cannot be read no longer hides the others.
- **An update that cannot start is refused.** A newer, untested Basalt was installed as "checked" although its
  Python packages did not fit, and then no model started. The install now compares them with what the release
  asks for, and the working version stays. A newer version you installed is no longer offered the older tested
  one as an update; the menu still leads back to it.
- **An update works again after a roll back.** The folder of the version you had left blocked every later update to
  that version.
- **Newest engines.** Basalt 0.11.0, Strata 0.2.41 (Control and engine 0.1.93, Inkling engine 0.1.83), PolyStrata
  0.2.20-poly.17 and llama.cpp b13677. The Linux ROCm build of llama.cpp stays at b13468, the last one its makers
  published. NInfer, FreeToken, vLLM and Edge0 were already at their newest.

The Windows installer is unsigned. PolyStrata reads no images in this app. A model whose page on Hugging Face
states no licence is not downloaded; add its file by hand.

## 0.7.5 (2026-12-21)

Verified on Linux x86-64: every step of `scripts/check.sh` passed on this machine on the code of this
release; after the version bump the checks that read the version were run again. The Windows and Linux
packages are built from the tag by the hosted workflow.

- **Newer versions are looked up when you ask, and the newest Strata is listed.** With "Offer newer,
  untested versions" on, every click on an engine, the opening of the Engines screen, the end of an
  install or an update and the new **"Check now"** button beside the switch ask the product for a
  background check of the makers' releases. One check runs and one more may wait behind it, so a burst
  of clicks is two checks; a read of the facts starts none, so the card can no longer show the time
  of an old check as a fresh one.
  - A check that finds nothing new asks GitHub for three or four requests instead of a dozen: it
    reuses what the last document holds while the newest release has not moved. At most twelve checks
    start in an hour, and the Versions card says whether one is running, when the last one ended,
    when the next may start and what the last one refused with.
  - Strata's newest release may pair a newer Control bundle with the engine package of an older
    release. That pair is offered now, as `Control <version>`, where the installed engine is the one
    the release names and the installed Control is older than both the feed's and the version this
    release has tried.
  - The desktop shell answers the new `engine_release_check` command, with a permission of its own.

The Windows installer is unsigned. Native Windows desktop acceptance is still pending.

## 0.7.4 (2026-12-21)

Verified on Linux x86-64: every step of `scripts/check.sh --release` passed on this machine; the desktop gate
was run again on its own after a preview server left over from an earlier run held its port.

- **Qwen4-35B-A3B Compact, Balanced and Ultra start again.** 0.7.3 fixed the component install, but the
  native route still spoke the removed `strata-q4-lite` engine's dialect (`--model <pack>.strata
  --max-ctx N`, the MTP sidecar as `--mtp <file>`). The engine the package ships takes neither: it
  ended the start with its own argument help, which the server turned into a traceback. Since Strata
  0.2.32 a `.strata` tier is converted once for the main `strata` engine and started with that
  engine's own arguments.
  - The first setup now makes that conversion with the installed Control's own converter
    (`setup.qwen4_main_prepare`) in `main/<tier>/` beside the pack: the dense GGUF, the engine pack
    with its tokenizer, the expert profile and the draft layer's runtime directory. It downloads
    nothing and installs no package, takes about two minutes for Compact and needs about 9 GB of free
    space on the models drive (11 GB for Ultra); a short disk ends it with the reason.
  - The start hands the engine the main route's arguments (`--pack … --native <Tier>.gguf
    --native-dense-gguf … --ple-gguf … --expert-profile … --ple-io direct --expert-cache auto
    --kv-grow --prefill 4096 --kv … --spec … --max-context N`), the converted tokenizer and the
    converted draft layer. The adapter builds them with the Control's own `main_paths` and
    `main_engine_args`, so a tier is read the way the installed Strata reads it.
  - A start whose conversion is not on the disk is refused before anything is stopped and says to set
    the model up again, instead of ending in the engine's help text.
  - A model that was set up with 0.7.2 or 0.7.3 needs its setup run once more, which makes the
    conversion.
- The custom Qwen4 GGUF route and every other backend are unchanged.

The Windows installer is unsigned. Native Windows desktop acceptance is still pending.

## 0.7.3 (2026-12-21)

Verified on Linux x86-64: `scripts/check.sh --release` passed on this machine.

- **The Qwen4 shape component installs again.** Its plan named `strata-q4-lite` as the executable
  of the component archive, an engine Strata 0.2.34 removed from every package: the archives kept
  their `strata-q4-lite-0.1.84-…` names and ship the main `strata` engine. Every install of the
  component therefore ended with `runtime archive is missing executable strata-q4-lite[.exe]`, on
  Linux and on Windows, for the native pack and for the GGUF route. A setup that stopped there
  wrote no catalog row, so the downloaded model stayed invisible and no daemon was started. The
  plan now installs the engine the package holds, the launcher passes that same file as
  `--engine-exe`, and a test holds the two together.

The Windows installer is unsigned. Native Windows desktop acceptance is still pending.

## 0.7.2 (2026-12-18)

Verified on Linux x86-64: `scripts/check.sh --release` passed on this machine.

- Managed engine pins move to their latest upstream releases, in place: llama.cpp build `b13465`
  (nightly published 2026-12-18; the latest stable release v1.2.0 stands for `b13368`, so the
  release feed offers no further update while the pin is newer), Basalt 0.9.0, Strata v0.2.34 with
  Control and Qwen engine `0.1.84`, the Qwen4 shape component `q4-lite-0.1.84`, and the CPU
  picture reader of Edge0 from Strata `0.1.84`. Edge0 stays 0.3.2 on Linux and 0.3.1 on Windows;
  PolyStrata `0.2.20-poly.16`, NInfer, FreeToken `0.2.5`, vLLM 0.35.0 and the Windows vLLM port
  keep their pins.
- **Mistral 5 Nano Preview** is supported by both engines that can run it:
  - Basalt 0.9.0 installs the official `jesdga/Mistral-5-Nano-Basalt` MXFP4 pack, one
    1,048,576-token NemoChonk 95B-A7B file with its tokenizer, chat template, MTP drafter and
    vision tower inside; the Basalt example and the catalogs add a row with `--kv int8 --vision
    dynamic`.
  - llama.cpp `b13465` runs the official `ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF` files
    MXFP4 and IQ2_M with the BF16 picture projector.
  - The `mistral-5-nano` context family records the makers' 1,048,576-token limit for both
    engines, offered from 8,192 to 32,768 tokens. Candidate headers accept a per-layer
    `head_count_kv` list for hybrid-attention GGUFs such as NemoChonk (`0` for a layer without
    attention), with the KV cache sized from the sum of its entries; the candidate checker reads
    Basalt v2 metadata and skips `ssm.*` keys of a model that names no full-attention interval.
  - The desktop engine catalog, the Hugging Face catalog and their wire fixtures list the model
    for Basalt 0.9.0 and llama.cpp `b13465`.
- Basalt slot options follow the installed release: 0.8 and later declare their parser flags in
  `data/flags.toml` as well as in `serve/config.py`, and `--kv-pool` takes `on`, `full` or a token
  floor instead of being a bare switch. The adapter reads either source, keeps an explicit token
  floor, renders `--kv-pool full` for fixed per-slot contexts and the older boolean flags for
  older releases, and the gateway's model list reports `replicated` slots for `--kv-pool full`.
- The Basalt installer handles the 0.9.0 layout: it includes `uv.lock`, and because `basalt serve`
  checks the locked Pillow version at start, it leaves the Control interpreter's Pillow 13.0.0 out
  and installs the makers' pinned Pillow 12.3.0 wheel on Linux and Windows. Archive parts can now
  exclude paths, with an excluded path winning over an included one.

The Windows installer is unsigned. Native Windows desktop acceptance is still pending.

## 0.7.1 (2026-12-17)

- PolyStrata 0.2.20-poly.16 installs again: its release archive names every member with a leading
  `./`, including a `./` root entry, which the installer refused as an unsafe path. `.`
  components are now dropped, while `..`, absolute and drive-letter paths stay refused.
- Strata 0.1.83 installs again: its engine archive is a concatenated multi-member gzip stream, and
  the installer read only the first member. Every member is now read.

The Windows installer is unsigned. Native Windows desktop acceptance is still pending.

## 0.7.0 (2026-12-17)

- Managed engine pins move to their latest upstream releases, in place: llama.cpp build `b13368`
  (stable release v1.2.0), Basalt 0.8.0, Strata v0.2.33 with Control and Qwen engine `0.1.83` and
  Qwen4 shape component `q4-lite-0.1.83`, PolyStrata `0.2.20-poly.16`, Edge0 0.3.2 on Linux and
  0.3.1 on Windows (with its picture reader moved to Strata 0.1.83), NInfer commit `06013e6` on
  Linux and 0.9.1 on Windows, FreeToken 0.2.5 on Linux and `0.2.5+g8a920adc1` on Windows, and
  vLLM 0.35.0 on Linux while the Windows community port stays at `v0.34.0-win-cu132-py314`.
- The Linux Python locks move to FreeToken 0.2.5 and vLLM 0.35.0, and the Windows FreeToken lock
  to `0.2.5+g8a920adc1`. FreeToken 0.2.5 asks for CUDA toolkit headers and runtime on Windows;
  the lock holds those wheels and no compiler package.
- Basalt 0.8.0 ships `pyproject.toml` and `uv.lock` instead of `requirements.txt` and drops
  `basalt-probe`; the installer checks the new layout and still bundles `pypdf` 7.0.1.

The Windows installer is unsigned. Native Windows desktop acceptance is still pending.

## 0.6.0 (2026-12-11)

- **Unload** frees the GPU and parks the model for a cold start on the next inference request.
  The new **Pause model loading** tray item blocks starts, wakes and switches while allowing a
  loaded model to keep serving. The control socket exposes the pause at `POST /model-loading`,
  and requests that need a load receive `503 model_loading_paused` while it is active.
  Ownership-checked `POST /unload-if-current` still holds the model stopped.
- **Roles** uses the running gateway's routing policy and loading state to show what a request
  will do.
- The model editor shows the slot controls each engine supports. Applying a slot count replaces
  the corresponding raw argument. The public model list also reports an explicit vLLM request cap.
- Managed engine pins now include Basalt 0.7.3 and PolyStrata 0.2.20-poly.13. The Basalt catalog
  includes STQ variants, and the Strata 0.2.29 download metadata matches the engine recipes.

The Windows installer is unsigned. Native Windows desktop acceptance is still pending.

## 0.5.0 (2026-12-09)

Verified on Windows x86-64: the steps of `scripts/check.sh` that run on this platform were run
one by one and passed, the Unix-tool steps among them with the Git Bash of this machine on the
PATH. The steps that need tools this platform does not have could not run here: the Playwright
step needs a browser and hours, the `shellcheck` and `makepkg` steps need tools that are not
installed on Windows, and the optional advisory and licence step was skipped, the way the gate
skips it when cargo-deny is not installed. The Windows x86-64 installer and the portable zip are
built from this tag by the hosted workflow. The Linux package of this release is built by the
same workflow from the code of this tag, and it is installed, run and removed in Arch and Ubuntu
24.04 containers there; it was not run natively on a Linux PC.

The release feed was read against the real GitHub API on this machine before this release: Basalt
v0.7.2, NInfer v0.9.1 and Strata v0.2.29 (the Control bundle 0.1.78 and the engine package 0.1.73
of the older `v0.2.25` release) were found with the sizes and digests the releases publish, which
are the ones the pinned recipes use. The offer itself was shown on this machine with a newer build
of Basalt, and was taken back afterwards.

Known issues: the Windows installer is not code-signed, so SmartScreen warns when it is started;
AMD cards are offered but untested; the packages carry no engine, which the app installs on
request; the tests that cannot pass on this platform are marked for a native Windows run and stay
out of the gate here; a Strata install that is already on the PC keeps its Control bundle until it
is reinstalled by hand, because the version of the runtime is the engine's and a new Control is
not seen as an update; PolyStrata is not part of the release feed, because its release publishes
no digest for the Python server that would have to be installed beside the engine.

The managed engine builds move to their newest upstream releases, in place, with the digests
those releases publish:

- **Basalt 0.7.2** on Linux and Windows x86-64. The release archive, its SHA-256 and its size
  change; the CUDA 13 runtime libraries beside it and the Python it runs under stay as they
  were.
- **Strata Control 0.1.78**, from the `v0.2.29` release feed. The Qwen engine stays at 0.1.73
  (`v0.2.25` still publishes it), and the Qwen4 shape component moves to `strata-q4-lite`
  0.1.77.

The Engines screen tells the truth about newer versions. The Versions card showed vLLM's Windows
and Linux sentences in the panel of every other engine, and it said of every engine that a check
had found nothing newer, although the release feeds of the product cover llama.cpp and the engines
that publish release archives. Every
engine now carries whether the feeds cover it: the card says that nothing is looked up for an
engine they do not, and the vLLM sentences are told in vLLM's own panel only.

The engines that publish release archives on GitHub are read like llama.cpp's releases are. A
background check asks for the newest release of Basalt (`jesdga95/basalt`), of NInfer
(`natpate/ninfer-windows`) and of Strata (`Niko1221/Strata`, whose own feed beside its archives
names the Control bundle and the engine package of every platform and build), reads the SHA-256
that the release publishes for each file, and writes what it found to `feeds/releases.json`. A
release that is newer than the installed build **and** newer than the pinned one is offered in the
row of that engine, and the person's click installs it: the plan is the engine's own recipe, with
the release archive the release published and the download address the recipe builds. An engine
whose release publishes no digest for the file is never offered, and a build that is not the
product's own is never offered either.

## 0.4.0 (2026-12-07)

Verified on Windows x86-64: `scripts/check.sh` passed on this code. The two Windows cross
steps were skipped, because the x86_64-pc-windows-gnu target is not installed on this machine,
and the Playwright step ran in four shards with one worker each, because the whole suite needs
hours here. The optional advisory and licence step was skipped, the way the gate skips it when
cargo-deny is not installed: the policy in deny.toml does not cover two crates that the
dependency set already carried before this release (aws-lc-sys and webpki-root-certs), and that
gap is not part of it. The Windows x86-64 installer, the portable zip and their checksums are
built from this tag by the hosted workflow. The Linux package of this release was built by the hosted workflow from the code of this
tag, and it was installed, run and removed in Arch and Ubuntu 24.04 containers; it was not run
natively on a Linux PC.

The engine builds of this release were taken from their upstream release with the digest
that release publishes. Basalt 0.7.1 was qualified on this machine: the Qwen4-35B-A3B pack of
the catalog was downloaded, its digest checked, the model loaded on an RTX 5090, and it answered
a text and an image request. The other engines were installed and their installation checked,
but no model was loaded from them here. Known issues: the Windows installer is not code-signed,
so SmartScreen warns when it is started; AMD cards are offered but untested; the packages carry
no engine, which the app installs on request; eleven tests that cannot pass on this platform
are marked for a native Windows run and stay out of the gate here; a Strata install that is
already on the PC keeps its Control bundle until it is reinstalled by hand, because the version
of the runtime is the engine's and a new Control is not seen as an update.

- **Qwen4-35B-A3B on Basalt.** The model catalog of Basalt offers the model's own pack,
  `Qwen4-35B-A3B-NVFP4.basalt` (NVFP4), built from Qwen's Apache-2.0 checkpoint with the MTP and
  the DFlash 2 drafter and the picture reader inside. Its row starts with `--kv int8 --vision
  dynamic`, so the model reads images from the first start. The pack needs about 21 GiB on the
  card and 2 GiB of system memory; the n-gram table it holds is read from the SSD. The loader of
  that architecture came to Basalt after 0.6.2, so the pack needs Basalt 0.7.1 or later.

- **The project is under the Apache License 2.0 alone.** The MIT licence of the project ends
  with 0.3.0; the licences of the third-party code the programs ship and of the patched upstreams
  are unchanged.

- The hosted workflow builds the Linux package now, next to the Windows installer and the portable
  zip. The package of this release was installed, run and removed in Arch and Ubuntu 24.04
  containers.

- Engine installation and updates now offer Basalt 0.7.1, PolyStrata 0.2.20-poly.12 and Strata
  release 0.2.28 with Control 0.1.75.2 and the Qwen4 shape engine 0.1.75.1. llama.cpp b12977,
  Edge0 0.3.2 on Linux and 0.3.1 on Windows, vLLM 0.34.0, FreeToken 0.2.4, Linux NInfer at
  revision `22fefbb` and Windows NInfer at port 0.9.1 were already at their newest upstream
  release and stay.

- A pack of an engine's own format that fits but has no speed figure of this PC's class is now
  offered without a speed, instead of being listed among the pairs that fit nowhere.

## 0.3.0 (2026-12-06)

Verified on Linux x86-64: `scripts/check.sh --release` passed on this code, and the release package
was installed, run and removed in Arch and Ubuntu 24.04 containers. The Windows x86-64 installer,
portable zip and their checksums were built from this tag by the hosted workflow; a native Windows
run of this build is still to come. Known issues: the Windows installer is not code-signed, so
SmartScreen warns when it is started; AMD cards are offered but untested; the packages carry no
engine, which the app installs on request.

- **Engines → Update, Repair, Reinstall and Switch** now update the build of the row they were
  pressed on. Where an engine had several registrations (one beside a block of the catalog's own
  and the engine's own id), the install went to the plan's default id instead, so the models of
  the chosen build stayed on the old version.

- Added Qwen4-35B-A3B setup recommendations for llama.cpp and Strata. The model
  catalog also includes Qwen4 choices for PolyStrata, FreeToken and Linux NInfer.

- **Models → Browse by engine** opens a catalog for one backend. It lists that engine’s model
  cards and lets you select a recommended pack or another supported quant. A file already
  used by another engine can be registered for this backend without downloading it again.
- Engine installation and updates now offer llama.cpp b12977, Basalt 0.6.2,
  PolyStrata 0.2.20-poly.10, vLLM 0.34.0 and FreeToken 0.2.4 (the Windows port is a beta).
  Strata release 0.2.28 supplies Control 0.1.75.0, the base CUDA engine 0.1.73 and
  the Qwen4 shape engine 0.1.74 on Linux and Windows. Edge0 uses 0.3.2 on Linux and 0.3.1 on Windows.
  Linux NInfer builds revision `22fefbb`. Windows NInfer uses port 0.9.1.
- **Models → Add model → Hugging Face** lists released chat models by engine. Choosing a model
  opens its repository and file for review before downloading. The Basalt choices include Qwen3.6-35B-A3B NVFP4,
  all three Gemma 4 IT packs and ERNIE 5.5 Flash Preview. vLLM can register a supported model by
  repository ID, and FreeToken accepts supported GGUF weights alongside its model directories.
- The Basalt model editor and the public model list now show the context available to one
  request when multiple slots share the total. Saving an inactive model leaves the active
  model running, including when another client switches models while the editor is open.
- Engine setup shows download progress and the measured transfer rate, then identifies each local
  installation step. Before a download starts, the setup shows the size of the files.
- The Engines screen marks Basalt as incompatible when the detected GPUs lack the required
  compute capability. The install and folder-selection actions are hidden for those PCs.

## 0.2.0-beta.1 (unreleased candidate, build B)

Build A (`0.1.0`) with four engines on newer pins: llama.cpp, Strata, PolyStrata and vLLM (Windows),
each run natively on Windows (RTX 5090, 2026-11-15). llama.cpp `b12359` decoded 3.2 % slower than
`b11960` there and is kept by the maintainer's decision (below). Platforms and known issues as in
`0.1.0`.

### Build B candidate: engine upgrades (after build A, not yet accepted)

- Basalt 0.4.1 is the eighth engine, installed by the app on Linux x86-64 and on Windows x64 from
  its release archives (66,303,795 and 64,982,457 bytes, the digests the release states), beside the
  CPython the Strata recipe carries (unpacked as `python/`, named to the server with `--python`) and,
  on Windows, the CUDA 13.5 runtime DLLs beside `bin/basalt.exe`, and on Linux the three CUDA 13.5
  libraries `bin/basalt` is linked against (`libcudart.so.13`, `libcublas.so.13`, `libcublasLt.so.13`,
  taken out of NVIDIA's two PyPI wheels into a `cuda/` folder of the install, which the launch puts in
  front of the loader's path with `LD_LIBRARY_PATH`); `pypdf` 7.0.1 goes into that Python's
  `site-packages` on both systems, because the server reads PDF documents with it. No CUDA toolkit,
  compiler or administrator rights are asked for. A PC whose cards hold no NVIDIA card of compute
  capability 12.0, or no driver of the R580 branch, is refused before a byte is fetched, and there is
  no adopt-only path. The adapter writes `serve <pack> --alias <served id> --host 127.0.0.1 --port
  <port> --max-context <context>` and then the host's card (`--gpu`) and the setup's 2717 MiB reserve
  (`--vram-reserve-mib`) when no source states one; ten typed knobs cover the memory, the slots, the
  cache, the placement, the thinking and the pictures, and readiness waits for `loaded` to turn true on
  `/health`, which the server answers while it is still reading the pack. Its request figures are read
  from the server's `/metrics` (`basalt-metrics`: live rates, cumulative tokens and the engine's own
  record of each finished request, from which the decode and prompt times, the average speeds and the
  draft counts are summed, as the server's own totals of time are not the times its rates stand on). An engine that states its refusal of a start in a line of its own
  (Basalt's `[server] error: ...`) has that text as the reason of the start: `startup.last_error`, an
  error event and the words of the exit's events carry it, where the status showed nothing before. A `.basalt` file is the
  model format: one file holds the weights, the tokenizer, the template, the drafter and the vision
  projector, so a Basalt model has no projector file and no reader program, and the "Understand images"
  switch writes `--vision dynamic`. Nothing inside a pack is read here, so a Basalt row's fit verdict
  says `unknown`. The 27B example row is the shape that started on an RTX 5090 with the desktop running
  (`--max-context 196608`, `--parallel 2`, a reserve of 2048 MiB): the engine refused 262144, with 4 slots
  and with 2, although its own two figures said it fit. Both published packs (the 27B and the Flash-Next
  default) are offered as pairs, each with the memory floor its load was measured at (a candidate may now
  state a floor for a `.basalt` pack): the recommendation places a pack by that floor on a PC with a card
  of compute capability 12.0 and gives it the speed measured on one RTX 5090 (the decode of an almost
  empty context, 232 tokens/s for the 27B pack and 247 for Flash-Next, one cold run each), so that on a
  Blackwell card with 31000 MiB and 60000 MiB of system memory Flash-Next is the engine's pick and, with
  less system memory, the 27B pack. A pack is never given an estimated speed, and its class of
  system memory is its own floor (the 27B keeps all but 2.4 GiB on the card), so the figure speaks for
  every PC that meets the pack's floors on a card of the same class, a 32 GiB PC with a 5090 included;
  a PC it does not speak for (a card above about 64 GiB or below about 16 GiB) still lists the pair
  with its needs among those that fit nowhere. The wizard's "Choose a file"
  asks for a `.basalt` file when the chosen engine is Basalt. An example catalog is [examples/basalt.models.toml](examples/basalt.models.toml)
  and the install is written up under
  [Basalt on Linux and Windows](docs/backend-installers.md#basalt-on-linux-and-windows-with-an-nvidia-blackwell-card).
  **Basalt was installed, started and answered on Linux on one RTX 5090 (2026-11-18); on Windows it is
  compiled and linted only.**

- The Memory slider of the model page can go past the length a model's file states, for models the new table `pairs/context.toml` vouches for (the model's or the engine's makers describe a YaRN extension, with the source and the sentence quoted there), on llama.cpp and Strata only: stops at twice and four times the length the makers trained for, written as the three `rope` fields and, on Strata, a 32,768-token cache window; going back below the trained length takes them out of a row whose rope words are the slider's own (words a preset sets stay, and such a row is left to Expert). The page names who describes it (the model card where it reaches as far as the engine's document, a factor worked out here where the source states none, "experimental" where the engine's document speaks) and, for a model whose makers document more than this engine offers, says the engine is the limit. A model in no family of the table, one the makers state no extension for, and a file that already scales its own rope, ends at the length its file states. The preview answers it as `context_reach`, takes fields that leave a row (`unset`) beside the fields to set, a row's system-memory figure counts the KV cache a Strata window pins there, and the dashboard writes a million tokens as `1M`.

- A Strata row that states `--rope-scaling yarn` and no `--yarn-orig-ctx` is read from the original context the engine really starts from: the header's `<arch>.rope.scaling.original_context_length`, else the 262,144 it compiles in (engine 0.1.59, `rope_scaling.hpp` and `generate.cpp`), not from the file's context length as llama.cpp does; the slider's "managed" reading and the row's memory ceiling follow it.

- Edge0 moves from `v0.2.0` to `v0.3.0` (commit `bc2dc409`, released 2026-11-17), on Windows (the
  release's x64 ZIP) and on Linux (the source of that commit, built on the PC); digests and sizes from
  the release and from the downloaded files. The release is fixes in `edge0-infer` and the engine and a
  model download in upstream's own chat app, which the product does not unpack. For a CUDA card nothing
  the adapter reaches changed: launch contract 5 is contract 4 plus the macOS (Metal) templates, the
  CUDA launch templates and the server are the same files, `serve --help` prints the same text, and
  `inspect --json` gives the same report with one more field. The engine inside is still edge0-strata
  0.1.55, and `edge0-infer` itself still states 0.2.0, so an adopted checkout of `v0.3.0` reads as
  0.2.0. An install of 0.2.0 keeps running; "Update" installs 0.3.0 beside it. Verified on Linux
  (RTX 5090, CUDA Toolkit 13.5, GCC 16): "Install" on the Engines screen of the real window, in a
  fresh home, built and published 0.3.0 in 356 s while another model was answering (482 MB; the job
  log has the three checks passing, `strata --version` reporting 0.1.55), and by hand the recipe's
  four `cmake` steps took 163 s and 22 s and `inspect --json` on the Edge0 145B Q3_K folder equals
  0.2.0's. No model was started on 0.3.0, so the measured figure of the pair stays the one of 0.2.0
  and is shown as taken on another build. The Windows ZIP was unpacked and listed, never run; its
  engine is now built with `nvcc` 13.1 (0.2.0: toolkit 13.5), beside the same cuBLAS 13.5 DLLs.

- Edge0 reads images, and every Edge0 model has a working "Understand images (Vision)" switch. The product said Edge0 reads none (the entry on the model page's memory and thinking below said so, as did the model page, the model list's `vision` and the gateway, which turned a picture away), from a reading of the native server's "images rejected" row of `local-server.md` that does not apply to a model Edge0 delegates to its engine: `edge0-infer serve` forwards a request to the engine unchanged, and the engine reads a picture when its launch template holds a `vision` object. The row states images as every other Edge0 word does: the `mmproj` key and `--strata-arg --vision` in `args`; the switch writes both and takes the pair out again. The reader runs on the processor beside the engine (Strata's `strata-vision` program, about 1 GB of system memory, no GPU memory), so it always fits easily and is on by default: the pair `edge0-145b-q3k` has images on on every class it is offered on, a download of a model folder from the Hugging Face tab takes the folder's picture reader as a member of the folder and writes the row with images on, and the folder result is tagged "Images" (`model_folder.vision`). `edge0-145b-q3k` moves to revision `a19f88cc07d78047c273cdb88f3250f36c143999` of `Edge0/Edge0-145B-q3k`, which holds the reader (`mmproj-BF16.gguf`, 907,543,008 bytes, the same file the Strata pair of that base model pins): the 68 files of the model are unchanged, so a folder of the first revision on disk stays valid and gets the reader from the switch (0.9 GB). An Edge0 install from before the reader program was part of it needs "Reinstall the tested version" on Engines (the refusal `vision_encoder_missing` says so, before anything is fetched). The switch, the start and the gateway read "the row states images" the same way, in either spelling (`--strata-arg --vision`, `--strata-arg=--vision`); a template of the engine that cannot be read or parsed refuses the start before the running model stops, and an install the product did not make is neither refused by the switch nor written by the start (which says so in one line). The offer's `reader` carries `on_processor`.

- The model page offers the memory and the thinking of every engine that takes them at its start: Edge0's memory (`--context`, up to the length of its skeleton's header) and thinking level (`--reasoning-effort`, carried behind `--strata-arg`), FreeToken's memory (`--max-seq-len-override`) and vLLM's thinking on and off (`--default-chat-template-kwargs`); FreeToken says it has no start setting for the thinking. (The earlier wording of this entry, "Edge0 reads no images", was wrong: see the entry on Edge0's images above.)

- llama.cpp moves from `b11960` (v0.8.0, CUDA 13.4) to `b12359` (v1.0.0, CUDA 13.5), on Linux and
  Windows; digests and sizes from the release, the Windows archives listed and hashed. A CUDA 13.4
  install of `b11960` keeps its reading and its rows; "Update" installs `b12359` beside it, and
  "Roll back to b11960" returns to the kept build.
- The Windows CUDA build of llama.cpp needs an NVIDIA driver of branch R620 or newer (it was R615).
  An older driver gets the Vulkan build, and the plan says to update the driver; an installed CUDA
  13.4 build keeps running. On Linux the CUDA 13 build needs the CUDA 13.5 libraries.
- The shipped llama.cpp figures (measured on `b11960`) now show as figures of another build.
- Measured on the RTX 5090 (gpt-oss 20B, 15 streamed prompts, client clock, ten interleaved passes):
  `b12359` 347.7 to 350.8 tok/s against 360.0 to 361.5 for `b11960`, 3.2 % slower; card memory, RAM
  and every functional check the same. Kept by the maintainer's decision. The product's start options
  (for example the automatic placement of experts in system memory) were not tuned for 1.0.0.
- llama.cpp's removed `--no-mmap`, `--mmap`, `--mlock` and `--direct-io` are refused in a row, a
  preset or a request with the `--load-mode` value that replaces them, before anything is stopped;
  `--defrag-thold` is left out with a note. The raw-argument field no longer suggests `--no-mmap`.
- The version of an adopted llama.cpp build is read from the `version: 1.0.0-dev (build 12359, …)`
  line `b11960` and `b12359` print (it was left empty).
- Strata moves from release `v0.2.11` (Control and engine 0.1.57) to `v0.2.13` (0.1.59), on Linux and
  Windows; digests and sizes from the release API, the Windows archives hashed and listed. On Linux the
  Control bundle is 0.1.59.1, the one Strata's signed feed names (its server, tools and data are the
  Windows 0.1.59 ones). An installed 0.1.57 keeps running until "Update"; its prepared models stay.
- The adapter needs no change for 0.1.59: every name it reaches in Strata's server is there, the
  engine's options are unchanged, the bundled Python and the preparation tools are the same files,
  and upstream's memory tiers and low-RAM rule are unchanged (the Strata offer of every PC class
  stays). A test now holds a real runtime to those names when pointed at one.
- Strata 0.1.59 reads an Unsloth `UD-*` file's Q8_0 hyper-connection projections by itself on CUDA,
  and with `--batch` 2 or more its own per-request rates include the wait to join the batch. A call of
  an undeclared tool stays text, as before (`strata_rejected_tool_calls`, now in the agent guide).
- The shipped Strata figures (measured on 0.1.57) now show as figures of another build.
- PolyStrata moves from `0.1.45-poly.7` to `0.1.45-poly.9` on Windows (the only system it is installed
  on); the engine ZIP's digest and size from the release API, the source ZIP hashed from its download,
  both listed. PolyStrata's own notes say the Windows engine of poly.8 and poly.9 was built but not run
  on Windows; the engine's row now says so. The adapter needs no change: every option the product
  writes and every name it reaches in the server are there with the same meaning. The engine now
  leaves 30 % of the processors free and, when the experts outside VRAM do not fit in the free RAM,
  keeps the most used ones there and reads the rest from the SSD; the product keeps both defaults. An
  installed poly.7 keeps running until "Update". PolyStrata still has no model by button.
- vLLM moves from the Windows port's `v0.29.0-win-cu132-py314` to `v0.33.0-win-cu132-py314` on Windows
  (CPython 3.14.2, PyTorch 2.14.0+cu132, triton-windows 3.8.0.post29); the wheel's digest and size from
  the release API and its download, and a new Windows lock of 156 packages, every one at the version
  of the port's tested `constraints-cu132-py314.txt`. The port's makers ran 0.33.0 on an RTX 3090 only
  ("Blackwell hardware was not tested"); 0.29.0 had a tester's RTX 5090 run. The engine's row now says
  so. An installed 0.29.0 keeps running until "Update". The Linux pin stays at 0.29.0 (PyPI has 0.33.0,
  which needs Python 3.11 or newer) until the Linux check, so the WSL2 steps still install 0.29.0 and
  now name that version themselves.
- vLLM 0.32 and newer build the tool-call parser at the start and stop when the tokenizer lacks its
  token (`mistral`: `[TOOL_CALLS]`; `llama3_json`: `<|python_tag|>`); 0.29.0 started and answered every
  chat with a 500. For a local model folder the adapter now leaves its own parser out when the token is
  certainly missing, and refuses a parser the row or the request names, in the window's words, before
  anything is stopped. Every option the adapter writes still exists in 0.33.0 with the same meaning.
- Edge0 `v0.2.0` (launch contract 4), FreeToken `0.2.2+g9866a699f` and NInfer's port `v0.9.1` were
  checked on 2026-11-15: nothing newer exists for Windows, and every pinned file is still there with
  its pinned digest. They stay.
- Linux builds Edge0, PolyStrata and NInfer from pinned source, so all seven engines now install from the
  app on Linux (none of the three publishes a Linux binary; they were adopt-only). "Install the tested
  version" downloads the source of Edge0 `0.2.0` (commit `3203c398`), PolyStrata `0.1.45-poly.9`
  (`83a7a33`) or NInfer `64d10fb` (the commit the maintainer's PC runs: upstream's `master` renamed two
  options the adapter writes), each pinned by SHA-256 with the ggml source and, for Edge0 and PolyStrata,
  the Python of Strata's Control bundle, and builds it with the PC's own CUDA Toolkit, CMake, Ninja and
  compiler. The app installs none of those and never asks for administrator rights: a PC without them is
  refused before anything is downloaded, with a sentence that names what is missing (six new messages,
  English and German), and "Adopt existing…" stays beside the install. An install runs only the plan the
  recipe makes for this PC at that moment; any other plan is refused in words (`plan_not_current`), because
  no judgement of a step's arguments can say what `cmake` will do with them. The job has a stage "Building on this
  PC" with no percentage, the source and every object file are deleted after the install (a cancel and a
  step past its time end `ninja` and every compile job it started, not only `cmake`), and a CUDA 13.2
  compiler before nvcc build 13.2.86 (CUDA 13.2.2) is refused for an RTX 50 series card (wrong answers on
  `sm_120`). The built
  engine uses the CUDA libraries of its toolkit, which has to stay installed; NInfer on Linux needs an
  RTX 5090 and reads version 3 `.ninfer` artifacts. The setup's engine step offers all three as
  installable. The one-button setup words such a refusal in the language of the window too.
- The three source builds, run natively on 2026-11-16 (RTX 5090 32 GiB, driver 620.70.06, CUDA Toolkit 13.4,
  GCC 16.2.1, CMake 4.5, Ninja, 16 threads; a fresh home, every step through the real window, the toolkit's
  `bin` folder not on the window's `PATH`): the install, from the click to the published runtime (download,
  build and checks), took 256 s for Edge0 `0.2.0` (the runtime is 476 MB), 158 s for PolyStrata
  `0.1.45-poly.9` (424 MB) and 213 s for NInfer `64d10fb` (286 MB). `nvcc` was found in `/opt/cuda/bin`
  although it was not on the `PATH`, and the build steps ran with that folder first (the job log says
  so); Edge0's engine was built for `-DCMAKE_CUDA_ARCHITECTURES=120`. The log kept the compiler output
  and the check lines; after each install the staging folder was empty and no compiler was left. A
  cancel while NInfer was compiling (35 processes) ended them all within 2 s and left no runtime
  folder; "Reinstall the tested version" of PolyStrata while another model served rebuilt it in
  place, and that model started afterwards. A model answered through the gateway on each engine: Edge0
  145B Q3_K (the one-button setup found the engine installed and downloaded the 98 GB model folder;
  loaded in 21 s; 139, 147 and 149 tokens/s over three answers of 1000 tokens), a 27B `.ninfer`
  version 3 artifact on NInfer and a GLM 5.3 Flash GGUF on PolyStrata (Strata's bundled Python with
  pillow 13.0.0 started both servers). Eight back-to-back switches NInfer, PolyStrata, NInfer, Edge0,
  NInfer, NInfer, PolyStrata, Edge0 were ready in 4 to 16 s each and all answered (without the port
  fix below, the first start after NInfer stopped was refused for about a minute). Not verified: a PC
  without the toolchain or with an old CMake or toolkit (tests with fake tools only), a driver as old as
  580.65, a PC with several cards, another distribution, and Windows behaviour of the port settling. The
  record is in [Linux acceptance](docs/development/linux-acceptance.md#engines-built-from-source).
- Edge0 145B Q3_K measured on Linux (RTX 5090 32 GiB, driver 620.70.06, CUDA Toolkit 13.4, Edge0 `0.2.0`
  built from source, 2026-11-16, engine started by hand): the shipped row decodes 138 tokens/s, prefills
  about 4,050 tokens/s, holds 29,007 MiB of the card and 45,470 MiB of RAM, and is within 5 % of the best
  configuration found (`du=q4` +4.8 %, no measurable quality loss with thinking on; no reserve fails with
  "verify: instantiate: out of memory"). The figure is a measured recipe in `pairs/measured/`, so the pair
  counts as measured on a PC of this rig; the record is in
  [Linux acceptance](docs/development/linux-acceptance.md#edge0-on-linux).
- The Hugging Face tab lists an Edge0 model folder (`Edge0/Edge0-145B-q3k` and its three siblings) as that
  folder: its whole size ("98.1 GB in 68 files"), no "Images" tag, no bar and no verdict from one
  file's size ("Fit not known", or the shipped setup entry's own verdict for the 145B Q3_K), and no
  single GGUF file of it as a quant to download; the open page says to set it up from Models or add it
  from this PC. The licence tag shows its whole text as a tooltip, and a long file name no longer
  pushes the fit verdict out of its line.
- The Hugging Face tab downloads and sets up an Edge0 model folder whole ("Download and set up"): it
  reads the listing again at the commit the page showed, checks every file (a large file against the
  SHA-256 the hub publishes; a small file the hub keeps in git against its length and git object id,
  which gives the SHA-256 the download is held to), refuses a folder Edge0 would not run before any
  large file, installs the engine first when it is missing, adds the row and starts it. The same on
  Linux and Windows (compiled for Windows, not run there yet). The search says before the download
  whether this PC runs the folder (an estimate, not a measurement, for a folder no shipped entry sets
  up: the memory check's rule and the shipped entry's measured floor, which counts the engine's own
  memory), how much is still to download (what an interrupted download staged counts, so it can be
  continued on a disk with room for the rest) and how much room the disk has. Every file is verified
  before the model is added; the row records the folder and the repository, not the checksums. Closing
  the panel does not stop the setup, and the tab follows it again, also while it only reads the file
  list; a cancel says what it left by where the setup stood. The folder page's button stays in view at the
  bottom of the panel, and the tab's empty state shows its title above its text.

### Fixes from build A's native acceptance

- Every Edge0 launch carries `du=q8`, `ple-io=direct` and a 4096 MiB card reserve unless its row
  states them; only the released model's row had them, so a row of an own folder ran without them.
  A Strata row that states no `--vram-reserve-mib` (a row of an older build, a hand-written row, an
  own file added while the card was unknown) launches with the setup's floor of 2717 MiB, and the fit
  counts it; `STRATA_PLE_AUTO_RAM=0` was already set for every Strata launch.
- `GET /v1/models` no longer lists a row that cannot start as it is set up (a Strata row without its
  pack, an Edge0 folder without one of its files): its names answer 404 `model_not_found`, as an
  archived card's do. The model that runs is always listed.
- A card that cannot start says exactly the ways out it shows as buttons. On a PC without llama.cpp a
  file Strata does not run offers "Set up llama.cpp" (it opens Engines) instead of naming an "Add
  with llama.cpp" button that was not there; a folder card names the released model only where it is
  on offer; Home and the model page, which remove no card, no longer say "remove the card"; a Strata
  card without its pack shows "Finish setup" on Home and its page too.
- Home shows a faulted default's reason and ways in every state, also when it was stopped on purpose
  in the last session (the strip of the model showed neither); a start, retry or wake is not offered.
- A toast that leaves by itself stays as long as its words take to read (70 ms a character, 5 to 20
  s): a two-sentence refusal left after 5 s before.
- The recommendation table of the Windows PCs names the version it was generated from.

### Fixes from build B's native acceptance

- "Update" after a roll back works: the pinned version's folder is the one the roll back kept, and
  the update was refused with "the folder of this version is in use". An install of a kept revision
  now returns to it as a roll back does (same folder, program and digests), without a download.
- After a roll back the Engines row names the build it returned to: a kept revision keeps its name
  ("0.1.59 (cuda13)" stood over version 0.1.57).
- vLLM on Windows writes its output as UTF-8: its progress bars ended in "--- Logging error ---
  UnicodeEncodeError" in the code page of the PC.
- "Add model" refuses a file another card runs before it prepares anything: added with PolyStrata,
  the tokenizer was prepared first and its folder stayed behind for a card that was never made.
- A Strata row whose `--mtp` folder is missing or incomplete starts without its draft layers and
  runs slower, as before, and now says so: one `draft_layers_unavailable` warning in the event log
  (once per run for each folder and problem) and a `note:` line of `ib doctor`, naming the folder and
  the file.
- The job logs of the setup and of "Add model" keep the lines of the llama.cpp gguf-py fetch: the log
  was opened a second time for the preparation and cleared, so a failed pack showed none of them.
- The model page says "runs without its draft layers (MTP) and is slower", with the button that
  fetches them, when a running model has them on offer and its start left them out; it said the
  file had no look-ahead head. `/status` writes `draft_layers` for the `--mtp=<folder>` spelling too.
- Every Strata row has a new prompt-cache identity and a new speed-history profile: the start line
  lost the seven kernel switches and the adapter changed, and both are part of the identity. A saved
  Strata prompt cache is built again on first use and the speed history starts a new profile.
- The Linux package's installer and its README name the window as what a new install starts first:
  they said `ib app`, which has no catalog before the setup made one and ended with the daemon's
  error.
- The setup wizard's code loads when the wizard opens, which takes about 42 KiB gzip out of the
  window's first load; building from source had stopped at the initial-JavaScript budget.
- "Make it faster (load MTP)" repairs a draft folder that lost a file after the setup: the step that
  makes `dense.txt` was judged done by that file and its marker alone, so a missing `experts.bin`
  was never made again and the setup ended on "Everything is ready" with nothing repaired. A step
  is now done only while its file and the other files of its folder (`--pack`, `--mtp`) are there
  with bytes in them, as the launch asks.
- The Windows installer says so when it finds the settings of an earlier install: a new install used
  them, the changed ports among them, without a word. One box now names the folders and how to
  start fresh (the uninstaller's box "Also delete models, engines and settings", or
  `ib.exe uninstall-data`); it does not show on an update or in a silent or passive run, and it
  deletes nothing. The install guide has a "Start fresh" section, and the Linux package README names
  `ib uninstall-data` for the data the removal leaves.
- Images work by default. A tester could not switch images on for a model that reads them: the
  setup wrote no picture reader and the page asked for a word nothing writes. Now every model on
  llama.cpp, Strata or NInfer has a switch on its page that works both ways: "on" finds the picture
  reader (pinned for the ten shipped models that read images, beside the model file, or in the
  model's repository), fetches it with its progress, and restarts once. The setup switches images
  on by itself where the reader fits as easily as without it, and says the cost where it leaves
  them off. Strata's reader starts with the first picture and holds no GPU memory otherwise
  (measured: 1.7 GB while it reads, gone after about two minutes; text speed unchanged), so every
  Strata pair has images on. A model added from a file or from Hugging Face gets a reader that is
  there; removing a model removes a reader no other model uses.
- The public port refuses an image for a model that runs with images off in its own words (400
  `vision_unavailable`, naming the switch) instead of relaying the engine's sentence, and the rows
  of `GET /v1/models` say `"vision": true | false | null`.
- With display scaling, the window's panel could slide out of view on the model page's Expert tab
  and in Settings, hiding the top bar and the menus; long lists were cut off in a small window.
- A switch right after a model ran on an engine that listens with `SO_REUSEPORT` only (upstream NInfer) no longer
  fails with "Address already in use" and ends stopped: the engine's port is settled at every launch, after the
  old model has stopped, and the next free port is taken when the first choice only lingers from the engine
  that left it (`ib status` names it as `backend_port`); a port something answers on is still refused. The
  engine's port can differ from one launch to the next, a restart of the same model included, and is not
  one that another daemon's public port stands for: a client uses the public port only and never caches or
  scrapes `backend_port`. Windows is unchanged: a port that does not bind still counts as taken there (the
  passing over is not qualified on Windows).
- The control socket takes a request the moment it arrives: the daemon's accept loop waited a blind 50 ms
  when idle, which put 0 to 50 ms in front of every request of the window and of `ib`. A wait that
  says "readable" while `accept` finds nothing is not believed twice in a row (the next turn
  sleeps the 50 ms), so the loop cannot spin a core. A wait that fails, a signal that interrupts it
  included, sleeps the whole 50 ms (the old loop), it does not look at the flags at once. Windows: the
  wait is `WSAPoll` on the Winsock `AF_UNIX` listener, compiled and type-checked and never run (wine has
  no `AF_UNIX`, and every socket test is Unix-only); whether the provider reports a waiting client as
  readable is unknown, and each way it can go wrong ends at the old behaviour: a failed call sleeps 50 ms,
  a poll that never reports readiness times out after 50 ms and then accepts, and one that always does
  alternates with a 50 ms sleep, so the latency is never worse than before and nothing is shown to be
  better.
- The window's poller copies less: the newest dashboard is one shared view that the mailbox, the event and the
  tray read (it was copied four times a poll and the tray copied the model list again), its status is decoded
  once when the view is made (it was decoded three times a poll), and the event hands the toolkit the document as
  it stands. A poll's own work at a 70-model catalog: 5.1 ms median before, 3.0 ms after.
- The shell sends the dashboard to the window only when it is not the document the window already has (a hash
  of the daemon's answer, kept for an answer that states its own `sampled_at_ms`; a page that has painted is
  sent the next one whatever it is). A live daemon's answer moves every second (clock, counters, sensors), so a
  window on a running daemon still gets one event a second; what the rule holds back is a poll that read one
  publish twice.
- The window's dashboard event leaves out the model list while the window holds the list of the event's
  `models_revision`, which is 98 % of it: a daemon with 70 models sent 178.7 KB once a second and now sends 5.1 KB
  (the whole document goes with the first poll, with a new revision and after a page reports it painted; a page
  that holds no list for the revision of an event reads the whole document by command and applies nothing
  half). The revision covers every field of a model row and of the list but `fit_machine` (a test walks them),
  and now the reserve notice of a verdict as well; `fit_machine` is outside it on purpose, because it moves with
  every MiB of free memory and is served beside `gpu` at every poll, and the host's free commit of a
  `commit_tight` row counts in whole GiB, the figure a row words (a count to the MiB would send the list at
  every poll of a Windows host with a tight row). The list the page completes an event with is the one the
  shell served, so a verdict carried through a model's load ends with the load. The 178.7 to 5.1 KB was
  measured on Linux, on an idle daemon. Windows: the shell's and the revision's code is platform neutral and
  compiled for `x86_64-pc-windows-gnu`, tests included, and not run there; the window (WebView2) was not run.
  The daemon's `/dashboard` and its documented shape are unchanged.
- The window renders what a live daemon moves, and not more. The store's sharing of unchanged parts held for
  the fixtures and not for a daemon: the daemon rebuilds `status.hibernation.idle_ms` from its clock at every
  read, so `status` was a new object at every poll and every screen that reads it (Models, Roles, Engines, the
  model page) rendered every second. The schema no longer reads the leaves that move at every poll and that no
  screen shows (that one, the daemon's `revision`, the board's power, clocks, temperature, use and energy
  counter, the host's CPU power). Replayed from a real daemon's documents at 70 models, per poll: Models 1,024
  components and 5.6 ms of script before, 20 and 1.4 ms after (the sidebar meter, which shows the host's
  memory). The model page reads that memory where it is drawn (the memory panel's bar and verdict): a poll
  draws 22 components there on both tabs (318 on the simple tab and 789 on the expert tab before) on an idle
  daemon, and a poll that moves the card's own memory in use still draws the page; an arriving estimate
  draws the sections that show its figures, not the page.
- A step of the model page's memory slider draws what shows the memory, not the page: 653 components on the
  simple tab and 1,563 on the expert tab before, 181 and 207 after (3.4 and 6.2 ms of script a step before,
  1.4 to 1.6 and 1.6 to 1.7 ms after). A key no longer asks for an estimate of its own: the memory panel
  follows the slider 150 ms after the last key, as it does after a drag, and **Apply and restart** and **Save**
  wait for it (during a drag's rest they were enabled on the figures of the memory before). "Memory to …", the way out of a card that is too small,
  goes with the first step and is searched for again when the memory has rested.
- `useSharedState` recomputes when its selector changes, not only when the store does, and the Energy page
  renders again at the end of its period and at midnight, where "Next", "Today" and the last date of a range
  change (nothing ticks it any more).
- The model page's option prices (`profile_costs`) read a model file's header once per version of the file
  (length and modification time) and price the options side by side on up to four threads, answered in the
  order they were asked: 84 ms median before, 27 ms after, on the page's own list of options.
- The model page parses the catalog's text once for a list of options (each option parsed it up to seven times),
  and the parse that reads an option back is the one its load goes on from: 17 options of a GGUF row at a
  70-model catalog, 41 ms before and 13 ms after; the preview of one edit, 11 ms before and 5 ms after, besides
  the model file's header. The text a save writes is the same, byte for byte.
- The start of the window waits for the product service's attach with pauses that start at 1 ms and double to
  20 ms (it looked every 20 ms): 21 ms before, 8 ms after, on the main thread.

## 0.1.0 (unreleased draft)

The first public version.

### What it does

- One OpenAI-compatible address (`http://127.0.0.1:8081/v1` by default) for every model, guarded by
  a bearer token kept in the operating system's keyring (`ib gateway token` prints it). Naming
  another model in a request switches the running engine.
- Seven engine adapters: llama.cpp, Strata, PolyStrata, NInfer, vLLM, FreeToken and Edge0 (its
  `edge0-infer serve` in front of edge0-strata, for the released Edge0 145B folder). Engines are
  downloaded from their publishers only on request, checked against a pinned SHA-256 and kept in
  the app's own folder.
- A setup that reads the graphics card and memory, recommends a model and an engine for this PC
  with the basis of the pick (measured, maintainer's recommendation or estimated), and installs and
  starts both with one button.
- A desktop app (Tauri) with Start, Models, Engines, Activity, Energy and Settings screens, a tray
  icon and "Start at login"; a daemon and command line `ib`; a terminal dashboard; a local control
  API on a private socket.
- Model downloads from Hugging Face with the licence shown before the download, GPU memory
  preflight, GPU leases, hibernation of an idle model and a context cache.
- Strata runs with its own choice of kernels per card and, for Swift 1.5 IQ3_S, with its draft layers
  (MTP), which the one-button setup fetches (about 5 GB, checked against the digests Strata pins) and
  builds. Measured on one RTX 5090 with 94 GiB of RAM: 201 to 245 tokens/s in long answers at
  temperature 0, against 106 to 131 before. The draft layers are optional: a setup that cannot fetch
  them leaves the model ready without them and says why, a start never fails for an incomplete
  folder, and a model set up earlier gets them through "Make it faster (load MTP · 4.9 GB)" on its
  card or page, which fetches only the draft layers and shows their progress.

### Build A (2026-11-15, frozen for the second Windows acceptance)

- Strata rows never launch with less than 2717 MiB of card reserve, on any card (a twelfth of a
  24 GB card, 2047 MiB, flickered the screen on a 32 GB card); Edge0 keeps 4096 MiB.
- Every Strata launch keeps the per-layer table on the SSD (`STRATA_PLE_AUTO_RAM=0`), as upstream's
  setup does on Windows and as the memory figures count it: an own Q2_0 file had locked 26.8 GiB
  more RAM than its card said.
- A 24 GB card with about 48 GiB leads with Swift 1.5 IQ2_XS, IQ3_XXS as "Better answers", IQ3_S in
  the warned list; these picks read "Estimated" until the maintainer states them
  (`[[candidate.curated]] label`). Strata summaries no longer carry RTX 5090 figures; a pick in the
  low-RAM mode says that part of the model is read from the SSD.
- Edge0 is offered from the vendor's measured budget (a 16 GB card with 20 GiB of RAM, plus a
  quarter of the RAM for Windows), never on top where nobody measured it, with the vendor's figures,
  the slow prompt there and the 98 GB download named.
- FreeToken is no longer offered on a Windows PC without an NVIDIA card (its Windows build needs one).
- Home shows the loaded llama.cpp or vLLM model's whole share of the card in the model's colour.
- Engines come in two tiers: core (llama.cpp, Strata, Edge0) and "Preview" (vLLM, FreeToken,
  PolyStrata, NInfer), tagged, none hidden.
- An archive deletes the Strata pack beside the model; the Hugging Face panel offers no "Add again"
  after a refusal of the file itself; a greyed wizard button always says why, at every width.
- A test writes the recommendation for 32 Windows PCs as one table, with its invariants as tests.
- A card that cannot start says why on the card, its page and Home, and offers its ways out ("Add
  with llama.cpp", the released model, "Choose another folder …", "Remove …"); an old Strata row of
  a file Strata does not run is judged by the add's own rule. A default that cannot start parks the
  fallback model in its place. The archive dialog lists every shard and the prepared folder.

### Platforms

- Windows 11 x64 (Windows 10 not tried) with an NVIDIA card: all six engines were installed, started and answered through
  the endpoint on one PC (RTX 5090, driver 621.14). The NSIS installer is per-user, English and
  German, and not code-signed: SmartScreen warns.
- AMD cards: llama.cpp with Vulkan, and its ROCm build, are offered and untested (no AMD hardware).
- Linux: the original platform, with a source install and a release package script. The changes
  made for Windows in this version have not been re-verified on Linux.

### Known issues

- The installer and the portable zip are not code-signed.
- No Linux package is published; build it with `scripts/package-linux.sh`.
- FreeToken starts only models whose kernels it ships prebuilt unless a CUDA Toolkit and the C++
  build tools are present.
