# Product

<!-- impeccable:product-schema 1 -->

## Platform

Native desktop: Linux and Windows. Windows includes a native GUI and native supervisor/control core. Mobile platforms are not in scope.

## Stack

No end-user development toolchain is required by release packages. The implementation is Rust (daemon, command line and the Tauri desktop shell) with a TypeScript front end; see docs/architecture.md.

## Users

People running local LLMs on their own computer who want to install, configure and operate supported inference backends without terminal or hand-edited configuration workflows.

## Product Purpose

Set up or adopt local inference runtimes, register models, verify compatibility, and operate them through one GUI. The first useful outcome is a serving local model with a usable client address and a successful response.

## Operating Context

Existing installations and weights can be large and must stay in place. Setup may require downloads and runtime-specific prerequisites. Users need visible progress, cancellation, recovery and a clear distinction between installed, loading and serving states.

## Capabilities and Constraints

The existing adapters are llama.cpp, vLLM, NInfer, FreeToken, Strata, PolyStrata, Edge0 and Basalt. Preserve readiness, ownership, cache, hibernation and GPU lease contracts. An external backend's Windows route is qualified separately; a Windows GUI around a Linux-only supervisor is insufficient. A person's existing installations and models are adopted in place, never moved or taken over without asking. See docs/requirements.md for authoritative requirement IDs and acceptance.

## Brand Commitments

Inference Brain; public namespaces use inference-brain and INFERENCE_BRAIN. Native operating controls, accessible states and a restrained premium finish are the requested product direction. No invented throughput, compatibility or qualification claims.

## Product Principles

- Every supported setup/configuration flow is available through the GUI.
- One shared product implementation drives graphical and additional control surfaces.
- Adopt existing resources without moving, duplicating or taking unauthorized ownership.
- Reflect observed state and version-scoped capabilities rather than promises.

## Accessibility and Inclusion

Keyboard operation, visible focus, readable scaling, descriptive labels and states conveyed beyond color. Native Windows and Linux execution are separate qualification requirements.
