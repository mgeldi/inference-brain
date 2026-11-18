# Backend catalog examples

The root catalog demonstrates llama.cpp. These optional catalogs describe the
other adapters, and the schema 2 form of a catalog, without weights, runtime
installation, or hardware tuning:

| File | Required external input |
| --- | --- |
| [vllm.models.toml](vllm.models.toml) | Installed vLLM executable and a supported local model directory |
| [ninfer.models.toml](ninfer.models.toml) | Installed `ninfer-serve` and its compatible model artifact |
| [freetoken.models.toml](freetoken.models.toml) | FreeToken virtualenv Python and a supported model directory |
| [strata.models.toml](strata.models.toml) | Python, compatible Strata checkout/engine, GGUF, prepared pack and MTP artifacts |
| [edge0.models.toml](edge0.models.toml) | `edge0-infer` with its `edge0-strata` folder (the Windows release or a source build) and a released Edge0 model folder |
| [basalt.models.toml](basalt.models.toml) | Installed `basalt` (the release archive's `bin/`, with the `python/` of its `requirements.txt` beside it) on an NVIDIA Blackwell card, and a published `.basalt` pack, which is the whole model |
| [schema-v2.models.toml](schema-v2.models.toml) | Installed `llama-server` and a GGUF; shows `schema = 2` and a row's `[models.profile]` table instead of a hand-multiplied `context` |

Copy the chosen example to your working catalog, then edit it for your model:

```bash
cp examples/vllm.models.toml inference-brain.models.toml
```

Paths in each example assume it is copied to the checkout root. Relative paths
always resolve beside the selected catalog, regardless of the shell's working
directory. Keep a private overlay beside it. The overlay can refer only to
runtime IDs declared in that catalog, so replace the starter `llama-cpp` overlay
entry when choosing a different backend:

```toml
[settings]
model_dir = "models"

[backends.vllm]
program = "runtimes/vllm/bin/vllm"
```

For FreeToken, `program` must be its virtualenv's Python interpreter. For Strata
and PolyStrata, set both `program` and `runtime_dir` in the runtime's
`[backends.<runtime-id>]` entry (`[backends.strata]` in the Strata example;
PolyStrata has no example catalog, see [configuration](../docs/configuration.md)).
Machine-specific absolute paths belong only in the ignored overlay.

Run `./start-inference-brain.sh --doctor` after adapting the catalog and local
paths. `--doctor --inventory` is useful while artifacts are not installed.
Backend-specific launch arguments belong in the model's `args`, not in a
`/switch` body. Context values are illustrative; choose limits supported by
your actual model, backend, and memory budget.

vLLM may alternatively use `model_ref = "organization/model"`; resolution and
possible downloading then belong to vLLM. These examples use local artifacts
so ordinary setup has no implied weight download.
