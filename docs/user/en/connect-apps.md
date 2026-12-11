# Connect an app

Any app that can talk to an "OpenAI-compatible" server can use the models in Inference Brain: chat
apps, editor plugins, coding agents, your own scripts. It needs three values.

## The three values

You find them on **Start**, in the "Connect" card, and in Settings, "Connection" and "API".

| Value | Example | Where to copy it |
| --- | --- | --- |
| Address (base URL) | `http://127.0.0.1:8081/v1` | Start: "Copy address" |
| Key (API key) | a long random text | Start: "Show key" / "Copy key" |
| Model | `strata-swift-1-5-iq3-s` | Start: "Copy model name" |

In the app, look for a provider called "OpenAI-compatible", "Custom OpenAI" or similar, and enter:

- **Base URL / API base / Endpoint**: the address, including `/v1`, with `http://` (not `https://`).
- **API key**: the key.
- **Model**: the model name.

The address and the key stay the same when you change models and when Inference Brain restarts.
The key only changes when you press "Generate new …" in Settings, "Connection".

Treat the key like a password: do not paste it into chats, screenshots or files you share. A
terminal can also print it: `& "$env:LOCALAPPDATA\Inference Brain\ib.exe" gateway token` in
PowerShell.

## Model names

An app names the model it wants in each request. Inference Brain accepts:

- the model's **key**, the name shown under "Model" on Start (for example `strata-swift-1-5-iq3-s`);
- its other names: "+N" beside the model name lists them (hover over it);
- a **role** name you defined under "Roles" (for example `coder`), which points to a model.

If the app sends **no model name**, the running or parked model answers. The default routing mode
(`route`) switches to another named model and returns the model list for an unknown name.
With `fixed`, requests for other models are refused. With `loaded`, the running or parked model
answers for every name. The **"On a request"** column on **"Roles"** shows the effect of the active
routing mode and whether the role can start a model. See [running models](running-models.md) for
the loading pause.

Apps that read the model list (`GET /v1/models`) see every model with its name, whether it is
loaded (`loaded`) and its memory in tokens (`context_length`).

## Try it

**In the app itself:** Start, "Test message", "Test".

**In PowerShell** (Windows), with the key in a variable first:

```powershell
$env:IB_KEY = & "$env:LOCALAPPDATA\Inference Brain\ib.exe" gateway token
Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:8081/v1/chat/completions' `
  -Headers @{ Authorization = "Bearer $env:IB_KEY" } `
  -ContentType 'application/json' `
  -Body '{"model":"strata-swift-1-5-iq3-s","messages":[{"role":"user","content":"Hello"}]}'
```

**With curl** (Linux, macOS, or `curl.exe` on Windows):

```bash
curl -sS http://127.0.0.1:8081/v1/chat/completions \
  -H "Authorization: Bearer $IB_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"model":"strata-swift-1-5-iq3-s","messages":[{"role":"user","content":"Hello"}]}'
```

**In Python** with the `openai` package:

```python
import os
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:8081/v1", api_key=os.environ["IB_KEY"])
answer = client.chat.completions.create(
    model="strata-swift-1-5-iq3-s",
    messages=[{"role": "user", "content": "Hello"}],
)
print(answer.choices[0].message.content)
```

Replace the model name with yours. Settings, "API", under "Copy and run", has the same examples
filled in with your address and model, ready to copy, in the Simple view too.

## Good to know

- **The first answer can take long.** If the model sleeps or another model runs, the first request
  waits for the load: tens of seconds, for very large models a few minutes. Set the app's timeout
  generously.
- **What works beyond chat depends on the engine.** Chat completions work with every engine. Tool
  calling, images and other routes depend on the engine and the model.
- **An image needs a model that reads images.** Whether a model does is `vision` in the model list:
  `true` for a model that reads images, `false` for one that does not, and `null` where the engine
  decides by the model. An image sent to a model with `false` is not forwarded: Inference Brain
  answers it with an error of its own, and no other model is started for it. See
  [an app sends an image and gets an error](troubleshooting.md#an-app-sends-an-image-and-gets-an-error).
- **Only this PC.** By default only programs on this PC reach the address. Reaching it from other
  devices on your network is an expert setting (Settings, "Connection", "Reachable from the home
  network" says how it is set).
- **Errors that say "wait"** (the model is switching, the graphics card is lent) come with a time to
  wait; good apps retry by themselves. An error that the model was stopped means someone stopped
  it: start a model in Inference Brain.

## More

- [OpenAI-compatible chat clients](../../integrations/openai-clients.md): the full rules for a
  client.
- [Agent harnesses](../../integrations/agent-harnesses.md): tools that use several models.
- [For agents](../../integrations/for-agents.md): a page for AI coding agents that use Inference
  Brain as their model provider.
