# Qualifying an engine build

How a new build of an engine, or a new engine, gets into the product. The rule: **measure it on its own
first, integrate it only when the measurement confirms the claim.** A release note, a README benchmark or a
forum post is a claim, not evidence.

## 1. Install it on its own

- In a scratch directory outside the product's data root and outside the repository, never over a build the
  product registered.
- A prebuilt archive: check its SHA-256 against the digest the host publishes (GitHub's release API gives every
  asset a `digest`). A source build: record the commit.
- Nothing the product runs changes: the daemon keeps its model, or the GPU is taken with a lease
  (`POST /lease`, [control API](../control-api.md#gpu-leases)) so a request cannot wake a model mid-run.

## 2. Measure it against the build the product pins

- The same models (the shipped candidates of `pairs/candidates.toml`, their SHA-256 checked), the same
  placements the recommendation chooses between: every layer on the card, the card at a working depth of 16k
  tokens, the experts of a mixture of experts in system memory, the processor alone.
- The same tool and method for both builds (for llama.cpp: `llama-bench -fa on -p 512 -n 128`, `-d 16384` for
  the depth, `-ncmoe 99` for the experts, `-ngl 0` with no card visible for the processor), with the CPU quiet.
- Record decode and prefill for each row, the hardware, both build revisions and the method.

## 3. Decide

Integrate when, on the placements the claim is about:

- it is faster by more than run-to-run noise (a few percent) **and** slower nowhere by more than that;
- or it fixes a defect or adds a capability the product needs, with no regression;
- and it still fits the product's contract: the archive layout the installer and the build checks expect, the
  `--version` shape the version read parses, health, metrics, cancellation, the prompt cache where the engine
  has one.

A build that wins only on a placement the product never chooses is not worth a pin move.

## 4. Integrate

- **A new build of a known engine:** move the pin (for llama.cpp `LLAMA_RELEASE` and the checksum of every
  asset in `src/product/recipes.rs`), and ship the new figures as measured recipes in `pairs/measured/`.
- **A new engine:** a backend kind with its adapter under `src/backends/`, its capabilities in
  `BackendKind::capabilities()`, an install recipe, the docs the [table in AGENTS.md](../../AGENTS.md) names,
  and its measured figures.
- **The candidates on another card:** the shipped method as one run — the files a card can hold, the
  card's own facts, the same `llama-bench` flags — is
  [Measuring the candidates on your hardware](../development.md#measuring-the-candidates-on-your-hardware);
  it writes the `pairs/measured/` files, and the contribution is those files plus the hardware words.

## Example: llama.cpp b11574 → b11960 (2026-11)

llama.cpp's stable release v0.8.0 names build b11960. On an RTX 5090 with a Ryzen 7 9800X3D (five candidates,
`llama-bench` as above): card decode +1.6 to +3.9 %, prefill +1 to +6 %, processor and experts in memory within
±1 %; the archive layout and the `--version` shape unchanged. The pin moved.

## Example: ik_llama.cpp, not integrated (2026-11)

A llama.cpp fork that aims at the processor and at the experts of a mixture of experts in system memory. Built from
source (CUDA, sm_120) and measured against llama.cpp b11960 with the same models and placements on an RTX 5090 with a
Ryzen 7 9800X3D. The figures: decode equal or slower everywhere (−0.4 to −20 %), prompt processing on the card slower
(−12 to −60 %), prompt processing with the experts in system memory faster (+49 to +56 % at a 2048-token batch, both
engines). It ships no prebuilt releases, so a recipe would have to build it. Not integrated; the measurement also
showed that llama.cpp itself reads prompts about three times faster in that placement with a 2048-token batch, which
the recommendation now uses.
