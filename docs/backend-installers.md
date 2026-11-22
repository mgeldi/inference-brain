# Backend installation recipes

This document describes the recipes currently shipped in the desktop product.
Recipe availability means that setup can stage and validate the runtime; it
does not qualify a model, GPU driver, throughput or inference result. Model
weights are never downloaded as part of these recipes.

## Verified binary recipes

The llama.cpp recipe is pinned to release `b12359` (the build of the stable release
v1.0.0, published 2026-11-13; the release before was `b11960`, v0.8.0). Each artifact is downloaded
over HTTPS, checked against the upstream SHA-256 value, extracted into an
isolated version directory, then checked with `llama-server --version` before
the runtime registration is published.

An install of the version a runtime is registered with ("Reinstall tested
version") replaces that version directory: the build is staged and checked like
any install, the registered directory is moved aside, the staged one takes its
place, and the old one is removed. It is refused while a model runs on the
runtime, and also when the background service does not answer in time (it may
run one); only a service that is not running runs nothing. An app that ends
between the two moves leaves the registered directory missing and the old build
beside it as `.<version>.replaced-<job>`: the next install of that version puts
it back first, and removes such leftovers of swaps that finished. The directory
of a previous revision is never installed over, because a rollback returns to
it.

| System | Variant | Artifact | SHA-256 | Download |
| --- | --- | --- | --- | ---: |
| Linux x86-64 | CPU | `llama-b12359-bin-ubuntu-x64.tar.gz` | `0bc1f091e8916102b6d8f2cf944233a620e90a0f856c72d0ce41150c65c2e72e` | 22.2 MB |
| Linux x86-64 | Vulkan | `llama-b12359-bin-ubuntu-vulkan-x64.tar.gz` | `19b60f00395a3f4954e46a5037695bc1d843404fc9d3124f82a612ecd8fbe9f0` | 34.5 MB |
| Linux x86-64 | CUDA 12.8 (`cuda-12.8`) | `llama-b12359-bin-ubuntu-cuda-12.8-x64.tar.gz` | `50c937bec5bbd9f74c99138034f7403283ee21f1943f2429d7b1e4c079eafc11` | 190.0 MB |
| Linux x86-64 | CUDA 13.5 (`cuda-13.5`) | `llama-b12359-bin-ubuntu-cuda-13.5-x64.tar.gz` | `9440f417615bed0e191acef03bff0249117d2be74335358265a6d28475a9baf0` | 170.2 MB |
| Linux x86-64 | ROCm 10.0 (`rocm-10.0`, named only) | `llama-b12359-bin-ubuntu-rocm-10.0-x64.tar.gz` | `2d934c367e613ec67a5f78dffa450ee30bc3a6024f559b70c207896ee4bc9108` | 258.3 MB |
| Windows x86-64 | CPU | `llama-b12359-bin-win-cpu-x64.zip` | `837c1655e87df3b66989f4be33a792a1399c785bf259038dc75c900096683e69` | 23.9 MB |
| Windows x86-64 | Vulkan | `llama-b12359-bin-win-vulkan-x64.zip` | `e8d18c6e4210cca87e7307c2ea78363ac8d158e4e1397358ec96ab70b53a0d5e` | 36.3 MB |
| Windows x86-64 | CUDA 13.5 (`cuda-13.5`) | `llama-b12359-bin-win-cuda-13.5-x64.zip` | `1de9ca1ff408d6e348ea0007c6880ad2393311a02e7799bcde26dc16daef03dd` | 171.2 MB |
| Windows x86-64 | ROCm 10.0 (`rocm-10.0`, opt-in; offered, untested, no AMD hardware) | `llama-b12359-bin-win-rocm-10.0-x64.zip` | `d5021cebbd3bd50a7cab3b9f121a887e45df76c360ecfa927940aac3bb64a982` | 267.2 MB |
| Windows x86-64 | CUDA 13.5 runtime DLLs | `cudart-llama-bin-win-cuda-13.5-x64.zip` | `c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba` | 406.6 MB |

Every row was checked on 2026-11-15 against the digest the release API states, and the Windows
files and the Linux CPU and CUDA 13.5 files also against a download (hashed and listed): the
required files (`llama-server-impl.dll`, `ggml-cuda.dll`, `cudart64_13.dll`, `cublas64_13.dll`,
`cublasLt64_13.dll`, `ggml-hip.dll`; `libllama-server-impl.so` below one `llama-b12359/` folder on
Linux) are where the recipes expect them, `llama-server --version` of the Windows CPU and CUDA builds prints
`version: 1.0.0-dev (build 12359, commit b1b770d90)`, and the Linux CUDA 13.5 build needs glibc 2.38,
as `b11960`'s did. The Windows ROCm build has never been run, because there is no AMD hardware here.

The CUDA 13 build was `cuda-13.4` up to `b11960` and is `cuda-13.5` from `b12359` on. The folder of
an install made then (`b11960-cuda-13.4`) still reads as the CUDA 13 build (`Variant::from_key`), so
such an install keeps its reading on the Engines screen, its rows keep starting on it, and "Update"
installs `b12359` beside it, in a folder of its own.

The digests are the ones the GitHub release API states for each asset, and the sizes are the
byte counts it states, shown the way the window shows them: binary units labelled MB (1 MB is
1,048,576 bytes). The pins in `src/product/recipes.rs` hold the byte counts.
The release has no other
Linux x86-64 asset that runs llama.cpp without more files: the OpenVINO and SYCL builds are for
Intel hardware, and the two `cudart-llama-b12359-bin-ubuntu-cuda-*` archives (566.8 MB for CUDA 12.8,
423.5 MB for CUDA 13.5, in the same units) hold only the CUDA runtime libraries the CUDA builds need. The installer
extracts one archive on Linux, so the Linux CUDA builds are installed only on a PC that has those libraries
already (see [Which build is installed](#which-build-is-installed)).

The upstream Linux archive has a versioned top-level folder and internal
relative shared-library symlinks. Setup removes the single folder prefix and
keeps a relative symlink only when its target stays inside the runtime
([symbolic links](#symbolic-links-in-an-archive)). The Windows archive is flat and contains
the server executable and DLLs together. The Windows CUDA recipe checks both archives and extracts
the CUDA runtime DLLs beside `llama-server.exe` in the same version directory. An update offer needs
both SHA-256 pins from the new release. These layouts were inspected from the
release assets; setup never executes an archive before checksum verification.
See the [upstream llama.cpp release](https://github.com/ggml-org/llama.cpp/releases/tag/b12359).

These recipes do not install drivers, system libraries or alter system-wide files.

## Which build is installed

The setup installs the llama.cpp build that suits the PC, and says which build and why on the
engine card of the wizard and in the install decision of the Engines screen, with the real size of
the file. A caller of `FindInstallPlan` that names a build (`cpu`, `vulkan`, `cuda-12.8`,
`cuda-13.5`, `rocm-10.0`; Windows has `cpu`, `vulkan`, `cuda-13.5` and the opt-in `rocm-10.0`; the
former `cuda-13.4` names the CUDA 13 build) gets that build as named, with the reason
`requested`. With none named the choice is `recipes::llama_build::choose`, a pure function of the
hardware inventory (the cards, their memory and their driver: the rows of `nvidia-smi`, and on
Linux the AMD and Intel cards of `sysfs` behind them, on Windows the AMD cards of the display
adapters the registry lists) and of what the
libraries of the PC offer (`recipes::gpu_stack`):

| The PC (Linux) | Build | Reason code |
| --- | --- | --- |
| no graphics card | CPU | `no_card` |
| NVIDIA card (Turing, compute capability 7.5, or newer), driver 580 or newer, CUDA 13 libraries installed in version 13.5 or newer (the version the build links against) | CUDA 13.5 | `nvidia_cuda` |
| NVIDIA card, driver 525 or newer, CUDA 12 libraries installed in version 12.8 or newer (the version the build links against; CUDA 13 not usable) | CUDA 12.8 | `nvidia_cuda` |
| NVIDIA card, no CUDA libraries; Vulkan loader and an NVIDIA driver for it | Vulkan | `nvidia_no_cuda` |
| NVIDIA card, the CUDA runtimes installed but older than 12.8 (CUDA 12) or 13.5 (CUDA 13), or stating no version; Vulkan there | Vulkan | `nvidia_old_cuda` |
| NVIDIA card, a CUDA runtime installed but the driver is older than its build needs; Vulkan there | Vulkan | `nvidia_old_driver` |
| NVIDIA card before Turing and only the CUDA 13 libraries; Vulkan there | Vulkan | `nvidia_old_card` |
| NVIDIA card with a CUDA runtime installed whose driver version `nvidia-smi` does not state | Vulkan | `nvidia_driver_unknown` |
| AMD or Intel card of the Linux inventory; Vulkan loader and a driver for the maker | Vulkan | `card_vulkan` |
| AMD card of the Windows inventory (no NVIDIA card); Vulkan loader and driver there | Vulkan | `amd_vulkan`: offered, untested (no AMD hardware) |
| AMD processor graphics alone, with 4 GiB or more of their own memory (listed as the card, `product::processor_graphics`); Vulkan loader and driver there | Vulkan | `amd_vulkan`: offered, untested (no AMD hardware) |
| a card, no Vulkan loader | CPU | `no_vulkan_library` |
| a card, the loader but no Vulkan driver for the card's maker | CPU | `no_vulkan_driver` |

On Windows, a compatible NVIDIA card (Turing or newer) and a driver from branch R620 or newer
select the managed CUDA 13.5 build. Its companion DLLs come from the release. R620 is the branch
NVIDIA names for CUDA 13.5 ("CUDA Toolkit and Corresponding Driver Branch"). The 580 of minor-version
compatibility is not enough here: the build carries PTX, not machine code, for Turing (7.5), the
A100 (8.0) and Hopper (9.0), and PTX of 13.5 is compiled by a driver of its branch or newer. Other
graphics cards and NVIDIA cards with older or unknown drivers use Vulkan when the loader is
available; for a driver below 620 the plan says so and names the driver update
(`nvidia_old_driver`). A CUDA 13.4 build of `b11960` installed before keeps running on such a
driver: nothing replaces it unasked, and its "Update" is the Vulkan build of `b12359`, which the plan
dialog names before anything is installed.
A PC without a usable graphics build gets the CPU build. With several NVIDIA cards the oldest
driver counts.

How the facts are found, on Linux and without starting a program:

- **A library is there** when the lookup of the exact name the build asks the dynamic linker for
  ends at a file, **a 64-bit ELF file** (a `lib32` directory is on the linker's list on many
  systems, and a 32-bit library of the same name is none this build can load), the way the linker
  looks it up: a file of `LD_LIBRARY_PATH`, then the file the linker's binary cache
  (`/etc/ld.so.cache`) resolves the name to, then a system library directory: `libvulkan.so.1` for
  Vulkan; `libcudart.so.<N>` together with `libcublas.so.<N>` for CUDA `<N>` (12 or 13), and for a
  CUDA runtime the versions the libraries state (the names their links end at) are at least the
  ones the build links against. `/etc/ld.so.conf` is read by `ldconfig`, which builds the cache,
  not by the linker: a directory the conf lists that has not yet reached the cache is not
  searched, and the conf's directories stand in for the cache only when the cache is not there to
  read. The cache is read in place and only in the format glibc 2.32 and later write (`glibc-ld.so.cache1.1`);
  the "compat" file `ldconfig` wrote before that (Debian 11, Ubuntu 20.04, RHEL 8) is refused, and the PC
  is then judged by the conf's directories. An entry counts only when its flags are those of a library
  of this target's ABI, as the linker takes it (a `libx32` or 32-bit entry of the same name does not).
  The CUDA builds link these two libraries from the system
  (`readelf -d libggml-cuda.so`) and the archive does not carry them. A CUDA build on a PC
  without them still **starts** and passes `--version`: `llama-server` loads its backend library
  (`libggml-cuda.so`) when it starts, and a library that does not load is skipped without a word in
  a release build, so the build **runs on the processor only**. That is why the libraries are
  checked before the build is chosen, and why the install asks the build afterwards (see
  [After the install](#after-the-install)).
- **Vulkan has a driver for a maker** when a driver manifest in a place the Vulkan loader reads —
  the files `VK_ADD_DRIVER_FILES` names, the `vulkan/icd.d` of the person's config directory
  (`XDG_CONFIG_HOME`) and of the directories `XDG_CONFIG_DIRS` names, `/etc/vulkan/icd.d`,
  `/usr/local/etc/vulkan/icd.d`, the `vulkan/icd.d` of the person's data directory and of the
  directories `XDG_DATA_DIRS` names (`VK_DRIVER_FILES` or `VK_ICD_FILENAMES` replace those places,
  as they do for the loader) — parses, names a library and is named for the maker:
  `nvidia_icd.json`, `radeon_icd.json` or `amd_*`, `intel_icd.json`.
- **The driver version and the card** are the ones `nvidia-smi` reports (the driver version and the
  compute capability). The driver floors are those of the toolkits' minor-version compatibility:
  525 for CUDA 12, 580 for CUDA 13 (on Windows the branch of the toolkit, see above). The CUDA 13.5
  archive carries machine code for 8.6, 8.9, 12.0 and 12.1 and PTX for 7.5, 8.0 and 9.0 (upstream's
  default architecture list), and nothing for a card before Turing, so such a card gets CUDA 12.8
  where its libraries are there, else Vulkan (`nvidia_old_card`). A card that states no capability is not
  judged by one.

A PC with a graphics card but without what its build needs is **not refused**: the plan is the CPU
build, and the card says why ("CPU for now. The graphics card needs the Vulkan library, which is not
installed. ...") and what to install. A setup that stopped there would leave a person with no engine
at all, and the CPU build is a working engine; what the CPU build is not is silent about the card,
which is what the earlier fixed default of the CPU build was. Once the library is installed, the
Engines screen and the wizard offer the build that uses the card
([Switching builds](#switching-builds)).

Known limits of the choice: on Linux the hardware inventory lists the AMD and Intel cards of
`sysfs` behind `nvidia-smi`'s rows, so such a PC is read as the card it has; on Windows the
inventory lists the cards `nvidia-smi` reports and the AMD cards among the display adapters of the
registry (`platform::windows::display`), so an Intel card is not seen there and such a PC is read
as having no card. A graphics unit built into the processor is left out of the inventory on all of
them (the AMD driver's `gpu_metrics` header says it on Linux, Intel's integrated graphics sits at
one fixed PCI address, and on Windows an AMD adapter whose name ends in "Graphics" or whose
dedicated memory is below 4 GiB is the processor's), because no model runs on it. A system that keeps its libraries
outside the places listed (NixOS, a container with its own prefix) is read as not having them.

ROCm is never chosen. Its build needs the ROCm 7 runtime (`libamdhip64.so.7`, `libhipblas.so.3`,
`librocblas.so.5`) and an AMD card ROCm supports, which no inventory of this product states: the
files of a Linux host name a card, its memory and its driver, never what ROCm supports, while
Vulkan runs on the AMD cards Mesa or AMD's driver support. It is pinned so that it can be named.

On Windows the ROCm build is pinned the same way and is an opt-in the person must press: offered, untested (no AMD
hardware). Its ZIP holds `ggml-hip.dll`, `amdhip64_7.dll`, `amd_comgr.dll` and `rocm_kpack.dll`
beside the llama.cpp files, and not rocBLAS or hipBLASLt, which the release workflow leaves to be
found on the `PATH`; which AMD package supplies them, and which driver version it needs, has not
been checked.

## After the install

A GPU build of llama.cpp that cannot load its backend runs on the processor and says nothing, so the
install asks the build once, right after it is staged and before it is published: `llama-server
--list-devices`, through the builds' probe host (an owned child started without a shell, a 15 second
deadline, its output capped, killed with its group at the deadline; `product::device_check`). The
devices it lists (`CUDA0`, `Vulkan0`) are kept in the build's folder as `.device-check.json`
(written atomically, readable by this user only). It is never run while a model serves, because it
makes a CUDA context and takes video memory for a moment: the desktop core answers the question
from its newest dashboard, and a service nobody told assumes a model serves. A program that does not
know the option, fails, does not finish or prints no listing leaves no file, and the build reads as
unchecked. **The install succeeds whatever the check found**; the finding is for the person:

- the engine's facts (`compute` of the Engines facts, `engine_facts::compute`) say where a llama.cpp
  build the product installed runs: `gpu`, or `processor` with the reason (`cpu_build`,
  `missing_cuda_libraries` for CUDA libraries that are not on the PC, `old_cuda_libraries` for ones
  that are there but do not reach the version the build links against, `missing_vulkan_loader`,
  `missing_vulkan_driver`, `backend_not_loaded`, `rocm_not_loaded` for the Windows ROCm build) and, when this PC can run a build that uses the card now, the build to switch to;
- a folder with no GPU backend library in it (`libggml-cuda.so`, `libggml-vulkan.so`,
  `libggml-hip.so`, the `ggml-*.dll` of Windows) is the processor build, which needs no check to say
  so; a GPU build nobody asked says nothing;
- the Engines row says "Runs on the processor here" with the reason, and the wizard's card of the
  installed engine says the same. An adopted build is the owner's: it is not asked.

The check is a hint about this PC at the time of the install. It is not repeated: a library installed
later does not change what it says, but the switch below is offered from what the PC offers **now**.

## Switching builds

The folder of an install carries the build: `runtimes/llama-cpp/b12359` for the processor build (the
folder every install had before builds had folders, so an installed one keeps working) and
`b12359-vulkan`, `b12359-cuda-12.8`, `b12359-cuda-13.5` for the others (`InstallPlan::folder`, from
the plan's `variant`). Two builds of one release therefore sit beside each other, and installing the
build the PC offers over one that runs on the processor is an ordinary install of the same engine:
the registration moves to the new folder and the old one stays as the revision a roll back returns
to, until the person removes the engine. The version stays the one that was tried (`b12359`), so the
build is still "tested".

When the installed build runs on the processor and the PC could use its card, the Engines row and
the wizard offer "Switch to the CUDA build" (or Vulkan). A working Windows Vulkan build also offers
the switch when the PC qualifies for CUDA 13.5, including older installations without a saved
device check. The plan dialog names that build
and its size, and says that the current build is kept. Installing the build the runtime runs
again replaces its folder. An install of a build the registration kept for a roll back (the same
folder, program, version and digests) downloads nothing: the kept revision becomes the current one
again and the current one is kept, as a roll back does. This is what the engine's "Update" to the
pinned version does after a roll back from it. After a roll back from the CUDA build the offer reads
"Roll back to the CUDA build" when the build the PC offers is the newest revision the registration
kept (`compute.switch.kept`, the ordinary roll back); for an older kept revision there is no switch
offer.

On Windows with an AMD card the Engines card shows a second, separate button, "Switch to the ROCm
build" (`compute.optional`, from `recipes::opt_in`), with the hint "Offered, untested (no AMD
hardware)". It is never taken for the person: the offer exists only when the build chosen for the PC is the Vulkan one for AMD cards (`amd_vulkan`), so never on a PC with an NVIDIA card; nothing
installs ROCm until the button is pressed, and the offer is one build however many AMD cards the PC
has. It is absent when the ROCm build is the installed one, and on every PC whose chosen build is another one (no AMD card in
the Windows inventory, an NVIDIA card, no Vulkan loader).

## Downloads

A package is fetched by the downloader that the Hugging Face client shares (`product::fetch`), so a
runtime of several hundred megabytes does not depend on one unbroken connection:

- **Resume.** A connection that drops, or that stays silent, ends one round of the transfer; the
  next round asks for the rest with `Range: bytes=N-`. A server that answers a `Range` with the
  whole file, or with a `416`, starts the file over. A round that moved the file forward past the
  furthest byte it had reached does not count against the transfer; four rounds in a row that moved
  nothing end it with an error, and a job takes at most 256 rounds. Between two rounds the transfer
  waits 2 seconds after a round that moved and doubles the wait after every round that moved
  nothing; a cancel ends the wait.
- **One version.** The resume asks for the rest of the version the part holds: `If-Range` carries
  the strong `ETag` (else the `Last-Modified`) that the first answer named. A server whose file
  changed answers with the whole new file and the download starts over; a `206` that names another
  version is dropped the same way. A server that names no version cannot be resumed safely, so its
  file is fetched again from its first byte. The version and the size are kept in `<file>.meta`
  beside the part, so a part a call left behind is continued only when the server still has that
  version; a part without such a record starts over. Two versions of a file are never spliced.
- **Idle timeout, no total one.** The longest a server may stay silent is 60 seconds (20 seconds to
  connect). There is no limit on how long the whole download takes: a slow line that keeps
  delivering bytes finishes, and one that stops delivering them is given up on.
- **One writer.** The part is held under an exclusive lock for as long as the transfer runs, so a
  second download of the same file — in the same job, or in another install of the same file that
  starts while one runs — is refused instead of interleaving its bytes with the first. The lock is
  released when the transfer ends, before the checksum is taken, and two jobs never write one part.
- **Bounded size.** A package larger than 2 GiB is refused, whether the server announces its size
  or only streams it.
- **Cancel.** A cancel is looked for before every chunk (128 KiB), before every round and during the
  pause between two rounds. While the server is silent it takes effect when the idle timeout runs
  out. The lock goes with the transfer.
- **Why it gave up.** A download that cannot be made says why, in the words of the install error
  (`read runtime download: cannot reach the server: ...`): the host name could not be resolved, the
  connection was refused, the connection timed out, or the TLS handshake failed. A failed handshake
  is not tried again (the same certificate fails the same way); the other causes are tried for four
  rounds first. A transfer that began and stopped says that the server stopped sending data or that
  the connection ended early. None of these words says what became of the bytes.
- **Checked as a whole, and kept between jobs.** Resumed bytes are never trusted: the SHA-256 of the
  whole file is compared with the pin before a single byte is extracted, and the comparison happens
  in the **download cache**. An archive is downloaded to `downloads/<pinned SHA-256>.download` under
  the product's data root, with the version record of it beside it as above, and only the file whose
  digest matched moves into the job's staging folder for extraction. The cache outlives the job, so a
  cancel at 50 % and a line that drops cost the missing half and not the whole download: a cancelled
  install, and a transfer that stopped, keep their bytes, and the next install of the same file asks
  for the rest of them. What is deleted, and when: a verified file is moved out of the cache by the
  install that uses it, so a completed install leaves no entry; the complete file of a digest that
  did not match is deleted, because nothing continues from bytes that are wrong; and entries no
  install has touched for 7 days are removed when the next install starts. The name of an entry is
  the digest the plan pins, so two plans of one file share one entry, a plan of a different file
  never continues from it, and the cache never holds more than one partial of a file.
  The plan dialog for large downloads states that a cancelled or
  interrupted download continues where it stopped on the next try, and so does the toast of a
  cancelled install. The toast of a cancelled [build from source](#engines-built-from-source-on-linux)
  says instead that nothing was kept and that a new try downloads the source again and builds from the
  start (the window picks it by the plan's `source_build` kind).

## Several archives in one runtime

A plan can name several release archives that end in one tree (`InstallSource::Archives`; the
single-archive plan, `kind: "archive"`, reads and installs as it always did). The first user is
Strata, whose release is a Control bundle with its own Python and a per-GPU engine package that
unpacks into the bundle's `engine/` folder. Each part has its own `url`, `sha256`, `format`,
`strip_components` (default 0), `dest` (the folder of the runtime it is unpacked into, default the
runtime root), `include` (when not empty, only entries at or below one of these paths, as named
after the strip, are unpacked) and optionally `bytes` (the size the release states: a download
that goes past it is refused). A plan holds at most eight parts, none of them a raw executable.

- **In turn, under one payload.** The parts are staged below one `payload` folder of the job's
  staging directory, strictly one after the other: download into the part's entry of the
  [download cache](#downloads) (resumable, and the entry outlives the job), SHA-256 of the whole
  file against the part's own pin there, the verified file moved into the staging directory, unpack,
  delete that copy, next part. A part is unpacked only after its own digest matched; a part that was
  cancelled keeps its bytes in the cache, and the next install of the plan continues them. The transfer's
  progress (bytes and fraction) restarts at 0 for each archive, and the messages of the other steps
  ("Checking release checksum 1 of 2", "Extracting verified runtime 2 of 2") say which archive it is.
- **Nothing is published unless everything verified.** The runtime is moved to
  `runtimes/<id>/<version>` and registered `Managed` (`runtime_dir` = that folder, `source` and
  `integrity` listing every URL and `sha256:` digest, in order) only after all parts are in, the
  links of the finished tree are checked, the program and `required_files` exist and every check
  passed. A bad digest on the second archive, a failed check or a cancel between the archives
  removes the staging directory and registers nothing (the entry of the archive a cancel stopped
  keeps its bytes in the download cache, for the next install). A staging directory whose app was quit
  before it could remove it (the job's process has ended) is removed the next time the product
  opens or installs (`storage::sweep_abandoned_stages`); a runtime installed before stays as it was
  and a [rollback](#update-rollback-and-removal) still restores the previous revision. An error of
  one archive names it ("archive 2 of 2 (name.tar.gz): SHA-256 mismatch ...").
- **One set of hostile-archive rules.** Every part is held to the rules of a single archive: a
  name that is absolute, climbs out (`..`) or has a Windows drive is refused, members are private
  to their owner (an owner-execute bit is kept, group and other bits, setuid and setgid are not),
  entries and unpacked bytes are limited (the unpacked bytes of all parts count against one 12 GiB
  limit) and a member never replaces a file or link that is already there, so a later part cannot
  overwrite an earlier part's file.
- **Checks.** The plan lists the checks to run against the staged tree, in order, at least one,
  each one program of the tree (a path relative to the runtime root) with its arguments and a
  label for the error ("check \"the engine\" failed: ..."). A check is a version or help check or
  an import line, never inference and never a model; each may run for 60 seconds. For Strata the
  checks are the import line with the bundled interpreter, `python/bin/python3 -I -c "import
  numpy, jinja2, regex, yaml, psutil, requests, PIL"`, and the engine's `engine/strata
  --version`. Two traps of the real release layout (v0.2.9, unchanged in v0.2.11 and v0.2.13) shaped that
  choice: `python/bin/python3` is a small `sh` stub that `exec`s `python3.12` beside it (so it is run as the program, and the
  registration keeps its path), and `import strata_cli` fails under `-I` because that package sits
  beside `strata.py`, not in `site-packages`, so the Strata layer is proved by running
  `bin/strata --version` instead of by an import.

### Symbolic links in an archive

A tar archive's symbolic link is kept on Unix **exactly when its target, followed from the link's
own place, stays inside the runtime**. The Control bundle holds about a thousand relative links,
three hundred of them `../x/name` terminfo entries, and all of them are fine. Refused, with the
install: an absolute target, a target that climbs out of the runtime (`..` at the root), a link
that gets out through another link, a loop, a hard link (always refused, whatever it names), and
any other special file.

"Followed" is what the system does when it opens a path, not a text fold of `..`: after `a/b -> ..`
the target `a/b/../..` looks like the root as text and leaves the runtime in fact. So the walk
replaces every link it meets by its target before it goes on, and three checks use it. Before an
entry is written, the folder it goes into must resolve inside the runtime, so a link an earlier
entry (or part) made can never redirect a later file or folder out of it. Before a link is made,
its target must resolve inside. After the last part (after the archive, for a plan of one) the links of the whole tree are checked again,
because a later entry can change where an earlier link leads. A file or link whose name is taken
(by a link included) is never written over: the symbolic link `lib/alias` made first and a file
`lib/alias` later is refused and the link's target keeps its bytes.

The walk **fails closed**. Only "there is nothing at this name" (or a file in the way of the
folders below it) means no link; any other answer of the file system (permission denied, an
input/output error, a name too long, a link that cannot be read) refuses the entry, with the
entry and the path it could not examine named ("runtime archive entry d/e/f could not be checked
against symbolic links (...)"). The path being followed is also bounded, at 3072 bytes including
the staging path, far below the system's 4096-byte limit and far above the Strata bundles (a few
hundred bytes below a payload path of about a hundred): an entry or a link that would reach
further, written or followed, is refused ("a path too long to be checked"), so a hostile archive
cannot reach a place the check is unable to look at.

**Windows** keeps refusing every symbolic link of a tar archive ("symbolic links in runtime TAR
archives are not supported on Windows"), and a ZIP archive's links are refused everywhere.

### What the host must provide

A plan can state what the host has to have, judged before a single byte is downloaded.
`glibcxx` is the only kind of `system_requirements` so far (a plan that [builds from
source](#engines-built-from-source-on-linux) states its `needs` instead: CMake, Ninja, a C++ compiler, a
CUDA Toolkit and, for NInfer, `pkg-config` libraries, all of which the PC must already have): the engine of a prebuilt Linux release is linked against the
C++ runtime of the compiler that built it and fails to start when the system's `libstdc++.so.6`
is older. Strata's engine needs symbol version `GLIBCXX_3.4.30` (GCC 12 or newer). The install
reads the versions the library defines from its ELF file (`.gnu.version_d`), **without running
anything**, in `LD_LIBRARY_PATH` (a Linux variable, always split at `:`) and then the usual folders of the distributions (`/usr/lib64`,
`/lib64`, the multiarch folder, `/usr/lib`, `/lib`, `/usr/local/lib64`, `/usr/local/lib`); the
install goes on when any library found is new enough. Otherwise it stops with plain words ("This
system's libstdc++ is too old for the engine: ... defines GLIBCXX_3.4.29 at most and the engine
needs GLIBCXX_3.4.30. Update the system's C++ runtime library ..."), and likewise when none is
found. The check is made on Linux only and skipped on any other host; the reader itself is portable code, tested on every target. The engine's own `--version` check after
unpacking is the backstop for a library the search did not find or the loader would not choose.

## Pinned Python recipes

On Linux x86-64 the setup app creates an isolated Python environment for FreeToken (`freetoken==0.1.3`,
with its `[accel]` extra) and for vLLM (`vllm==0.29.0`). An environment is installed from a **hash
lock**, not from the name of the package: every package of the closure (113 for FreeToken, 224 for
vLLM) at one version, with the SHA-256 of its files. Nothing the package index might offer instead is
taken, and a package that is not in the lock is not installed.

### Where the pins and the locks come from

| File | What it is |
| --- | --- |
| `python-locks/spec.toml` | The Linux engine pins, extras, CPython ranges and platforms. |
| `python-locks/<engine>/<platform>/pyproject.toml` | The requirement as a uv project locked for that platform only. Generated. |
| `python-locks/<engine>/<platform>/uv.lock` | uv's lockfile: the closure with the hashes of the files of each package (its wheels and its source release). Generated. |
| `python-locks/<engine>/<platform>/requirements.txt` | The same closure as `name==version ; marker` lines with `--hash=sha256:` lines (`uv export`). The installer feeds this to pip. Generated. |
| `src/product/recipes/python_lock_data.rs` | The requirements embedded in the binary, with the pin and the CPython range. Generated. |

`scripts/generate-python-locks.py` writes the generated files (it needs `uv` and the network), and
`scripts/generate-python-locks.py --check`, a step of the gate, reads them without the network and fails
when a file differs from the spec, a requirement has no hash or is not pinned with `==`, the engine is
not at the spec's version, `uv.lock` and `requirements.txt` hold different packages, the hashes of a
package in `requirements.txt` are not exactly the hashes of its files in `uv.lock` (so an edited digest
in the file the binary embeds fails), or a locked package has no wheel (the installer never builds from
source). With `uv` installed it also compares every requirement, marker and hashes, with `uv export
--frozen --offline` of the `uv.lock` beside it (a marker decides which of two pins of a package a
Python takes); without `uv` it says so in a note and compares the rest. `--check --online` also asks
uv whether `uv.lock` still holds. The hashes of a package are those of every file `uv.lock` has for it
(its wheels and its source release), which for a few packages includes wheels for musl systems that
no Linux x86-64 PC with glibc takes: harmless, since pip takes the file that fits and checks it. To move an engine: edit its version in `spec.toml`, run the script, read the
diff of `requirements.txt`, and run the install once (`product::service::python_live_tests`, see
[Ignored tests](development.md#ignored-tests)). `--upgrade` moves every transitive pin to its newest
release without touching the engine's own version. The recipe reads the pin back from the generated
module (`recipes::python_lock`), so the version in the plan, the label, the lock reference and the
"tested version" shown in the window cannot differ.

A plan carries the id and the SHA-256 of its lock (`source.lock`); the installer refuses a plan whose
lock this release does not have, so a plan made by an older build is never run against newer pins.
The registration keeps the digest (`integrity: lock:sha256:...`) and the environment keeps the text it
was installed from (`ib-requirements.lock` in its folder).

### Why these versions

- **FreeToken 0.1.3** is the release the adapter's option table was written against
  (`ft serve --model --served-model-name --host --port --max-seq-len-override --num-tokens --gpu`; the
  `freetoken` package's `freetoken.cli.main` is the entry point the adapter calls). 0.2.1 is the
  newest and has the same options plus more; it has not been tried with the adapter's knobs, so it
  is offered as a newer version that was not tried, not pinned. Its wheels exist for CPython 3.10 to
  3.13 on manylinux x86-64 only. The install failure of 2026-11-01 ("FreeToken 0.1.3 does not
  exist") was this: on CPython 3.14, which the PC's default `python3` was, pip sees no wheel for
  0.1.3 and lists only the source release 0.1.1, so it cannot resolve the pin. The version exists;
  the interpreter was the wrong one. The recipe now picks a Python the wheels exist for and refuses
  one they do not before anything is downloaded.
- **vLLM 0.29.0** is the version of the previous recipe and it exists (wheels `cp38-abi3`
  manylinux x86-64, 301.3 MB in the same units; 0.32.0 is the newest). Its wheels are built for **CUDA 13** (it pins
  torch 2.13.0, whose Linux wheel needs the CUDA 13.0 toolkit packages), the CUDA generation the product
  already supports (the CUDA 13 build of llama.cpp wants driver 580 or newer): the plan says "NVIDIA
  graphics card with driver 580 or newer". FreeToken's `[accel]` extra is CUDA 13 as well
  (`flashinfer-python[cu13]`).

### Which Python

Both engines are locked for CPython 3.10 to 3.13: the lock fixes every package, the range fixes the
interpreter's minor version, and the patch version is whatever the PC has. The product does not
download, install or manage a Python and does not run `uv`. Without a named interpreter the recipe
tries `python3.13`, `python3.12`, `python3.11`, `python3.10`, then `python3` and `python` on `PATH`; the
version is read from the file name (`python3.14`, which a `python3` link resolves to), because making a
plan runs nothing. A named interpreter (the `variant` of `find_install_plan`; the window names none)
is taken as it is. A name that states no version is accepted at that point and asked at install time:
the installer runs it once (`python -I -c "import sys; ..."`) and refuses a version outside the range
before it makes anything.

- **A PC with Python 3.10 to 3.13 on `PATH`** (a distribution's `python3.12`, or a uv-managed one that
  uv linked into `~/.local/bin`, as `uv python install 3.13` does): the newest of them is used. On the
  PC of the measurements the search finds `~/.local/bin/python3.13`, which is uv's managed CPython
  3.13.14, and both engines were installed and launched on it.
- **A PC with only Python 3.14 and no uv**, like a current Arch or Fedora with nothing else: the plan
  dialog says "Python 3.14 cannot run this engine. It needs Python 3.10 to 3.13. Install one and try
  again." (`python_unsupported`), nothing is downloaded, and nothing is installed. The person installs a
  `python3.12` or `python3.13` from the distribution (or `uv python install 3.13`) and presses Install
  again. With no Python at all: "No Python 3.10 to 3.13 was found on this PC" (`python_not_found`).
- The environment records the interpreter it was made with (`home` in its `pyvenv.cfg`) and keeps
  using it. A system Python keeps its path across updates. A uv-managed one lives in a folder named
  after its patch version (`cpython-3.13.14-...`), which `uv python upgrade` may replace; the engine
  then fails to start, and installing it again repairs it.

### What the install runs

1. `python -I -c ...` to ask the version (above).
2. `python -I -m venv <staging>`. Every tool of the install runs with `TMPDIR` (and `TEMP`, `TMP`) set
   to `.tmp` inside the staging folder, on the data disk: pip unpacks each wheel into a temporary
   folder, a wheel of the CUDA libraries is several hundred megabytes, and a small or full system
   `/tmp` (a tmpfs, or one that a cleaner empties) must not break an engine install. A failed install
   removes the folder with the staging folder; a finished one removes it before the environment is
   moved into place.
3. The lock is written into the environment (`ib-requirements.lock`).
4. `python -I -m pip install --disable-pip-version-check --no-input --no-cache-dir --progress-bar off
   --require-hashes --no-deps --only-binary=:all: -r ib-requirements.lock`, with a limit of one hour.
   pip refuses a file whose hash is not in the lock, a package the lock does not list, and any build
   from source. pip's cache is off on purpose: the person cannot see or clean it, and the packages
   are several gigabytes.
5. The scripts of `bin/` are made relocatable (below), then the plan's check:
   `python -I -c "import <engine>; ..."` (up to five minutes; the first import compiles thousands of
   files). No model is loaded and no GPU is used.

The environment is built where it is staged and moved into place afterwards. `venv` does not mind the
move (the interpreter finds `pyvenv.cfg` from the path it is started by), but pip writes every console
script with the staged interpreter's path in its first line, which is a folder that is gone after the
move ("bad interpreter"). So between the install and the check the installer rewrites each script of
`bin/` that names the staged interpreter into the form `uv venv --relocatable` writes: a `/bin/sh`
header that starts the `python` beside the script, from wherever the environment is
(`archive::relocate`; the file mode is kept, 40 scripts for FreeToken and 52 for vLLM). pip writes the
interpreter's path three ways and all are rewritten: `#!<path>`, and for a path of more than 127 bytes
(a staging folder under a long data root, such as a models drive under `/run/media/<user>/...`) or
with a space the `/bin/sh` form, with the path bare when it has no space and in double quotes when it
has. The scripts of pip itself (`bin/pip`, `pip3`) name `python3` and are included. A script for another
interpreter, a binary and a link are left alone.

The registration runs the program the engine's adapter launches, which the plan names from the
adapter's own declaration (`ProgramSpec::names`): **`bin/vllm`** for vLLM (the adapter runs
`vllm serve ...`) and **`bin/python`** for FreeToken (the adapter runs `python -c <entry point> serve
...`). Both were started from their registered path after the move, in the sandbox, with no model and no
card visible (`CUDA_VISIBLE_DEVICES` empty): `vllm --help` and `vllm --version` (0.29.0), and FreeToken's
`python -c <entry point> --help`, `serve --help` and `--version` (0.1.3) all exit 0. The ignored live
test does this after each install (`launch_registered`). An environment installed by an earlier build
registered `bin/python` for vLLM and cannot be launched: install it again.

### The job log and the error words

Every install job keeps what its tools wrote, with a line of the installer's own for each step
(`== installing 113 packages from the lock`), in the job's log file: `jobs/<job name>.log` below the
product's log folder (the `log_path` of the job in the product snapshot). In the desktop app the
product's log folder is the app's own, the folder "Open logs" shows, so the install's log sits beside
the daemon's and the shell's. The file is private to its owner and starts afresh for each run of the
same job name.

When a step fails, the installer reads the end of that log once (`archive::install_fault`) and names the
cause. The error reads "Installing the packages failed: this version was not found in the package
index"; no path and no "exit status" are in it. The failed job carries a stable `error_code` in its
`result`, and the window words it in English and German (`engines.fault.*`):

| `error_code` | Meaning (English words of the window) |
| --- | --- |
| `package_not_found` | This version was not found in the package index. |
| `download_interrupted` | The download was interrupted. |
| `disk_full` | Not enough disk space. |
| `checksum_mismatch` | A downloaded file did not match its checksum and was not used. |
| `permission_denied` | Inference Brain may not write to its install folder. |
| `python_venv_missing` | This Python cannot make an environment (Debian and Ubuntu: `python3-venv`). |
| `python_unsupported` | Python `found` cannot run the engine; it needs Python `wanted` (the result also carries `found` and `wanted`). |
| `python_not_found` | No Python `wanted` was found on this PC; install one and try again. |
| `python_missing` | The Python chosen for this install is not there any more. |
| `install_timeout` | The installation took too long and was stopped. |
| `check_failed` | The engine was installed but did not pass its start-up check. |
| `installer_failed` | The installer stopped with an error (anything else; the log has it). |
| `build_tools_missing` | Building this engine needs tools that are missing on this PC: `wanted` (a list of program names such as `nvcc, ninja`). Install them with the system’s package manager and try again. |
| `build_tool_old` | `found` (the tool and its version, `CMake 3.22.1`) is too old to build this engine. Version `wanted` or newer is needed. |
| `build_compiler_refused` | The CUDA compiler nvcc `found` on this PC produces faulty code for RTX 50 series cards. Update the CUDA Toolkit to one whose nvcc is `wanted` or newer. (Both are builds of `nvcc`, the `V` of `nvcc --version`, not versions of the toolkit.) |
| `build_libraries_missing` | Building this engine needs development libraries that are missing on this PC: `wanted` (pkg-config module names such as `hwloc, liburing`). |
| `build_failed` | Building the engine failed. Details are in the logs (the compiler's output is in the job's log). |
| `plan_not_current` | The install plan no longer matches this PC. Open the engines list again and start the installation from there. (A `source_build` plan that is not the recipe's plan for this PC now.) |

A failed install shows a toast with the cause and an "Open logs" button.

The five `build_*` codes are the refusals and the failure of an [engine built from
source](#engines-built-from-source-on-linux). The first four are judged before a byte is downloaded and
carry `found` and `wanted` as noted; a step that runs past its deadline is `install_timeout`.
`plan_not_current` is the refusal of a `source_build` plan that is not the recipe's own, before anything
is fetched.

### Measured

Installed through the product's install action on one PC (Linux x86-64, a fast connection, `/tmp` on
tmpfs), 2026-11-01: on CPython 3.12.16, FreeToken 0.1.3 in 65 s and 7,082 MiB, vLLM 0.29.0 in 79 s and
8,006 MiB; on the interpreter the recipe picks by itself (uv-managed CPython 3.13.14), FreeToken in 74 s
and 7,081 MiB, vLLM in 76 s and 8,004 MiB. The download is several gigabytes (torch and the CUDA 13 libraries); on a slow line
the hour limit is the bound. Both ended with a successful import check; no model was loaded.

## Strata on Linux with an NVIDIA card

On a supported NVIDIA card, the Linux x86-64 recipe installs the Control bundle and one
CUDA engine. The Control bundle brings its own Python 3.12. A model and its prepared files
are downloaded separately when setting up a pair.
[Installing several archives in one runtime](#several-archives-in-one-runtime)

The installer pins Strata release `v0.2.19` (2026-11-22), with Control and the Qwen engine
both at **0.1.65**. The checksums identify the complete archives. Unpacked sizes are from
the release's signed shared feed, sequence 131. The Control archive supplies the interpreter,
server and preparation tools. The selected CUDA archive supplies the engine.
[Strata 0.2.19 release and assets](https://github.com/Niko1221/Strata/releases/tag/v0.2.19)

| Part | Archive | SHA-256 | Download | Unpacked |
| --- | --- | --- | ---: | ---: |
| Control bundle, at the runtime root | `strata-control-0.1.65-linux-x86_64.tar.gz` | `b44caf1980731edf2a0cdf9170cffdd8d240da87663016b6cb04f612582300d3` | 94,518,092 B | 325,302,334 B |
| engine `cuda13`, into `engine/` | `strata-engine-0.1.65-linux-x86_64-cuda-cuda13.tar.gz` | `77a6fd933d41f1968c069fe04995f729128735d0fc7c53e446dd4a1f9c7fbf49` | 584,031,359 B | 907,223,041 B |
| engine `cuda12`, into `engine/` | `strata-engine-0.1.65-linux-x86_64-cuda-cuda12.tar.gz` | `74e628817f79da303dd2b3f7e715c30a6b4c05c2a3a2e5efc775ea190a361384` | 772,153,289 B | 1,242,289,468 B |

Both archives unpack directly at their destination (`strip_components = 0`). The installer
accepts the Control bundle's relative symlinks within the runtime. It checks the downloaded
archive against the pinned SHA-256 before unpacking. The previous `v0.2.13` pin paired the
Linux Control hotfix 0.1.59.1 with engine 0.1.59. That older Control tarball had 7,553
entries, including 1,047 relative links, of which 300 were terminfo links with a `..` path.

- **Which engine.** `recipes::strata_variant` chooses it from the driver and the compute capability
  of the NVIDIA cards in the hardware inventory, with no network round trip: `cuda13` for a driver of
  580.65 or newer and a card it holds code for (7.5, 8.6 and newer, 12.0 and newer), else `cuda12` for
  575.51 or newer and any card of 6.0 or newer. With several cards the build is one that runs on all:
  `cuda12` as soon as one card needs it (it holds code for every card of 6.0 and newer). A caller's
  `variant` is ignored for Strata; the build follows the PC. Upstream's own `strata update` is the way
  for a card this refuses.
- **Refusals.** A PC with no NVIDIA card, a driver below 575.51, a card below compute capability 6.0,
  and a driver or card that did not state its figure are refused before anything is downloaded, each
  in its own words ("the NVIDIA driver 570.86 is older than 575.51 ...; existing installations can
  still be adopted") and with a code the window words in English and German
  (`strata_no_card`, `strata_driver_old`, `strata_card_old`, `strata_figures_unknown`). A system
  whose C++ library is older than GCC 12 (`GLIBCXX_3.4.30`) is refused by
  [the host check](#what-the-host-must-provide) with the plan's other requirements, before the first
  byte.
- **The checks.** After both archives are in, and before anything is published, three programs of
  the staged tree are run, none of which loads a model: the bundled interpreter with `-I -c "import
  numpy, jinja2, regex, yaml, psutil, requests, PIL"`, `bin/strata --version` (the Strata layer;
  `import strata_cli` fails under `-I`) and `engine/strata --version`. The files `bin/strata`,
  `serve/server.py`, `data/expert-profile.bin`, `engine/strata`, `engine/strata-vision` (the picture reader a
  launch with images starts) and `engine/BUILD.json` must exist.
- **In the window.** The Engines page and the setup's engine step offer "Install" for Strata like for
  llama.cpp. The plan dialog shows the sum of the two archives (678,549,451 bytes for `cuda13`,
  866,671,381 for `cuda12` on Linux), their host and the requirements. During a transfer the
  bar reports bytes downloaded across the archives. The window displays the checksum, unpacking,
  validation and publication stages by name. Cancel leaves nothing registered. A refusal is worded
  from its code in both languages: the driver found and the one needed for `strata_driver_old`, the
  card's capability for `strata_card_old`. A cancelled transfer can resume from its saved partial
  ([Downloads](#downloads)).
- **Where it ends up.** `runtimes/strata/0.1.65-cuda13` (or `-cuda12`), registered `Managed` as runtime
  `strata` with `version` 0.1.65 (the version `engine/BUILD.json` states, which is also what an adopted
  Strata reports, and the `tested_version` the ranking shows), `program` `python/bin/python3` (a small
  `sh` stub that `exec`s the interpreter beside it) and `runtime_dir` the folder. The adapter needs no
  change for this layout: it reads `<runtime_dir>/engine/strata`, `serve/server.py` and
  `data/expert-profile.bin`, and the Control bundle and the engine package supply exactly those.
- **What is not installed.** A model. A Strata row still needs the pack (`--pack`) folder, and the MTP
  (`--mtp`) folder if it wants the draft layer, that upstream's preparation tools make from a GGUF; the support row says so.
  MTP is optional for the adapter: a row without `--mtp`, or with a folder that is not complete, starts
  the engine without the draft layer (upstream's `--mtp off`, `strata_control/draft_layer.py`), which drops
  `--spec-min-p` too and keeps `--spec`. The Control bundle carries the tools (`tools/iq_pack.py`,
  `mtp_fetch.py`, `mtp_pack.py`, `mtp_rt.py`, `draft_vocab.py`), and the one-button setup runs them from
  a candidate's prepare steps (`PrepareModel`). The shipped candidate Swift 1.5 IQ3_S states the pack step
  and, as optional steps, the four MTP steps (llama.cpp's gguf-py, which two of them import, is fetched
  right before them, [below](#strata-on-windows-with-an-nvidia-card)); measured on an RTX 5090 it decodes
  222 to 247 tokens/s with MTP against 149 to 166 without (operation guide). It was set up natively on
  Windows ([Strata on Windows](#strata-on-windows-with-an-nvidia-card)), and not on Linux; the MTP steps
  through the one button are verified synthetically only.

Verification is synthetic and says so. The recipe's own plan is run against a synthetic copy of the
real layout (no top folders, the interpreter stub, the terminfo links, the engine's nine files;
`product::service::strata_managed_tests`): it installs, registers, passes the adapter's member checks
(`validate_launch`), is rendered by `ib doctor`, and a launch with `prompt_cache_writeback` keeps the
synchronous save. An earlier pinned release was installed once with `product::service::strata_live_tests`
(ignored, [Ignored tests](development.md#ignored-tests)) into a scratch folder: the gate is only the
synthetic part. **No model was loaded and no engine served a request**, so nothing here qualifies a
model, a driver or a speed.

**`prompt_cache_writeback` on a managed Strata falls back, and says why.** The staged capture is
qualified by the FNV digests of five engine sources (`include/strata/...`, `src/core/...`); a release
bundle holds none of them. The rule reads "unknown", the launch is not refused, and the stage is not
made: the event says "unqualified Strata serializer revision; keeping synchronous SAVE". For the same
reason the build is `unverified`, never `tested`, on the Engines screen until an identity check of the
engine package (its signed `engine-component.json`) and a lease run exist.

## Engines built from source on Linux

No maker publishes a Linux binary of Edge0, PolyStrata or NInfer: Edge0's release `v0.3.0` has ZIPs for
macOS and Windows only, PolyStrata's own `setup.py` takes a prebuilt engine on Windows and compiles
it on Linux, and NInfer has no release or tag at all. On a Linux x86-64 PC with a suitable NVIDIA
card the setup therefore **builds each of them from a pinned source on the PC**, with the CMake, Ninja,
C++ compiler and CUDA Toolkit the PC already has. All eight engines install by themselves on Linux. The
plan the window reads is `"kind": "source_build"` (`InstallSource::SourceBuild`), the three recipes are
`src/product/recipes/linux_source.rs`, and the install is `src/product/archive/source_build.rs`, with
`archive::toolchain` for the judgement of the PC. The rules the three share are in
[Linux build policy](#linux-build-policy).

An install runs in this order:

1. **The PC is judged first** (`toolchain::resolve`), before a byte is downloaded. `cmake`, `ninja`, a C++
   compiler (`c++`, else `g++`) and, when the plan names libraries, `pkg-config` are looked up as files
   in `PATH`. `nvcc` is looked up in `PATH`, then in `$CUDA_HOME/bin`, `$CUDA_PATH/bin`, the
   `cuda` and `cuda-<version>` folders below `/usr/local` and below `/opt`, newest first: a background
   service started from the desktop session has no `/opt/cuda/bin` on its `PATH`, which some
   distributions add in a login profile. Every missing program is named in one sentence. Then
   `cmake --version` and `nvcc --version` are asked (one owned child each, 30 seconds, no shell), and
   `pkg-config --exists` or `--atleast-version` for each library. Nothing is fetched while any of this
   fails.
2. **The parts come down** like those of [several archives](#several-archives-in-one-runtime): the
   [download cache](#downloads), each file's SHA-256 against its pin, the same rules for hostile
   archives and links. They are unpacked below a **build folder** of the job's staging, which is never
   published. A transfer that is cut off or cancelled continues where it stopped on the next try, but a
   part that has verified is moved out of the cache and deleted after it is unpacked: a cancel, a failure
   or a timeout while the engine is built downloads every part again (about 361 MB for Edge0, 161 MB for
   PolyStrata, 11 MB for NInfer).
3. **The steps run**, one after the other. A step is one run of the PC's `cmake` as an owned child with
   its own deadline; the program run is always the PC's `cmake`, and nothing goes through a shell. What
   `cmake` is told to do is not judged by its arguments (`-E env`, `-P`, `-C` and a compiler of its own
   would all run something else), so it is confined at its source: the service runs a `source_build`
   plan only when its whole `source` equals the plan the recipe makes for this PC at that moment
   (below). Two placeholders are replaced in a step's arguments, whole, and nothing else is expanded:
   `{work}`, the build folder, and `{nvcc}`, the compiler found in step 1. The job reads "Building" with
   no bytes, no rate and no time left. Compiler temporaries go to a folder of the staging (`TMPDIR`), on
   the data disk. When `nvcc` was found outside `PATH` (step 1), its folder is put first on the `PATH`
   the steps run with, and the job's log says so, so that a script that calls `nvcc`, `ptxas` or
   `fatbinary` by name finds them.
   **A cancel and a step past its deadline end the whole family** (`archive::ending`): `ninja` starts
   every compile job in a process group of its own, so a signal to the group of `cmake` reaches none of
   them. The descendants outside the group are noted while `cmake` lives (`platform::process::Escaped`),
   the group and each of them get SIGTERM, they have 8 seconds to end, and what is left is SIGKILLed with
   the group and looked for. No `ninja`, `nvcc` or `cc1plus` is left writing into a stage that is about to
   be removed.
4. **The outputs are collected.** Only the paths the plan names move from the build folder into the
   runtime; a missing one fails the install naming it.
5. **The runtime is audited and checked** (the links, the program, the required files, the plan's
   checks: a version or help line or an import, never a model), then published and registered
   `Managed` as for any install. The source and every object file are removed with the staging
   folder after a success, a failure and a cancel alike; nothing of a build outlives the job but the
   runtime. The job log keeps the compiler's output and the lines of the checks.

**The plan is the recipe's own.** An `install_runtime` for a `source_build` plan is accepted only when its
`source` (the parts with their addresses and digests, the needs, the steps, the outputs, the program, the
required files and the checks) is equal to what `recipes::find` makes for that engine on this PC now,
from the hardware inventory the service holds (`ProductService::require_recipe_source`, before the
install begins and before anything is fetched). Any difference is refused with `plan_not_current`
("The install plan no longer matches this PC. Open the engines list again and start the installation
from there."); a card that has gone since the plan was made gives the recipe's own refusal instead.
`archive::validate_plan` stays as the second line: it judges the plan on paper (https, digests, relative
paths, times) but cannot say what a `cmake` will do, which is why the first one exists. The check
confines the plan, not the upstream source it names: the `CMakeLists.txt` of a pinned part runs on the
PC, and the pin by SHA-256 is what says which one. Whoever may send `install_runtime` to the daemon may
still install any pinned source of these three recipes; nobody can make it run a source of their own.

The registration's `source` lists the part URLs and `integrity` their digests, as for archives. The
compiled program's own digest is not recorded: a build is not reproducible bit for bit. The folder is
`runtimes/<id>/<version>` with no variant, because a build is made for the cards of this PC; after a
card swap "Reinstall the tested version" builds again.

Every part is pinned by SHA-256. The GitHub source archives are generated on demand, and their bytes
have been the same on every download so far, but they are not a published artefact: a change would fail
the digest and need a new pin. The Windows PolyStrata recipe takes the same risk.

| Part | Address | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| Edge0 `v0.3.0` source (commit `bc2dc409`, the Windows pin) | `https://codeload.github.com/Edge0-AI/Edge0/tar.gz/bc2dc409d420097b4e864d511901180d7c2c6bac` | 38,455,402 | `08ca69fd12db7ae7eae62a696a71167cbc9167380a7e21837c9570e3fd4c93d7` |
| PolyStrata `0.1.45-poly.9` source (commit `83a7a33`, ZIP, the Windows source pin) | `https://codeload.github.com/simplexai-labs/PolyStrata/zip/83a7a33272413bf87b8d2742dc557c165e2cb2d2` | 28,612,239 | `1ed678ad3db5c865e1dee229370cf9ad359b0b9ce0c9f82245f9b35044f746b9` |
| NInfer `64d10fb` source | `https://codeload.github.com/Neroued/ninfer/tar.gz/64d10fbf9f8e6bfc79ab0570b94674c5b9997929` | 11,275,102 | `48123f26643ff3dd4d04666cc810a1e8bfdd2f8b2529b560e28c1211e86f1daf` |
| ggml source (llama.cpp `3cf03257`), for Edge0 and PolyStrata | `https://codeload.github.com/ggml-org/llama.cpp/tar.gz/3cf03257f219afbe7334045ff7c6a06ac68c627d` | 37,513,049 | `c076d7534afa0e5d0ec2a0d425b11e791c16f3de0d727221aea071cef156a280` |
| Strata Control `0.1.65` for Linux, only its `python/` folder, for Edge0 and PolyStrata | [Strata on Linux](#strata-on-linux-with-an-nvidia-card) | 94,518,092 | `b44caf1980731edf2a0cdf9170cffdd8d240da87663016b6cb04f612582300d3` |
| Strata engine `0.1.65` (`hip-rx6000`), only the CPU picture reader of Edge0 | `strata-engine-0.1.65-linux-x86_64-hip-rx6000.tar.gz` from the same Strata release | 190,489,895 | `5fb02c043aa47726cad022ccca150540ed3b1d50c92521ff66dd2cc4ab1a5005` |

The ggml commit is the one the product already pins for `gguf-py` and the one PolyStrata's `setup.py`
names. The Python of the Control bundle is relocatable (`python/bin/python3` is a short `sh` script that
starts the `python3.12` beside it) and holds numpy, jinja2, requests, pillow, regex, pyyaml, psutil and
tqdm; the Windows PolyStrata recipe already runs the server with it. No recipe uses `uv`, `pip` or the
Python of the system. The downloads add up to 360,976,438 bytes for Edge0,
160,643,380 for PolyStrata and 11,275,102 for NInfer.

The Edge0 build extracts only `strata-vision` from Strata's `hip-rx6000` archive. This CPU
program is 553,752 bytes with SHA-256
`4fddb1a9bc24a1d0188a9a89b72f427bd6c2c3e81bb64cf0d2def5d6f18c4a0e`.
Its ELF dependencies are `libstdc++`, `libm`, `libgcc_s` and `libc`. Edge0's launch template
points to that program when a model has images enabled.
[Edge0 models](configuration.md#edge0-models)

### Edge0 0.3.0

Needs: CMake 3.24 or newer, a CUDA Toolkit 13.0 or newer, Ninja and a C++ compiler; an RTX 20, 30, 40 or
50 series card with driver 580.65 or newer (the floor of Strata's CUDA 13 engine). The engine is
compiled for the compute capability of every supported card of the PC, without the dot and joined by
`;` (`120`, or `86;120` beside an RTX 3090), as for PolyStrata: `edge0-strata/CMakeLists.txt` at the pin
walks `CMAKE_CUDA_ARCHITECTURES` as a list of numbers and upstream's own `setup.py` passes one the same
way. `native` is not used, because it compiles for every visible card and CUDA 13's `nvcc` cannot target a
GTX 1080 beside the supported one. The install of 2026-11-16 (Edge0 0.2.0) and the build by hand of 0.3.0 on 2026-11-17 passed `-DCMAKE_CUDA_ARCHITECTURES=120` on a PC
whose only card is an RTX 5090; a list of several cards (`86;120`) was not built. The build folder holds the source at its root (`edge0-infer`,
`edge0-strata`, `LICENSE`, `NOTICE`), ggml in `edge0-strata/third_party/llama.cpp`, the Python in
`strata-python` and the picture reader in `strata-reader`.

```
cmake -S {work}/edge0-strata -B {work}/edge0-strata/build -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_CUDA_COMPILER={nvcc} -DCMAKE_CUDA_ARCHITECTURES=<capabilities> -DSTRATA_ENABLE_CUDA=ON -DSTRATA_GGML_DIR={work}/edge0-strata/third_party/llama.cpp
cmake --build {work}/edge0-strata/build --target strata
cmake -S {work}/edge0-infer --preset cpu -DMOE_BUILD_TESTS=OFF -DMOE_BUILD_EXAMPLES=OFF
cmake --build {work}/edge0-infer/build/cpu --target edge0-infer
```

Only the `edge0-infer` target is built: its default target fails on GCC 16 (a test file lacks
`<algorithm>`). The published tree mirrors upstream's own Windows package, so the adapter needed no
change: `edge0-infer` beside an `edge0-strata/` with `build/strata` and `build/libstrata_kq.so`, the
folders `edge0`, `serve`, `strata_cli`, `strata_control` and `tools`, `LICENSE` and `NOTICE`, and the
bundle's `python/` as `edge0-strata/.venv`, and `strata-reader/strata-vision` as
`edge0-strata/build/strata-vision` (moved, with its mode; no step builds it). The required files are
`build/strata`, `build/libstrata_kq.so`, `build/strata-vision`, the contract, both launch templates
(`edge0/models/edge0-145b.json` and `edge0-120b.json`), the server and the interpreter. Checks: `edge0-strata/.venv/bin/python -B -I -c "import numpy,
jinja2, requests, PIL"`, `edge0-infer serve --help` and `edge0-strata/build/strata --version` (the last
proves that the CUDA libraries load). A build from a tarball has no `.git`, so `edge0-infer info` is expected to
print an empty `engine.source_commit` (seen on the install of 2026-11-16: the line is empty and `engine.source_modified` reads `unknown reason="source tree is not inside a Git work tree"`); upstream's CMake says a missing Git never fails
the build. No model is
installed.

An Edge0 installed before the reader was part of the recipe has no `edge0-strata/build/strata-vision`.
Nothing about it changes on the Engines page; a start that states images is refused with the words
that name the fix (reinstall Edge0 under Engines, "Reinstall the tested version", which is the same
version with one more part, or switch images off), and the model page's images switch refuses "on"
before it fetches anything. A start that states no images is as it was.

### PolyStrata 0.1.45-poly.9

Needs: CMake 3.24 or newer, a CUDA Toolkit 13.0 or newer, Ninja and a C++20 compiler; the same cards
and driver as Edge0. The engine is compiled for the compute capability of every supported card of the
PC, without the dot and joined by `;` (`120`, or `86;120` beside an RTX 3090), as `setup.py` passes it:
CMake walks that list as numbers, so `native` would not do (Edge0 is built the same way). A card the
recipe does not support (a GTX 1080) is left out of the list. ggml is given, or CMake would fetch it. No vision encoder is built:
the product never starts one for PolyStrata.

```
cmake -S {work} -B {work}/build-poly -G Ninja -DCMAKE_BUILD_TYPE=Release -DSTRATA_ENABLE_CUDA=ON -DSTRATA_BUILD_TESTS=OFF -DCMAKE_CUDA_ARCHITECTURES=<capabilities> -DCMAKE_CUDA_COMPILER={nvcc} -DSTRATA_GGML_DIR={work}/third_party/llama.cpp
cmake --build {work}/build-poly --target strata-poly
```

Published: `build-poly/strata-poly` as `engine-poly/strata-poly`, `serve`, `tools`, `data`, `LICENSE`, and
the bundle's `python/` as `python`; the program is `python/bin/python3`, as for managed Strata. There is
no `engine-poly/BUILD.json` (`setup.py` writes it, CMake does not); the registration carries the
version. The check is one Python script, the Linux form of the Windows one: it imports `serve.server`
and runs `engine-poly/strata-poly --help`, which must exit 2 with `usage: strata-poly --model`.

### NInfer 64d10fb

The pin is not upstream's `master`. At `d9ad9dea` (2026-11-14) `ninfer-serve` takes `--context-capacity` and
`--stats-interval`, while the adapter writes `--kv-capacity` and `--log-stats-interval-ms`; the commit
that runs on the owner's PC, `64d10fb` (2026-10-16), has the options the adapter writes. Teaching the
adapter the new names is a separate task, and until then the pin cannot move. The version reads as the
seven characters an adopted checkout of the same commit reads as, so an adopted and a managed NInfer name
the same line.

Needs: CMake 3.28 or newer, a CUDA Toolkit 13.1 or newer (upstream's Dockerfile uses 13.1.2), Ninja, a
C++20 compiler and `pkg-config` with the development packages `hwloc` 2.5 or newer, `liburing` 2.5 or
newer, `libavformat`, `libavcodec`, `libavutil`, `libswscale` and `libcurl` 7.85 or newer
(`cmake/Dependencies.cmake` at the pin asks `pkg-config` for them). The card is an RTX 5090 (compute
capability 12.0): `CMakeLists.txt` compiles for `sm_120a` only, and the Windows recipe has the same rule.
It reads version 3 `.ninfer` artifacts.

```
cmake -S {work} -B {work}/build -G Ninja -DCMAKE_BUILD_TYPE=Release -DNINFER_BUILD_APPS=ON -DBUILD_TESTING=OFF -DNINFER_BUILD_BENCHMARKS=OFF -DCMAKE_CUDA_COMPILER={nvcc}
cmake --build {work}/build --target ninfer-serve
```

Published: `build/apps/ninfer-serve` as `bin/ninfer-serve` (the place the adapter documents) and
`LICENSE`. The check is `bin/ninfer-serve --help` (exit 0). At the pin the server is one statically linked
program; only the CUDA and system libraries are shared. The owner's adopted NInfer stays registered and
untouched: a managed build sits beside it.

### Deadlines, measured times and what is not verified

Each step stops when its deadline passes ("The installation took too long and was stopped",
`install_timeout`): 600 seconds for a configure step, 1,800 for the `edge0-infer` build, 3,600 for
`strata` and `strata-poly`, 7,200 for `ninfer-serve`. They are several times the figures below, because
a PC with four threads needs a few times as long as the one that measured them.

| Engine | Install through the product, click to published runtime (16 threads) | Build steps only, by hand | Disk |
| --- | --- | --- | --- |
| Edge0 0.3.0 | 356 s (2026-11-17, while another model was loaded and answering on the same PC; 0.2.0 on an idle PC: 256 s) | `strata` 163 s, `edge0-infer` 22 s, configure 2 s (2026-11-17, CUDA Toolkit 13.5; 0.2.0: 160, 21 and 4 s) | the published runtime is 482 MB; staging was not measured (0.2.0: a peak of about 0.65 GB) |
| PolyStrata 0.1.45-poly.9 | 158 s | `strata-poly` 105 s, configure 2 s | the published runtime is 424 MB; the build folder of poly.8 was 305 MB, with the ggml source (173 MB) and the Python (330 MB), and poly.9's was not measured |
| NInfer 64d10fb | 213 s | `ninfer-serve` 235 s, configure 1 s | the published runtime is 286 MB; the build tree is about 3.5 GB (the owner's tree of that commit) |

The first column is the wall time of the product's own action, download, build and checks together. The
second is from earlier builds made by hand with the same steps and shows what the compiler needs alone.

**Measured natively, 2026-11-16**, on the owner's PC: RTX 5090 (32 GiB), driver 620.70.06, Ryzen 7 9800X3D
(16 threads), CachyOS, CUDA Toolkit 13.4 at `/opt/cuda`, GCC 16.2.1, CMake 4.5, Ninja. A fresh home, the
Linux package of the tree installed into it, every step through the real window on a private display, with
the toolkit's `bin` folder deliberately not on the window's `PATH` (as for an app started from the
desktop). The full record is in
[Linux acceptance](development/linux-acceptance.md#engines-built-from-source). What it showed:

- `nvcc` was found in `/opt/cuda/bin` although it was not on the `PATH`, and that folder was put first on
  the `PATH` of the build steps; the job log says so. Edge0's engine was built with
  `-DCMAKE_CUDA_ARCHITECTURES=120`.
- The job log kept the whole compiler output and the check lines (`edge0-infer serve --help`; `strata`
  reporting 0.1.55; the PolyStrata Python check; `ninfer-serve --help`). After each install the staging
  folder was empty and no compiler process was left.
- A cancel while NInfer compiled (35 compiler processes) ended all of them within 2 seconds and left no
  staging and no runtime folder. "Reinstall the tested version" of PolyStrata while another model served
  rebuilt it in place, and that model started afterwards.
- A model answered through the gateway on every built engine: Edge0 145B Q3_K (the one-button setup found
  the engine installed and downloaded the 98 GB model folder; loaded in 21 s; 139, 147 and 149 tokens/s
  over three answers of 1000 tokens), a 27B `.ninfer` version 3 artifact on NInfer and a GLM 5.3 Flash
  GGUF on PolyStrata. The Python of Strata's Control bundle has pillow 13.0.0 where both upstreams pin
  12.3.0; it started both Python servers.
- NInfer's server listens with `SO_REUSEPORT` only, so the next start after it stopped was refused for
  about a minute ("127.0.0.1:<port> is unavailable: Address already in use"). That is fixed by settling
  the engine's port after each stop ([Operation](operation.md#lifecycle-and-readiness), `backend_port`).
  With it, eight back-to-back switches NInfer, PolyStrata, NInfer, Edge0, NInfer, NInfer, PolyStrata, Edge0
  were ready in 4 to 16 seconds each and all answered.

Not verified:

- a PC without the toolchain, or with an old CMake or toolkit: that refusal is covered by unit tests with
  fake tools only;
- a driver as old as 580.65: that an engine built with a 13.4 toolkit runs on it rests on CUDA's
  minor-version compatibility, not on a run (the PC above has 620.70.06);
- a PC with several cards, and with it the list of capabilities (`86;120`);
- any of this on another distribution;
- the Windows behaviour of the port settling.

The CUDA compiler rule (below) comes from PolyStrata's installer and is applied to all three: for NInfer
and `edge0-strata` it is caution, not evidence.

## Adopt-only adapters

All existing adapters remain present: llama.cpp, vLLM, NInfer, FreeToken,
Strata, PolyStrata and Edge0. Every one of them has a managed recipe on Linux x86-64 and on Windows x64; where a
platform has none, or where a person already has a runtime, users can register an existing
runtime by selecting its folder: the product finds the server program in it (the file names
each adapter declares, at most three folders deep, never through a link that leaves the folder). The
program of a Python engine is the interpreter of a Python environment of its own, which the product
recognises by a `pyvenv.cfg` (venv and uv) or a `conda-meta` folder (conda) beside its `bin` folder; a
checkout of Strata or PolyStrata is accepted with or without its build record (`engine/BUILD.json`), and a
picked file is also accepted where the folder three levels above it carries that record (the managed bundle's
`python/bin/python3`). A Strata or PolyStrata program that no environment and no build record holds, such as a
system interpreter (`/usr/bin/python3`), is left out of the folder search and, picked as a file, is not offered
and is named in the window's own words in both languages. The runtime directory it registers is the
environment itself (vLLM, FreeToken; for a program outside any environment, its own folder) or the folder that
holds the environment (Strata, PolyStrata), and never `/` or the home folder. It
reads the version of every engine, files first and a program second (`product::engine_version`):
Strata and PolyStrata state it in the checkout's build record (`engine/BUILD.json`, `/version`); llama.cpp
in the `common/build-info.cpp` of its build tree; vLLM, FreeToken and NInfer in the metadata of their package
in the program's Python environment (`site-packages/<package>-<version>.dist-info/METADATA`); NInfer and other
source builds in the `project(... VERSION)` of the `CMakeLists.txt` around the program, or, for a git checkout,
in the commit the files of `.git` name (a tag, else the short hash; `git` is not run). Only when no file states a
version is a program run, and only two are: llama.cpp's server once with `--version` (`version: 6871 (abc)`, and
from builds with a release number `version: 1.0.0-dev (build 12359, commit b1b770d90)`, read as `b6871` and `b12359`) and the interpreter of FreeToken's environment in isolated mode (`python -I -c "import
importlib.metadata as m; print(m.version('freetoken'))"`). That run is an owned child without a shell, with a
deadline of at most five seconds and a cap on its output, never while a model serves, and only for a program under
the name the adapter declares (an interpreter only in an environment of its own). **NInfer and vLLM are never
started for a version**: `ninfer-serve` takes any first argument but `--help` for the model to serve and binds its
port and starts the CUDA runtime for it, and vLLM imports its GPU libraries. A version that is still not found is
left empty and the engine is adopted with the version unknown; the person may type one.
Selecting the program file itself stays possible, where it sits in an environment as above. Adoption records the program's path and the
version label without moving or changing the external installation.

- **NInfer:** its version is read from the `project(... VERSION)` or the git checkout of its source tree, never by
  starting `ninfer-serve` (see above). The official upstream publishes no binary release. On Linux with an
  RTX 5090 the setup builds the pinned commit on the PC ([Engines built from source on
  Linux](#engines-built-from-source-on-linux)); a Linux PC with another card, and an adopted checkout of
  the owner's own, stay adopted. The managed Windows installer uses a separate pinned port for the RTX 5090.
  See [NInfer upstream](https://github.com/Neroued/ninfer) and [Windows CUDA builds](#additional-windows-cuda-builds).
- **Strata:** managed installation is available on x86-64 Linux and Windows with compatible NVIDIA
  hardware. See [Strata on Linux](#strata-on-linux-with-an-nvidia-card) and
  [Strata on Windows](#strata-on-windows-with-an-nvidia-card). Upstream's setup also fetches and
  starts a model, so the managed runtime installer uses the release archives directly.
- **Edge0:** upstream publishes no Linux binaries, so on Linux with an NVIDIA RTX 20, 30, 40 or 50 series
  card the setup builds `edge0-infer` and `edge0-strata` from the pinned source on the PC
  ([Engines built from source on Linux](#engines-built-from-source-on-linux)). A build you made yourself
  from the source as `edge0-strata/EDGE0.md` and `edge0-infer/docs/getting-started.md` describe is adopted
  by its `edge0-infer` program; its version is the CMake project's or the commit of the checkout. Windows
  has a managed recipe too, see [Edge0 on Windows](#edge0-on-windows-with-an-nvidia-card).
- **PolyStrata:** a Strata derivative whose own `strata-poly` engine runs
  single-file models behind Strata's HTTP server. Engines lists PolyStrata separately. The managed
  Windows recipe uses pinned archives, and on Linux with an NVIDIA RTX 20, 30, 40 or 50 series card the
  setup builds `strata-poly` from the pinned source ([Engines built from source on
  Linux](#engines-built-from-source-on-linux)); an existing installation is still adopted. See
  [PolyStrata upstream](https://github.com/simplexai-labs/PolyStrata) and [Windows CUDA builds](#additional-windows-cuda-builds).

A system that is neither Linux nor Windows has no recipe for any of the three, so they stay adopt-only there
("cannot be installed automatically yet" on the Engines screen).

## Windows CUDA policy

Four rules hold for every NVIDIA engine the setup installs on Windows:

1. Each engine brings its own CUDA libraries; the engines do not share one.
2. The setup checks the NVIDIA driver and the card, nothing else, before it downloads.
3. It installs per user, without administrator rights (see [the hosted Windows build](development.md#hosted-windows-build)).
4. It installs no CUDA Toolkit and no build tools, and no recipe asks the system for one.

| Engine | CUDA libraries come from | Driver floor | Below the floor |
| --- | --- | --- | --- |
| llama.cpp | the `cudart-llama-bin-win-cuda-13.5` ZIP, unpacked beside the build | 620 | Vulkan build |
| PolyStrata | the cuBLAS 13.0.2.14 wheel, beside `strata-poly.exe` | 580.88 | refused before the download |
| NInfer | the portable port (its DLLs are not listed or checked) | 591.44 | refused before the download |
| vLLM | the CUDA wheels of the hash lock | 595.58 | refused before the download |
| FreeToken | the CUDA wheels of the hash lock | 580.88 | refused before the download |
| Strata | the engine archive | 576.02 (CUDA 12) / 580.65 (CUDA 13) | refused before the download |
| Edge0 | the cuBLAS 13.5.1.27 wheel, beside `strata.exe` | 580.88 | refused before the download |

Tests enforce the table (`windows_cuda_policy_tests`, `tests/test_desktop_config.py`): the floors, a CUDA
library per recipe, no toolkit in a recipe or lock, and a per-user package. They do not run an engine.

Checked on the project's Windows machine (RTX 5090, driver 621.14): FreeToken 0.2.2 (CUDA 13.0),
installed through the product in an isolated profile, ran Qwen3-4B from its prebuilt kernel cache without
a toolkit. Other NVIDIA generations and the CUDA libraries of the other engines are covered by these rules
and synthetic tests only, not by a run.

**Known exception.** FreeToken builds a kernel its prebuilt cache lacks, and that needs a CUDA Toolkit and
the C++ build tools. The setup still installs neither. `ib doctor` notes the missing tools, and a start whose
kernels cannot exist is refused with `kernels_not_cached` or `kernels_jit_off`. Qwen3-0.6B needs such a
kernel and was refused before launch on a machine without `nvcc`. Details:
[Native Windows Python engines](#native-windows-python-engines).

AMD cards use Vulkan by default; llama.cpp's ROCm build is an opt-in, "Offered, untested (no AMD
hardware)". See [Which build is installed](#which-build-is-installed).

## Linux build policy

The counterpart of the [Windows CUDA policy](#windows-cuda-policy), for the three engines that are built on
the PC ([Engines built from source on Linux](#engines-built-from-source-on-linux)). Four rules:

1. **Binary first.** Where the makers publish a Linux binary, the setup installs that (llama.cpp, Strata,
   and the Python engines from pinned wheels). It builds from source only where there is none: Edge0,
   PolyStrata and NInfer.
2. **The PC's own tools.** A build uses the CMake, Ninja, C++ compiler and CUDA Toolkit that are already
   on the PC. The setup installs none of them, changes no system file and never asks for administrator
   rights, as it already treats the Python of vLLM and FreeToken on Linux: that one must be on the PC too,
   and an install without it is refused in words. The tools are judged **before anything is downloaded**.
   An install on a PC without the toolchain ends in its first second with a sentence that names what is
   missing (`build_tools_missing`: "Building this engine needs tools that are missing on this PC: nvcc,
   ninja. Install them with the system’s package manager and try again."), and "Adopt existing…" stays
   offered beside it. Inference Brain installs no compiler or toolkit.
3. **Everything a build reads is pinned by SHA-256**: the source, the ggml source and the Python bundle.
   The build is told where ggml is (`-DSTRATA_GGML_DIR`), and no step runs `pip` or `uv`; a plan
   whose step arguments name a fetch is refused by the tests. (No step names `git` either, but Edge0's own
   CMake asks `git` for a commit when no `BUILD_ID` is given: in a source tree without `.git` that finds
   the work tree above the build folder if the data root lies inside one, which is then the build's
   identity. This is not yet closed.)
4. **The toolkit stays installed.** The built engine loads the CUDA libraries of the toolkit it was built
   with (an engine built on 2026-11-16 has a RUNPATH of `/opt/cuda/targets/x86_64-linux/lib`), so removing the toolkit
   or replacing it with another major version breaks the engine until "Repair" builds it again. The card
   and the driver are checked as for every NVIDIA engine: driver 580.65 or newer, the floor of Strata's
   CUDA 13 engine. That an engine built with a newer 13.x toolkit runs on that driver rests on CUDA's
   minor-version compatibility, not on a run.

| Engine | CMake | CUDA Toolkit (`nvcc`) | Also on the PC | Card | Driver floor |
| --- | --- | --- | --- | --- | --- |
| Edge0 | 3.24 | 13.0 | Ninja, a C++ compiler | RTX 20, 30, 40 or 50 series | 580.65 |
| PolyStrata | 3.24 | 13.0 | Ninja, a C++ compiler | RTX 20, 30, 40 or 50 series | 580.65 |
| NInfer | 3.28 | 13.1 | Ninja, a C++20 compiler, `pkg-config`, `hwloc`, `liburing`, FFmpeg (`libavformat`, `libavcodec`, `libavutil`, `libswscale`), `libcurl` | RTX 5090 | 580.65 |

A PC with a card of compute capability 12.0 or newer (RTX 50 series) is also refused when its `nvcc` is
one of the CUDA 13.2 builds before nvcc build 13.2.86: PolyStrata's own installer records that CUDA 13.2.0
and 13.2.1 (nvcc build 13.2.51) produce wrong answers for `sm_120` (its issues 892 and 968) and that CUDA
13.2.2 (nvcc build 13.2.86) fixes it. The number the refusal names is the build of `nvcc` (the `V` of
`nvcc --version`), which is not a version of the toolkit, so the sentence asks for "a toolkit whose nvcc
is 13.2.86 or newer". NInfer always has
such a card. The rule comes from PolyStrata and is applied to all three, so for NInfer and `edge0-strata`
it is caution, not evidence. A version below the minimum is refused too ("CMake 3.22.1 is too old to build
this engine. Version 3.24 or newer is needed. Update it and try again."). Every refusal is listed with its
`error_code` under [the job log and the error words](#the-job-log-and-the-error-words).

Tests enforce the rules (`linux_build_policy_tests`, `windows_cuda_policy_tests`): each of the three plans on
a synthetic RTX 5090 is a `SourceBuild` and passes the plan's own validation; every part is https with a
64-digit digest; no step argument contains a fetch (`FETCHCONTENT`, `http`, `git`); both Strata
configure steps name `-DSTRATA_GGML_DIR`; a driver of 580.64 is refused; NInfer is refused on an RTX 5080;
nothing else is built from source on Linux, and no Windows recipe is a source build. They do not run a
build.

## Strata on Windows with an NVIDIA card

The Windows x64 recipe uses Control and Qwen engine **0.1.65** from the same Strata
`v0.2.19` release as Linux. The CUDA 13 build requires NVIDIA driver 580.65 or newer.
The CUDA 12 build requires 576.02 or newer. Both checks include the card's compute
capability. The archives provide the interpreter in `python/` and the CUDA engine and its
DLLs in `engine/`. The installer checks the file hashes and runs the bundled Python import
and engine-version checks before publishing the runtime.
[Strata 0.2.19 release and assets](https://github.com/Niko1221/Strata/releases/tag/v0.2.19)

| Part | Archive | SHA-256 | Download | Unpacked |
| --- | --- | --- | ---: | ---: |
| Control bundle, at the runtime root | `strata-control-0.1.65-windows-x86_64.zip` | `e9848e0edf0d6ee6f0f3f98d520e7b2cc3a6267c82ab441d2b53f6de7f6ffce9` | 67,721,651 B | 219,537,243 B |
| engine `cuda13`, into `engine/` | `strata-engine-0.1.65-windows-x86_64-cuda-cuda13.tar.gz` | `2d1891971799a3327d37a2ccbc01561baae18042d2bf6abd7c5715950e7bf0e9` | 490,092,153 B | 708,835,059 B |
| engine `cuda12`, into `engine/` | `strata-engine-0.1.65-windows-x86_64-cuda-cuda12.tar.gz` | `610bb4178bbfe35171c536ae3e2a7ae05b361cc0b03c37875cc672e737139749` | 743,821,368 B | 1,155,646,715 B |

This recipe installs the Qwen engine. Upstream distributes separate executables for Hy4-Flash
(`strata-hy4` 0.1.64) and Inkling 2 Mini (`strata-inkling` 0.1.65). Their model packs,
tokenizer preparation and optional vision files require those engines. The Qwen setup
continues to use its own prepared GGUF and optional MTP.

This route installs the runtime. A prepared model pack and its launch configuration are separate: a candidate's prepare steps make the pack after the model download. The shipped choices include Swift 1.5 IQ3_S, IQ3_XXS, IQ2_XS and Unsloth's UD-IQ4_XS of Qwen3.8 Flash Next; the wizard set up IQ3_S with one click on one PC (RTX 5090 32 GB, driver 621.14, Strata 0.1.57 cuda13, 2026-11-11): files already present were taken over by size, `tools/iq_pack.py` took about 4 s, no step by hand (that run made no MTP; the MTP steps came later and are verified synthetically only). It decoded 112 to 126 tokens per second; the engine held 78.8 GiB of commit and the system-managed page file grew by itself while it loaded. The other two were measured on the same PC on 2026-11-12 (operation guide). UD-IQ4_XS is one button as well: its step `iq_pack.py --compat-bf16` needs llama.cpp's gguf-py (`needs = ["gguf-py"]`), which the setup fetches before the model download (below). Not verified on other NVIDIA cards.

**From 0.1.57 to 0.1.59** (read from both Control bundles and both engines' `--help`, no model run):
the server the adapter imports keeps every name it reaches (`main`, `Service.slot_action`,
`slot_save_path`, `last_request_at`, `apply_saved_tuning` with `STRATA_NO_PRESET`, the launch
configuration's keys and `launch.shared-settings.json`), and the engine's `--help` differs only in
`--draft-cap` (DFlash2), which no row writes. The bundled Python (3.12.15, the same lock), the five
preparation tools, `data/expert-profile.bin`, `data/expert-profile-coder.bin` and `data/draft_vocab.bin`
are byte for byte the same, so a pack and an MTP folder made under 0.1.57 are what 0.1.59's tools
make; whether the 0.1.59 engine starts from them is for a native run. Upstream's tier table and
low-RAM rule in `setup.py` are unchanged; the settings that "became engine defaults" were written by
upstream's launcher on Linux (parallel requests, GDN) or by its setup into the configuration's `env`,
which the adapter never used: by upstream's account the CUDA engine now reads the Q8_0
hyper-connection projections of an Unsloth `UD-*` file by itself (`STRATA_HC_Q8`, `=0` in the row's
`env` turns it off; whether that holds for a pack made with `--compat-bf16` is for a native run), so
the UD-IQ4_XS pair may run differently from its 0.1.57 measurement. With `--batch` 2 or more the engine's
own per-request rates now count the time a request waits to join the batch. A call of an undeclared
tool stays text unless the configuration says `"undeclared_tool_calls": "call"`, which the adapter
does not write; 0.1.57 answered the same way.

llama.cpp's gguf-py, the Python package that `iq_pack.py --compat-bf16` and the MTP tools import, is in
neither archive. The product fetches it itself (`product::gguf_py`) for a candidate whose prepare step
names it (`needs = ["gguf-py"]`), as the first step of the setup, before the model download: the eleven files the package
imports (`gguf-py/LICENSE` and the ten modules of `gguf-py/gguf/`) of llama.cpp commit
`3cf03257f219afbe7334045ff7c6a06ac68c627d`, one by one from
`https://raw.githubusercontent.com/ggml-org/llama.cpp/<commit>/gguf-py/<path>`, each held to the size and
SHA-256 in the product's table (628,504 bytes in all). They are staged below `staging/` and published
whole as `<data root>/support/gguf-py-3cf0325/gguf-py`; a file of another size or digest stops the
fetch with its name and both digests and publishes nothing, and a folder whose files all match and which
holds nothing else (no extra file, directory or link, such as a `__pycache__`) is used without a request;
any other folder is replaced whole. No file may be larger than its pinned size. The preparation checks the
folder again (about 630 KB to hash) before every step that runs, because a step may take an hour, and
fetches it again when it changed; its steps run Python with `-B`, so that no bytecode is written into the
checked folder. The job log names the base URL and the full commit on the "Fetching" line. The package is MIT-licensed (Copyright (c) 2023 Georgi Gerganov); its `LICENSE` is
fetched with it and lies in that folder. The product ships none of its code.

On Windows, the version and import checks for managed archives allow up to 120 seconds each.
The install job log records check output, elapsed time and the outcome.

## Additional Windows CUDA builds

- **PolyStrata** pins `v0.1.45-poly.9` (2026-11-10): the engine ZIP
  `strata-poly-windows-x64-66af087edd486c6d.zip` (170,179,677 bytes, SHA-256
  `68b344cc4cbaa4afedbe292d3b26ad778801de2ac9c2fbc0cff531b58e4bae92`), and server, tools and data
  from the release's source commit `83a7a33272413bf87b8d2742dc557c165e2cb2d2`, fetched from
  `codeload.github.com` (28,612,239 bytes, SHA-256
  `1ed678ad3db5c865e1dee229370cf9ad359b0b9ce0c9f82245f9b35044f746b9`; the release publishes no digest
  for it, so the pin is the downloaded file's). Python comes from Strata Control 0.1.65 (the
  `python/` folder only), and the cuBLAS 13.0.2.14 DLLs go beside `engine-poly/strata-poly.exe`. It
  requires Windows x64 and a supported NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.88
  or newer. The checks import the server and read the engine's help output (exit status 2 and
  `usage: strata-poly --model`). PolyStrata's own notes for poly.8 and poly.9 say the Windows engine
  was built from the release's source but not run on Windows (poly.7's was); the support row says so.
  Two defaults changed with poly.8, and the product keeps upstream's: without `--threads` the
  engine takes 70 % of the processors; when the experts outside VRAM and 4 GiB do not fit in the free
  RAM, it holds the most used ones in a budget of that RAM less 4 GiB and reads the rest from the
  SSD. An installed poly.7 stays in its own folder and keeps running until "Update".
  [PolyStrata release](https://github.com/simplexai-labs/PolyStrata/releases/tag/v0.1.45-poly.9)
- **NInfer** pins the portable `natpate/ninfer-windows` v0.9.1 CUDA 13.1 port. It requires Windows 11
  x64, an RTX 5090, and NVIDIA driver 591.44 or newer. The recipe checks `ninfer-serve.exe --help`
  before registration. Models for this build need a version 3 `.ninfer` artifact.
  [NInfer Windows release](https://github.com/natpate/ninfer-windows/releases/tag/v0.9.1)
  Checked 2026-11-15: v0.9.1 is still the newest release of the port (the source repository it ports
  has no release or tag), and the ZIP still has its pinned size and digest.

Both installers verify the SHA-256 of every archive and install into the app's data directory.
They require neither a separate CUDA Toolkit nor system Python. Model files and inference
qualification are separate.

## Edge0 on Windows with an NVIDIA card

The recipe (`src/product/recipes/edge0.rs`) installs upstream's own Windows x64 binary release,
`edge0-chat-0.3.0-windows-x64.zip` of release `v0.3.0` of `Edge0-AI/Edge0` (279,838,161 bytes,
SHA-256 `3a14c033b8a8334f38e7c54caeb2335809b3b32a3cc0adb2ee23499dc2dc2560`, built from commit
`bc2dc409d420097b4e864d511901180d7c2c6bac`). Of it, `edge0-infer.exe`, the `edge0-strata` folder
(the engine `build\strata.exe` with `strata_kq.dll`, its launch contract, version 5 in this release,
the server `serve\server.py` and a bundled Python 3.12 in `.venv\Scripts\`), `LICENSE` and `NOTICE`
are unpacked; the desktop chat app of the archive is not. Both programs come from one commit, so the
contract matches. The release's engine (edge0-strata 0.1.55, as in `v0.2.0`) is built with `nvcc`
13.1 for compute capability 7.5, 8.6, 8.9 and 12.0 and loads `cublas64_13.dll`, which the release
leaves to a CUDA Toolkit; the recipe puts the two DLLs of NVIDIA's `nvidia-cublas` 13.5.1.27 wheel
(391,875,500 bytes, SHA-256 `234a2e89682080421431d2f2ea422fc2ad7d0b462336ccdfde76c559c906c670`, a
later release of the same `cublas64_13` line; `v0.2.0` was built with toolkit 13.5.37, and that this
cuBLAS serves an engine built with 13.1 was not run) beside `strata.exe`, where Windows finds a DLL
first. `edge0-infer` then warns that
`CUDA_PATH` holds no cuBLAS and starts the engine anyway, as its documentation states.

The release ships no picture reader, and the engine reads a picture only when its launch template
names one. A third part installs the CPU reader `strata-vision.exe` from the Strata
`v0.2.19` archive `strata-engine-0.1.65-windows-x86_64-hip-rdna2.tar.gz`
(166,003,861 bytes, SHA-256 `fc1b78fe1f6f0d516cff28f958b0d0355e27ac55ed096f5673fc697b66c6ab43`).
The extracted reader is 621,056 bytes, SHA-256
`dc55a986593770b6de6a7f59147b78e0933655df02c83d42e48a72a4fb646e3b`, and imports only
`KERNEL32.dll`. It is installed as `edge0-strata\build\strata-vision.exe`. All three downloads
total 837,717,522 bytes. The launcher writes the template before a start with images enabled.
An install from before the reader was included prompts the user to reinstall when starting a
model with images enabled.

It requires Windows x64 and an NVIDIA RTX 20, 30, 40 or 50 series card (compute capability 7.5, 8.6,
8.9 or 12.0) with driver 580.88 or newer, judged before the download. The checks import the
server's packages with the bundled interpreter and run `edge0-infer.exe serve --help` (the bare `--help` exits 2); the required
files are the engine, its DLL, both cuBLAS DLLs, the contract, the 145B template, the server and
the interpreter, and two more: the picture reader `edge0-strata\build\strata-vision.exe` and the
120B launch template. The runtime is registered with `program` `edge0-infer.exe` and version 0.3.0, the
release's tag: `edge0-infer.exe` of this release still states 0.2.0 (`project(edge0 VERSION 0.2.0)` at
the tagged commit), and so does an adopted source checkout of `v0.3.0`, which the Engines screen
therefore reads as 0.2.0. No
model is installed: the Edge0 145B Q3_K folder (98.1 GiB, 105.4 GB) is the one-button pair
`edge0-145b-q3k` of `pairs/candidates.toml`, downloaded file by file from the hub at its pinned
revision.

Verified synthetically only, on Linux, 2026-11-17: the ZIP of `v0.3.0` was downloaded, hashed against
the release's digest and unpacked, its README read and its listing compared with the ZIP of `v0.2.0`
(every file the recipe unpacks and requires is there; the archive no longer stores folder entries,
which the unpacking does not need). Nothing of it was run, on no Windows PC, and no model was loaded.

What `v0.3.0` changes for the product (the source of both commits compared): the launch contract is
version 5, which is version 4 plus the Metal templates of the macOS package and an optional `prepare`
field; the CUDA templates `edge0-145b.json` and `edge0-120b.json`, the server `serve/`, the option
tables of `edge0-infer` for a CUDA device and its `inspect --json` fields the product reads are the
same (the report gains `model_name`), so the adapter is unchanged. The product only checks that the
contract file exists. An install of `0.2.0` keeps running; "Update" installs `0.3.0` beside it.

## Native Windows Python engines

The FreeToken and vLLM installers stage a pinned x64 CPython distribution and install only wheels
listed in their Windows SHA-256 locks. The install runs a package and native-extension import
check, then registers the bundled interpreter. A separate Python install, CUDA Toolkit or WSL2
distribution is unnecessary for these routes.

- **FreeToken** uses the official Windows beta runtime and kernel-cache wheels from build
  `0.2.2+g9866a699f`, CPython 3.12.14 and CUDA 13.0. The upstream beta tag rolls forward. If the
  publisher removes these uniquely named assets, refresh both pins and their lock together.
  Checked 2026-11-15: the beta channel's Windows manifest still names `0.2.2+g9866a699f`, and both
  wheels are there with their pinned sizes and digests.
  [FreeToken Windows engine manifest](https://github.com/FlashML-org/FreeToken-Web/releases/download/beta/engine-win_amd64.json)
- **vLLM** uses the `aivrar/vllm-windows-build` community port at `v0.33.0-win-cu132-py314`
  (2026-11-09): the wheel `vllm-0.33.0-cp314-cp314-win_amd64.whl` (244,879,376 bytes, SHA-256
  `80d68165c53df4f46e7ee0c27f4e5847307f788fbb909037a6295c97d6becbef`, upstream vLLM 0.33.0 plus the
  port's `vllm-windows-v12.patch`) and its unchanged Multi-TurboQuant companion, CPython 3.14.2,
  PyTorch 2.14.0+cu132 (2,001,128,547 bytes), torchvision 0.29.0+cu132, torchcodec 0.17.0+cu132,
  the CPU TorchAudio 2.11.0 from PyPI and triton-windows 3.8.0.post29, CUDA 13.2 (driver 595.58 or
  newer, unchanged). The lock holds 156 packages, each at the version of the release's tested
  `constraints-cu132-py314.txt`. The wheel carries code for compute capability 7.5, 8.0, 8.6, 8.9,
  9.0 and 12.0 (`vllm/_C_stable_libtorch.pyd`, which the install check imports); native Blackwell
  FP4 is not in it (nor was it in 0.29.0). The port's notes say 0.33.0 was validated on an RTX 3090 only and
  "Blackwell hardware was not tested"; 0.29.0 had a tester's RTX 5090 run. The support row says so.
  The port also fixes a Windows error importing the sleep-mode allocator at worker shutdown that
  0.29.0 has. Upstream between the two: Python 3.10 dropped, tool parsers built and checked at the
  start (see [Configuration: adapter differences](configuration.md#adapter-differences)), `max_tokens`
  an upper bound on the answer instead of a reservation from the context (a long prompt with a large
  `max_tokens` is no longer refused), CORS origins none by default (the gateway sends no CORS headers
  either), a truthful `finish_reason` when a tool call is cut by `max_tokens` (`length`), and
  `reasoning_tokens` in `usage`. No option the adapter writes changed, and the entry point
  (`vllm.entrypoints.cli.main:main`) and triton's `backends/nvidia/bin/ptxas.exe` are where the
  launch looks for them. An installed 0.29.0 stays in its own folder and keeps running until
  "Update". The Linux pin and the WSL2 route stay at 0.29.0 until the Linux check.
  [vLLM Windows release](https://github.com/aivrar/vllm-windows-build/releases/tag/v0.33.0-win-cu132-py314)

The Windows inputs and the compiled lock live under `python-locks/<engine>/windows-x86_64/`.
Use `uv pip compile --generate-hashes --only-binary=:all:` with the pinned Python and
`--torch-backend cu130` for FreeToken or `--torch-backend cu132` and the release's
`constraints-cu132-py314.txt` for vLLM. Preserve direct HTTPS references and SHA-256 hashes for
the native engine and PyTorch wheels: the installer runs pip against PyPI only, so `torch`,
`torchvision` and `torchcodec`, which uv writes as `name==version+cu132` with the hashes of every
platform, are written as the direct URL of their cp314 `win_amd64` wheel on the PyTorch index with
that index's digest. vLLM 0.33.0's lock was compiled with `uv pip compile requirements.in -c
constraints-cu132-py314.txt --generate-hashes --only-binary=:all: --torch-backend cu132
--python-version 3.14 --python-platform x86_64-pc-windows-msvc --no-annotate --no-header`, which
reads package metadata only (about 45 MB fetched; set `UV_PYTHON_DOWNLOADS=never`, or uv fetches a
managed CPython 3.14 it does not need). Review the lock diff and verify a staged install before
updating the Windows entries in `python-locks/spec.toml`. Those entries pin the
normalized UTF-8/LF SHA-256 of both `requirements.in` and the complete compiled
`requirements.txt`, as well as the distribution version and Python minor version.
The offline lock check verifies both digests, every wheel hash and the engine pin.
After reviewing a Windows lock, run `python3 scripts/generate-python-locks.py --metadata-only`
to regenerate `python_lock_data.rs`; the Windows metadata comes from the spec alongside the Linux
metadata. The generator resolves Linux locks; Windows wheel resolution remains
the explicit `uv pip compile` step above with the target interpreter.

The prebuilt FreeToken cache covers specific kernel shapes. An uncovered model
shape may require a matching CUDA Toolkit and Windows C++ build tools for JIT;
the runtime import check does not qualify a model's kernels. A normal NVIDIA
driver is enough only for shapes covered by the matching cache. Keep runtime
and cache at the same source revision and qualify actual model inference before
describing that combination as tested. `ib doctor` notes when the JIT tools (`nvcc`, the MSVC
host compiler `cl` and `ninja`) are not found on Windows; models whose kernels are prebuilt start
without them, and a tool whose place cannot be ruled out is not reported. A start is refused with
`kernels_not_cached` (or `kernels_jit_off` when the row sets `FREETOKEN_DISABLE_JIT`) only when the model's `config.json` (dense Llama, Mistral, Qwen2 or Qwen3
layout) names an index or store kernel that the pinned runtime's `jit_cache` lacks and the engine
cannot build it: a tool is certainly missing, or the row sets `FREETOKEN_DISABLE_JIT`. Any unknown
lets the start go on. See the [upstream cache contract](https://github.com/FlashML-org/FreeToken/blob/main/freetoken-kernel-cache/README.md).

## Basalt on Linux and Windows with an NVIDIA Blackwell card

The installer pins **Basalt 0.5.5** on Linux and Windows x86-64 and downloads the release
archive, the Python interpreter, the CUDA 13 runtime libraries and the PDF reader. Both
Basalt archives were checked against the release digests.
[Basalt 0.5.5 release and assets](https://github.com/jesdga95/basalt/releases/tag/v0.5.5)

| System | Artifact | SHA-256 | Download |
| --- | --- | --- | ---: |
| Linux x86-64 | `basalt-v0.5.5-linux-x64.tar.gz` | `89da792322248de80d9866dea87f2869fe595ed8311008572405fd3cea5b9c08` | 69,118,625 B |
| Linux x86-64 | NVIDIA CUDA runtime wheel `nvidia_cuda_runtime-13.5.37` | `df2b79a8852f10d1fef8c848489c49eebb5754051bf870202a862831412b179d` | 2,504,024 B |
| Linux x86-64 | NVIDIA cuBLAS wheel `nvidia_cublas-13.5.1.27` | `db3a1f0c8bc24945a4d195ba199d83f27e650ffdfc0c32e6b8362c314f14d553` | 407,748,877 B |
| Linux x86-64 | Strata Control 0.1.65, only `python/` | [Linux Control digest](#strata-on-linux-with-an-nvidia-card) | 94,518,092 B |
| Windows x64 | `basalt-v0.5.5-windows-x64.zip` | `6302711b30d934aaa6b9bdde6250a34ae1f4a4dcc8b247da7993d353193b71fe` | 67,547,512 B |
| Windows x64 | CUDA 13.5 runtime DLLs | `c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba` | 426,314,199 B |
| Windows x64 | Strata Control 0.1.65, only `python/` | [Windows Control digest](#strata-on-windows-with-an-nvidia-card) | 67,721,651 B |
| Both | `pypdf-7.0.1-py3-none-any.whl` | `6131b764b046282357037309e7ef2a1b7679d4a5c53eed3db2bfbf7c673ddc2b` | 416,136 B |

The downloads add up to 574,305,754 bytes on Linux and 561,999,498 on Windows. Both release archives
hold a top folder of their own name with `bin/` (`basalt`, `basalt-bench`, `basalt-probe`,
`basalt-vision`), `serve/`, `tools/`, `data/` and `requirements.txt`; each is unpacked with one
component stripped, at the runtime root. The Python is unpacked as `python/` beside `bin/`, the way
the Strata recipe carries its own CPython; `pypdf` is unpacked into that Python's `site-packages`
(`python/lib/python3.12/site-packages` on Linux, `python/Lib/site-packages` on Windows), because the
server imports it lazily to read a PDF (`serve/api/documents.py`) and answers "this server cannot read
PDF documents" without it, and the makers' `requirements.txt` pins `pypdf==7.0.1`. The release's
server looks for a `.venv` at the top of its
own tree and takes `--python <path>` for any other interpreter, and this product cannot rename a
folder it unpacked, so the launch names `python/bin/python3` (`python\python.exe` on Windows) to the
server; see [Basalt models](configuration.md#basalt-models).

Both recipes check for the server and vision executables, the interpreter, `requirements.txt`,
`serve/server.py`, `tools/model_file.py`, the Flash-Next expert profile
the three expert profiles `qwen4exp-48x512.prof`, `hy4flash-42x512.prof` and
`inkling2-24x128.prof` under `data/profiles/`, the CUDA libraries and the installed `pypdf` package.
The interpreter check imports `numpy, jinja2, regex, yaml, psutil, PIL, pypdf`. The Control
interpreter supplies Pillow 13.0.0. Basalt's upstream requirements pin Pillow 12.3.0.

**GPU and driver.** The managed archives require a primary NVIDIA Blackwell GPU with compute
capability 12.0. A standalone RTX 4090 (8.9) is incompatible on both operating systems. Upstream
supports an Ada peer with a custom `PEER_ADA` build. The released Linux and Windows binaries
were built with that option disabled. For CUDA 13.0.2, upstream specifies Linux driver
580.95.05 or newer and the R580 branch or newer on Windows. The install check compares the
driver's first two components against 580.95 on Linux and 580.0 on Windows. The compatible
GPU and driver must belong to the same card. A confirmed GPU mismatch disables install and
adoption in Engines. Unknown hardware and older drivers have separate errors.
[Basalt platform requirements](https://github.com/jesdga95/basalt/blob/v0.5.5/docs/platforms.md)

**The CUDA 13 runtime libraries.** `bin/basalt` is linked against `libcudart.so.13`, `libcublas.so.13`
and `libcublasLt.so.13` on Linux and against the three DLLs on Windows. On Windows the plan unpacks
`cudart64_13.dll`, `cublas64_13.dll` and `cublasLt64_13.dll` from the CUDA 13.5 archive beside
`bin/basalt.exe`, which is how the llama.cpp CUDA 13 plan, Edge0 and PolyStrata carry them; Windows
finds a DLL beside the program first, so the install needs no `PATH`. On Linux the plan unpacks the
three libraries out of NVIDIA's two PyPI wheels (a wheel is a zip file; only the three files are taken,
from `nvidia/cu13/lib/` inside them) into one folder, `cuda/`, beside `bin/`. The engine finds them
because the launch puts that folder in front of the loader's path (`LD_LIBRARY_PATH`, in front of what the
row's `env` states): `bin/basalt` asks for them by a `RUNPATH` into `/usr/local/cuda-13.0`, which the
loader reads only after that variable. Nothing is copied into a system directory, and the PC needs no
CUDA 13 of its own. No CUDA toolkit, compiler or administrator rights are asked for on either system.

## Linux qualification of Strata 0.2.19 and Basalt 0.5.5

On 2026-11-22 the managed CUDA 13 installers ran on Linux with one RTX 5090 (32 GB),
NVIDIA driver 620.73.04, Ryzen 7 9800X3D and approximately 92 GiB of system RAM. On the same
desktop, the IB Strata adapter served the existing Swift 1.5 IQ3_S pack with engine 0.1.65.
Basalt 0.5.5 served the two existing Qwen v2 packs and the published Inkling and Hy4 packs.
Each run used one slot of 262,144 tokens, a synthetic prompt of 10,872–13,334 tokens
(tokenizers differ), and a single streamed response of 11,264 tokens including reasoning.

| Model and engine | KV configuration | Received tokens/s after first token |
| --- | --- | ---: |
| Swift 1.5 IQ3_S, Strata 0.1.65 | INT8, MTP with four draft tokens | 136 |
| Flash-Next NVFP4-DQ6_K, Basalt 0.5.5 | INT8, automatic expert cache | 182 |
| Qwen3.8 27B QUASAR NVFP4, Basalt 0.5.5 | INT8, first 98,304 KV positions in VRAM | 251 |
| Inkling 2 Mini NVFP4-DQ8, Basalt 0.5.5 | FP8 | 439 |
| Hy4-Flash NVFP4, Basalt 0.5.5 | FP8, text only, single GPU | 57 |

On this desktop the 27B pack refused a fully GPU-resident 262K window. The successful setting
was `--kv int8 --kv-resident 98304` with one slot and a 2,048 MiB VRAM reserve. Attention
reads KV over PCIe once the actual request grows beyond the resident positions. The table is one
run per configuration with ordinary desktop activity. It measures this workload and does not
establish a model-quality ranking or native Windows performance.

With a nearly full 262K window, the installed IB gateway served Inkling at 194.8 tokens/s
after a 40 s wait for the first token (247,042 input tokens). Hy4 needed more VRAM for its
growing KV cache. Its automatic placement failed when the engine requested 49,152 positions.
With `--expert-cache 656 --resident-budget-gib 76` and a 2,717 MiB VRAM reserve, Hy4 served
247,057 input tokens at 29.9 output tokens/s after a 70 s wait for the first token. Both
models generated 11,264 tokens and retrieved all five control values in those inputs.

At a configured window of 1,048,576 tokens, full-input runs on this machine gave a different
speed ordering. Flash-Next with INT8 KV and YaRN ×4 accepted 1,033,061 input tokens and
generated 11,264 at 72.0 tokens/s after the first token (194 s to first token). Inkling with
FP8 KV accepted 1,033,044 and generated 11,264 at 20.6 tokens/s (644 s to first token).
Both returned all five control values distributed through their respective prompts. These
figures describe requests near the window limit; choosing 1M and sending a short chat has a
different cost.

The 27B pack with YaRN ×4 and `--kv-resident 98304` also returned all five values in an
11,264-token response to a 1,033,061-token prompt. Its time to first token was 777 s
and its subsequent rate was 2.01 tokens/s. Reading the KV positions beyond the resident
window over PCIe makes this configuration much slower once the history fills.

Swift IQ3_S on Strata 0.1.65 also completed the 1M test with INT8 KV, MTP4, YaRN ×4
and a 3,800 MiB VRAM reserve. It processed 1,033,061 input tokens, returned all five
control values, and generated 11,264 tokens. The first token arrived after 240 s and the
subsequent output rate was 62.4 tokens/s.

Hy4 reached 1,033,043 input tokens with `--expert-cache 328 --resident-budget-gib 77
--vram-reserve-mib 512 --spec 0`, FP8 KV and vision off. Basalt reported a missing
RAM expert after generating 8,449 tokens. The run ended before the required 10,000
output tokens. The verified local Hy4 profile uses 262K and the larger desktop reserve above.

For Swift IQ3_S the MTP setting remains appropriate. Strata Control 0.1.65 classifies Swift
separately from the Flash-Next variants for which it automatically selects DFlash2.
The published RTX 4090 improvements concern upstream's own workloads and GPU. The Linux runs
above do not establish a new ranking for a 4090 with 48 GiB of system memory.

## Update, rollback and removal

The built-in chat test requests a short visible response with thinking disabled
using the backend's request vocabulary. It retains the 128-token output limit.
An empty response fails the test; a reasoning-only response that exhausts the
limit has a separate diagnostic. This request does not change the saved model
profile or the defaults of requests made by other apps.

Each managed install is staged beside the runtime directory, validated, then
published into a version-specific folder. Existing versions and registrations
remain available for rollback. An engine built from source on Linux loads the CUDA libraries of the
toolkit it was built with: if that toolkit is removed or replaced by another major version, the engine no longer
starts, and "Repair" on its row builds it again; the toolkit has to stay installed. None of the
three has a release feed, so an update is a new pin in a new version of the app; "Update" then builds it
into its own folder and keeps the old one for "Roll back". The active model is not stopped for an install
or update. Removing a registration leaves files in place; deleting managed
runtime files is a separate choice. Adopted runtimes cannot be deleted by
Inference Brain.
