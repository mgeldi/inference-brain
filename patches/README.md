# External runtime compatibility patches

These patches modify external backends. They are preserved with their
provenance, separate from Inference Brain's product source. The llama.cpp patch
is no longer byte-original: its identifiers were neutralised and its hunks are
unchanged. All of them are version-scoped compatibility material, not dependencies
applied automatically during setup.

| Directory | External target | Purpose |
| --- | --- | --- |
| `llama-cpp-slot-checkpoints/` | A compatible llama.cpp-derived server tree | Preserve recurrent context checkpoints beside saved slot state |
| `ninfer/` | [NInfer](https://github.com/Neroued/ninfer) | Linux same-port handoff and an explicit CUDA BF16 include |
| `freetoken/` | [FreeToken](https://github.com/FlashML-org/FreeToken) | Cumulative request timing and correctly paired completed prefill work |

Inspect the selected backend revision before applying a patch. Upstream may
already contain an equivalent change or may have changed the affected code.
Use `git apply --check` in that external checkout, apply only needed changes,
and rebuild the appropriate runtime. Qualification belongs to that backend's
own build/test process. Inference Brain's fixture checks do not qualify a
patched native runtime.

## llama.cpp checkpoint preservation

The llama-derived patch supplements slot state with checkpoint sidecars needed
for recurrent/hybrid prefix reuse. Without equivalent backend support, a
restored slot can accept matching prompt metadata yet process the full prompt
again. Successful SAVE/RESTORE replies therefore do not prove reuse.

The patch was written against llama.cpp `tools/server/server-context.cpp`,
blob `fe068d3e9`. Its `SLOT_CKPT` identifiers belong to the patch alone and are
not Inference Brain runtime configuration. Match the patch to the actual server
tree and inspect whether a newer backend already exports the required state
before relying on it.

## NInfer and FreeToken

The NInfer socket patch sets `SO_REUSEADDR` for fast supervised port handoff.
The CUDA include patch supplies the BF16 declaration used by a particular
kernel compilation path. Neither patch adds model-format support.

Apply the two FreeToken timing patches in order when the selected revision lacks
equivalent support. They add cumulative timing/work fields consumed by the
telemetry adapter; existing rates and counts remain useful without them, but
missing cumulative fields cannot support the same completed-work averages.

## Licences and attribution

A patch changes files of its upstream project and is a derivative of them, so each patch is
offered under the licence of the upstream project it changes. The changes the patches add are
the work of Inference Brain's contributors and are additionally offered under this project's own
terms, Apache-2.0 OR MIT ([LICENSE-APACHE](../LICENSE-APACHE), [LICENSE-MIT](../LICENSE-MIT)).
Every upstream below is under a permissive licence.

| Directory | Upstream project | Upstream licence | The patch is offered under |
| --- | --- | --- | --- |
| `llama-cpp-slot-checkpoints/` | [llama.cpp](https://github.com/ggml-org/llama.cpp), `tools/server/server-context.cpp` | MIT, Copyright (c) 2023-2026 The ggml authors | MIT (upstream); the added lines also Apache-2.0 OR MIT |
| `ninfer/` | [NInfer](https://github.com/Neroued/ninfer) | Apache-2.0 | Apache-2.0 (upstream); the added lines also Apache-2.0 OR MIT |
| `freetoken/` | [FreeToken](https://github.com/FlashML-org/FreeToken) | Apache-2.0 | Apache-2.0 (upstream); the added lines also Apache-2.0 OR MIT |

The context lines of each hunk are the upstream authors' code, quoted from the revision the
patch was made against; they remain under the upstream licence and copyright. The licence
texts are those of the upstream repositories (`LICENSE` at their root); a patched build is
distributed under the upstream project's own licence, with its notices. The licence of a
derivative tree (a llama.cpp fork the slot patch is applied to) is that tree's own.

The FreeToken patches keep their `git format-patch` mail headers, which name the author by a
GitHub no-reply address. A patch is version-scoped: preserving it does not establish
compatibility with every future revision of its upstream.
