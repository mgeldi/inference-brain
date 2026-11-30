# What Inference Brain is and what it needs

Inference Brain runs AI language models on your own PC, without a cloud. It does three things for
you:

- It **looks at your PC** (graphics card, memory, disk) and recommends a model with an engine that
  suits it.
- It **installs** that engine and **downloads** the model with one button.
- It gives every model **one address** that apps can use, as they would use the OpenAI service. An
  app names the model it wants; Inference Brain starts that model if another one is running.

Inference Brain does not compute the answers itself. An **engine** does that: a separate program
that loads the model onto the graphics card and answers. Inference Brain installs engines, starts
and stops them, and passes each request to the right one.

![The setup recommends a model and an engine for this PC](../../images/setup-recommendation.png)

## What your PC needs

There is no fixed minimum. The setup reads your PC and only recommends what fits. As a guide:

- **Windows 11, 64-bit (x86-64).** Not yet tried on Windows 10. Linux is supported by the code, but no Linux package of
  this version has been checked yet.
- **A graphics card.** Every engine except llama.cpp needs an NVIDIA card with a current driver.
  llama.cpp also runs on AMD cards (Vulkan; the ROCm build is offered but untested) and, much
  slower, on the processor alone. On Windows the setup only recognises NVIDIA cards so far.
- **Memory (RAM).** Small models need little. The very large models that Strata runs keep most of
  the model in system memory, so there RAM matters as much as the card.
- **Disk space.** Models are large files: a few gigabytes for small ones, 78 GB for the largest
  Strata model the setup offers, about 98 GB for the Edge0 model folder. Some engines are large
  too: vLLM and FreeToken on Windows bring their own Python and CUDA libraries (several gigabytes).
  The setup leaves out a model that needs more free disk space than there is.
- **An internet connection** for the first setup: engines come from their publishers' release
  pages, models from Hugging Face. After that, models run offline.

The recommendation says which kind of PC gets which kind of model: no graphics card gets small
models on the processor, a large NVIDIA card with plenty of RAM gets large models on Strata. The
details are in [what kind of PC gets what](../../operation.md#what-kind-of-pc-gets-what).

## The engines

You do not have to pick one: the setup chooses. The Engines screen lists them all.

| Engine | Good for | Runs on | Models it reads | One-button models in the setup |
| --- | --- | --- | --- | --- |
| llama.cpp | Almost every model, on the card, the processor or both | Any PC: NVIDIA (CUDA), AMD and others (Vulkan), or the processor | GGUF files | Yes, many sizes |
| Strata | Very large mixture-of-experts (MoE) models, with the experts in system memory | NVIDIA | A GGUF file of a Qwen3.8 Flash Next model; the app prepares its pack when it is added | Yes (the Swift 1.5 and Flash Next models) |
| PolyStrata | MoE models in a single file, a Strata variant | NVIDIA | A single GGUF file plus its tokenizer | No; add a file yourself |
| Edge0 | Edge0's own 145B and 120B MoE models | NVIDIA | The released Edge0 model folder | Yes (Edge0 145B) |
| Basalt | Dense and mixture-of-experts models, with expert offload to system RAM | NVIDIA Blackwell (compute capability 12.0) | One `.basalt` file with the model and its supported features | Qwen3.8 pairs in setup. Gemma 4 and ERNIE packs under “Models by engine release” in the Hugging Face panel. |
| NInfer | Its own model format, fast on one card | NVIDIA; the Windows port and the Linux build target the RTX 5090 | `.ninfer` files (format version 3) | No; add a file yourself |
| vLLM | Many requests at the same time | NVIDIA only | A Hugging Face model folder | Yes (a small Qwen3 model) |
| FreeToken | Small, frugal models | NVIDIA | A model folder or supported GGUF file | Yes (a small Qwen3 model) |

"One-button models" are the ones the setup can download and start by itself on a PC they suit.
Every engine can also run a model file you bring yourself, as long as it is in the format the
engine reads: see [adding models](adding-models.md).

Engines and models are not part of the installer. Each comes from its publisher and keeps its own
licence. The app shows a model's licence before the download and does not download a model whose
page records none.

## One model at a time

One graphics card runs one model at a time. When an app asks for another model, Inference Brain
lets running answers finish, stops the old engine and starts the new one. That takes tens of
seconds. [Load, stop, switch, sleep and wake](running-models.md) explains this.

Next: [install on Windows](install-windows.md).
