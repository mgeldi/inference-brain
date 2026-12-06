---
type: "Reference"
title: "Managed engine installers and engine facts"
openwiki_generated: true
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
sources:
  - id: openwiki-source-c475243e14726ece8fc26caa
    resource: repo://src/product/archive.rs
  - id: openwiki-source-7db9ca4a519ef6ea42f1ede9
    resource: repo://src/product/archive/cache.rs
  - id: openwiki-source-cfa297a704759fc3bcb915a3
    resource: repo://src/product/archive/job_log.rs
  - id: openwiki-source-6b1efc8a58653770f1040335
    resource: repo://src/product/archive/python_env.rs
  - id: openwiki-source-96b78e74683efb38c95f0759
    resource: repo://src/product/archive/relocate.rs
  - id: openwiki-source-6bd8dded01450168ae65ca25
    resource: repo://src/product/archive/source_build.rs
  - id: openwiki-source-abcfc10aa5d4a798e5033ea6
    resource: repo://src/product/archive/toolchain.rs
  - id: openwiki-source-64cf4a79b1a36e7dcb3cc831
    resource: repo://src/product/engine_facts.rs
  - id: openwiki-source-3ee6331f13df8d0a84f87406
    resource: repo://src/product/engine_facts/feed.rs
  - id: openwiki-source-a59cbf3782fdfebe1a36e217
    resource: repo://src/product/engine_facts/verification.rs
  - id: openwiki-source-837d79311c054c8f41c10769
    resource: repo://src/product/engine_recommendation/mod.rs
  - id: openwiki-source-a8f845e2fa6db990295e9137
    resource: repo://src/product/engine_version.rs
  - id: openwiki-source-e1a8c1238460a824f08c9f08
    resource: repo://src/product/recipes.rs
  - id: openwiki-source-c8eddea1233da8320b6f3456
    resource: repo://src/product/recipes/python_choice.rs
  - id: openwiki-source-5e4310fc223f7b8f01cac0e8
    resource: repo://src/product/recipes/python_lock.rs
  - id: openwiki-source-ee048adc826d398525b5c5cb
    resource: repo://src/product/service/runtime_actions.rs
  - id: openwiki-source-ead85b5cff84591cdc5d29ef
    resource: repo://src/product/types.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
---


# Managed engine installers and engine facts

The product layer (`src/product/`) is what the desktop shell and the command
line call to get an engine onto a PC and to say what is known about the engines
that are there. A **recipe** says how a runtime is obtained, the **archive
installer** carries its plan out into a staging folder, the **runtime actions**
of `ProductService` move the result into place and register it, and the **engine
facts**, the **version reader** and the **recommendation** state what the product
knows. None of it starts a model. What an installed engine can do is read from
its files and programs by `backends::builds` (see [backends](backends.md)).

## What a recipe is

`product::recipes` holds pinned, platform-scoped installation recipes. A recipe
existing means an engine can be installed, not that a backend and model
combination has been qualified on real hardware.

- `find` and `find_on(platform, architecture, backend, variant, facts)` answer
  the `InstallPlan` for one engine on one system. The architecture must be
  `x86_64`; every backend kind has a recipe on Linux and Windows, as a pinned
  download or, for Edge0 and NInfer on Linux, as a pinned source tree compiled
  on the PC (`linux_source`).
- An `InstallPlan` states the backend, the version, the platform, the
  architecture, the `InstallSource`, `validation_args` (an argv-only version or
  help check of the staged executable, never inference), the known download
  size and the requirements. A plan for an engine that comes in builds also
  carries the build the PC was judged to suit and the variant that names the
  install folder.
- **llama.cpp** comes in builds (processor, Vulkan, CUDA). `llama_build::choose`
  picks one from the facts of the PC: the hardware inventory and what
  `gpu_stack` and `ld_cache` find of its libraries. A GPU build whose libraries
  are missing still starts and runs on the processor, so the choice is made from
  facts and not fixed.
- **The Python engines** (FreeToken, vLLM) are installed from hash locks: every
  package of the closure at one version with the hashes of its files, generated
  by `scripts/generate-python-locks.py` from `python-locks/spec.toml` and
  embedded in the binary. The interpreter is chosen before anything is
  downloaded (`python_choice`), because a newer CPython finds no wheel and fails
  deep inside pip. On Windows the recipe installs portable CPython and native
  wheels (`windows_python`).
- **Strata** is installed from its feed's archives, with the choice between its
  two engine builds a pure function of the NVIDIA driver and the card's compute
  capability (`strata`, `strata_variant`). **PolyStrata**, the **NInfer** port
  for Windows and **Edge0** for Windows use pinned archives and CUDA packages
  (`polystrata_linux`, `windows_optional`, `edge0`). **Basalt** installs its
  release archive, the Python its server runs under and the CUDA 13 runtime
  libraries, behind a GPU and driver check of its own (`basalt`,
  `basalt_hardware`).
- Beside the plans sit `tested_version` (the pin of the recipe), `guided_route`
  (a setup the product cannot install, such as vLLM on Windows under WSL2),
  `support_matrix` and `support_for_hardware` (one `BackendSupport` row per
  kind: requirements, limitations, hardware compatibility, model formats,
  request telemetry, project URL) and `notes`, the plain English sentences the
  window words in its own languages.
- **Tuning recipes** are the other half of the name and share nothing with the
  install recipes: a public model, an engine build, the knob values measured on
  that pair and the provenance of the measurement (`tuning`).

## How an install runs

`archive::install_with` installs a plan into the job's staging folder. It
validates the plan first (an incomplete plan, a non-https URL, a malformed
digest or an unpinned package is refused before anything is fetched) and judges
the host, then installs by source.

| `InstallSource` | What the installer does |
| --- | --- |
| `Archive` | Downloads one archive, verifies it, unpacks it and checks the payload. |
| `Archives` | Downloads several pinned archives into one tree, judges the host first (`glibcxx`), then runs the plan's checks against the whole before anything is published. |
| `SourceBuild` | Judges the PC's toolchain, fetches and unpacks the pinned parts into a build folder of the staging, compiles them with the PC's own tools and publishes only the plan's outputs. |
| `PythonEnvironment` | Creates a venv, writes the lock into it, installs with `pip install --require-hashes --no-deps --only-binary=:all:`, imports the engine and makes the console scripts relocatable. |

- **The download cache outlives the job.** An archive is downloaded into
  `<data root>/downloads/<digest>.download` and compared with its pinned SHA-256
  there before a single byte is extracted. A cancelled or failed install keeps
  its bytes, and the next install of the same file continues them
  (`product::fetch`: `Range` resume, an idle deadline, an exclusive lock on the
  partial file, a bounded size, cancellation at every chunk).
- **Extraction treats the archive as hostile.** Entries and unpacked bytes are
  limited, a name that is absolute, climbs out or carries a Windows drive
  component is refused, and no entry is written through a link that leaves the
  payload.
- **A source build uses what the PC has.** `toolchain::resolve` looks for CMake,
  Ninja, a C++ compiler, the CUDA Toolkit and the development libraries the plan
  names, and fetches nothing when one is missing or too old. Every step is one
  run of the PC's `cmake` as an owned child with its own deadline; a cancel or a
  deadline ends the compile jobs `ninja` started as well.
- **Every step is logged for a person.** The job's log (`logs/jobs/<job
  name>.log` below the data folder) keeps what the tools wrote, and the fault
  classifier reads its end back into the cause the error carries.
- **The runtime actions move the result into place.** `ProductService` adopts an
  existing installation, installs a verified one, rolls back to the previous
  revision and removes a registration. An install goes under the plan's own id
  or, when the client names a registered build, under that registration's id, so
  the models of that registration keep running on it. A reinstall of the tested
  version stages the build like every install and then swaps the registered
  folder.

## What the product records about an engine

- **The registration.** A `RuntimeRegistration` records the id, the backend, the
  label, the version, the program, the runtime directory, the ownership
  (managed, adopted or configured), the source, the integrity and the previous
  revisions. A runtime the catalog configures itself as a `[backends.*]` block
  is counted as an installed engine and is never changed or deleted by the
  product.
- **The version.** `engine_version::detect` is the one place that reads which
  version an engine on the PC is, files first and a program second. The files
  are the ones the adapter's `ProgramSpec` names: a build record, the build
  number llama.cpp's CMake writes, a package's `dist-info/METADATA`, a CMake
  `project(VERSION)`, the commit of a git checkout read from the files of
  `.git`. A program is started only when the adapter declares a way and the
  caller allows it; the Engines screen passes `Run::Never`, and NInfer and vLLM
  are never started for their version.
- **The facts the Engines screen reads.** `engine_facts` builds the document
  beyond the product snapshot: how far each registered build is known
  (`tested`, `untested`, `unverified`), the version this release has tried,
  whether the registered program is still an executable file, offers of newer
  versions, and the steps of a guided setup that can be seen from here.
  Verification is the daemon's own build reading, read now from the files with
  no program started and tied to the versions this release has tried. A facts
  read touches no network: an offer needs the document one background check of
  llama.cpp's releases wrote under the data root. The wire contract is pinned by
  a test that writes `desktop/ui/src/api/wire/engines.json`.
- **The recommendation.** `engine_recommendation::rank::recommend` is a pure
  function over three kinds of fact: the machine (its cards, their maker and
  memory, the system memory), what each engine declares and supports
  (`BackendKind::capabilities().profile` and the support rows), and measured
  throughput where there is any (the `[throughput]` of tuning recipes marked
  `measured`). The declared order comes first; a measurement reorders only the
  engines it compared. No engine is named in the rule, and nothing here starts a
  process, a download or a model.

## Failure behavior and seams

- A system the recipes do not cover is a typed refusal: `RecipeError::NoInstaller`
  for an engine without a recipe on the platform, `RecipeError::Architecture`
  for another architecture.
- A plan that builds from source is run only when it is the plan the recipe
  makes for this PC now (`require_recipe_source`), because no judgement of a
  step's arguments can say what a `cmake` will do with them.
- A new engine's recipe is a module beside the others and one arm in `find_on`.
  Python pins are regenerated by the script, and a sentence the window must word
  is added to `notes` and to `desktop/ui/src/screens/engines/words.ts`, which a
  test pins.
- The tests are synthetic: `recipes_tests`, `build_plan_tests`,
  `linux_build_policy_tests`, the archive's `install_tests`,
  `source_build_tests` and `toolchain_tests`, the wire tests of the facts and of
  the ranking. The live check that starts the registered program the way the
  adapter does, with no model and no card visible, is a separate live test.

Next: [backends](backends.md), [extension recipes](../development/extension-recipes.md).
