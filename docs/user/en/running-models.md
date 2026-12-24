# Load, stop, switch, sleep and wake

One graphics card runs one model at a time. This page shows how to start, stop and change it, and
what the memory figures mean.

## Start (load) a model

- **Models**: "Load" on a model's card when none runs.
- **Start**: "Start model" in the head.
- **A model's page**: "Start".
- **The notification-area icon**: "Start model", or a model under "Model".
- **An app**: the first request can start a sleeping or unloaded model. With routing set to
  `route`, the request can also start a different model by naming it.

Loading takes from a few seconds to a few minutes, depending on the model's size and where it sits.
The state shows "Loading", then "Ready".

If the memory check before the start finds that the model does not fit, a dialog opens instead:
see [troubleshooting](troubleshooting.md#a-model-does-not-fit).

## Stop (unload) a model

- **Start**: "More actions", "Stop model".
- **A model's page**: "Unload".
- **The icon's menu**: "Stop model".

Stopping frees the graphics card and prepares the model for a cold start on the next request.
With a "Fallback model" set in Settings, "More actions" on Start also offers "Switch to the
fallback model".

The quickest way is **"Unload"** at the foot of the sidebar.

## Pause: load nothing

To keep the graphics card free, press **"Pause"** at the foot of the sidebar, or tick **"Pause model
loading"** in the icon's menu. Both are the same switch: the loaded model is unloaded, and starts,
wakes and switches are blocked until you turn it off. An answer that is running is cut off. The pause
also ends when the background service restarts.

A program that asks for a model during the pause is turned away, and a notification names the program
as it calls itself. There is at most one every five minutes.

## Switch to another model

- **Models**: "Switch" on the model's card.
- **Start**: "Switch model".
- **A model's page**: "Switch to this model".
- **An app**: with routing set to `route`, a request that names another model switches.

A switch lets the answers that are running finish, stops the old engine, starts the new one, and
then answers the request. It takes tens of seconds, so avoid apps that name a different model in
every request. Some limits keep the card from switching back and forth: a model that became ready
less than 30 seconds ago and is busy is not switched away, and at most 6 switches start per minute.
An app is told to wait and try again in those cases.

## Sleep and wake

A sleeping model was unloaded to free the graphics card, but Inference Brain remembers it: the
next request **wakes** it, which takes as long as a load. "Wake model" on Start (or in the icon's
menu) wakes it by hand.

A model goes to sleep:

- when **"Sleep when idle"** is on in Settings, "Sleep and memory", after the idle time you set
  there (off in a new install);
- when Windows starts and Inference Brain starts at login: the model waits asleep and loads at the
  first request (unless "Load the last model at once" is on);
- while another app has **borrowed the graphics card** (state "GPU lent"). The model comes back by
  itself when the loan ends; "Take GPU back" ends the loan at once.

With **"Save memory when switching"** on, the conversation is saved before a sleep, a switch or a
loan and brought back afterwards ("Restoring memory"), so the model can go on without reading the
whole conversation again. This works with llama.cpp and Strata. Other engines start fresh.

When you **quit** Inference Brain, the model's memory is saved first where the engine can do it,
which can take a few minutes. "Force stop" ends everything at once and loses what was not saved.

## What the memory bars show

Inference Brain shows memory in four places. They answer different questions:

| Where | What it shows |
| --- | --- |
| Sidebar, at the bottom | The whole graphics card (GPU) and system memory (RAM) right now. "Tight: only … free" warns that little is left. |
| Start, "Memory" card | The same, split up: the loaded model's share ("Model"), "Other apps", and during a loan the lent part; the model's part in system memory; what is read from disk; and how much of the model's memory (context) the conversation fills ("Memory in use"). |
| Models, the bar of each model | An estimate before the start: how much of this model would sit on the card, in system memory, or not fit, at the memory set for it. All bars use one scale; the mark is the card's limit. |
| A model's page, "Memory" estimate | The same estimate in detail (model, memory, engine, other programs), with "Ways out" when it does not fit. |

Two words to keep apart:

- **GPU memory** (graphics memory, VRAM) and **system memory** (RAM) are hardware.
- **Memory (context)** on a model's page is how much text the model keeps in view. More of it
  needs more GPU memory.

The model's part counts what the engine holds: its weights, its context cache and the engine
itself. On Windows the driver does not report this per program, so Inference Brain measures how much
free memory the load took, checked against its own estimate.

The figures on the Models screen and the model page are **estimates**. The ones on Start are
**measured**. When they differ, the measured ones are right.
