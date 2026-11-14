# Glossary

## Background service

The part of Inference Brain that runs the models and answers apps (also called the daemon). It
keeps running when the window is closed. The window only shows it and sends it your clicks.

## Context

See [memory (context)](#memory-context).

## Engine

The program that loads a model onto the graphics card and computes the answers, for example
llama.cpp or Strata. Inference Brain installs engines, starts and stops them, and passes each
request to the right one. The app also says "build" for one compiled variant of an engine (for
example llama.cpp's CUDA build).

## GGUF

A common file format for language models, read by llama.cpp and the Strata family. Hugging Face
offers many models as GGUF files.

## GPU, graphics card, GPU memory

The graphics card computes the answers fastest. Its own memory (GPU memory, graphics memory, VRAM)
decides how large a model fits. A model that does not fit may keep part of itself in system memory,
which is slower.

## Key

The secret an app sends with every request so that Inference Brain answers it (an API key). It is
kept in the Windows Credential Manager and shown on Start.

## Memory (context)

How much text a model keeps in view at once: your conversation, the files you send and its own
answers, counted in tokens. More memory lets a model work with longer texts, but needs more GPU
memory. Set it on the model's page.

## MoE (mixture of experts)

A kind of model that uses only a part of itself ("experts") for each word. Such models can be very
large and still fast, and engines like Strata keep the experts in system memory.

## MTP

Multi-token prediction: extra "draft layers" in some models that guess the next few tokens ahead.
The engine checks every guess, so the answers stay the same, but they come faster. The presets
"Balanced" and "Speed" use it where the model has it; "Make it faster (load MTP)" downloads the
draft layers of a model that has them.

## Preset

A bundle of engine settings on a model's page: "Quality", "Balanced", "Speed".

## Quant

A smaller version of a model, made by storing its numbers with fewer bits. Names such as `Q8_0`,
`Q4_K_M`, `IQ4_XS` or `IQ3_S` say how: the lower the number, the smaller the file and the
slightly worse the answers. The app picks the quant that fits your PC.

## Reserve

The graphics memory the engine leaves free for Windows and the browser, so that the screen keeps
drawing smoothly while a model fills the card. See
[troubleshooting](troubleshooting.md#the-screen-flickers-or-stutters-while-a-model-runs).

## Role

A name for a job, such as `coder`, that points to a model (and optionally a mode of it). Apps can
send the role as the model name. Set them up under "Roles".

## Sleep, wake

A sleeping model was unloaded to free the graphics card; the next request wakes (loads) it again.

## System memory (RAM)

The PC's main memory. Large models keep the part that does not fit on the card here.

## Token

The unit models read and write in: about three quarters of an English word. Speeds are given in
tokens per second.

## Tokens per second (t/s)

How fast a model writes its answer ("decode", "Answer speed") or reads the prompt ("prompt").
