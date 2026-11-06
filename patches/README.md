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

## Publication boundary

External license and attribution review is pending before public release.
Original patch mail headers contain author metadata and must be reviewed for
publication. Preserving a patch does not grant permission to relicense it or
establish compatibility with every future backend revision.
