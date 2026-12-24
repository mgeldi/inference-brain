# The Start screen

"Start" is the first entry in the sidebar. It shows the model that runs, how fast it answers, the
memory it uses, and the values your apps need.

![The Start screen with a running model](../../images/home-running-model.png)

## The sidebar

The sidebar holds the two everyday screens, "Start" and "Models", and under "Advanced" the screens
"Roles", "Engines", "Activity", "Energy" and "Settings". At its foot:

- a **memory meter** for the GPU and the system memory (RAM). "Tight: only … free" warns that little
  is left;
- the **current model** card with its state; a click opens Start.

The menu at the top left of the sidebar holds the theme, the contrast, the language ("Automatic",
"English", "Deutsch"), the "Detail level" ("Simple" or "Expert"), "Open logs", "Open terminal
dashboard", "Hide window" and "Quit Inference Brain". The search field below it ("Search models",
Ctrl K) finds models, pages and actions.

## The head: the model and its buttons

At the top is the model that runs, with its state:

| State | Meaning |
| --- | --- |
| Ready | The model answers. |
| Loading | The model is being loaded onto the card. |
| Restoring memory | The model is up and gets its saved conversation back. |
| Sleeping | The model was unloaded to free the card; the next request wakes it. |
| GPU lent | Another app borrowed the graphics card. |
| Stopped / Not loaded | No model runs. |
| Failed | The model stopped unexpectedly or did not start. "Why?" and "Open logs" say more. |

The buttons change with the state: "Start model", "Switch model", "Wake model", "Cancel",
"Take GPU back", "Try again". "More actions" holds "Stop model", "Restart model", "Switch to the
fallback model" and "Open logs".

Under the head, the strip of the running model shows its memory (context), **Tokens/s** (answer
speed), the number of requests in the last hour and **First token** (how long until the answer
starts). "not reported" means the engine does not tell this figure.

## Connect

The "Connect" card holds the three values every OpenAI-compatible app needs:

- **Address**: for example `http://127.0.0.1:8081/v1`. "Copy address".
- **Model**: the name an app sends. "+N" means the model also answers to other names; hover to see
  them. "Copy model name".
- **Key**: hidden; "Show key" shows it for a moment, "Copy key" copies it.

The values are fixed before a model runs, so you can set up apps at any time. The line below the
card says when the model will answer: for example "The model sleeps to free the GPU. The first
request wakes it, which takes a moment."

**Test message**: "Test" sends one short message to the address and shows the answer. Nothing is
saved. "Your own text …" lets you type your own.

More: [connect an app](connect-apps.md).

## Answer speed

"Answer speed (decoding)" draws how many tokens per second the model wrote, over "5 min" or "1 h":
"Average", "Peak", "Measured requests" and the prompt speed. "Show as table" shows the numbers. The graph moves on by itself: a dot is a finished
request, the line is the trend, and while a request runs, "Reading the prompt" or "Now" and the end of the line show
its speed. It is the same graph as in [Activity](activity.md). An
engine that reports no speed (FreeToken, for example) shows "This engine reports no speed" and the
requests Inference Brain counted itself instead.

## Memory

The "Memory" card shows where the model sits:

- **GPU memory**: used of the card's total. The bar's colours: "Model" (the loaded model's share),
  "Other apps" (the rest of Windows and your programs), "In use" (when the share cannot be told
  apart), and a lent part during a GPU loan.
- **System memory**: what the model's processes hold in RAM: the engine, its cache and the weights
  that do not fit on the card.
- **On disk, streamed** / **On disk, read when needed**: weights that stay on the disk and are read
  when needed. Fast disks matter here. "nothing – all of it is in GPU and system memory" when
  nothing is on disk.
- **Memory in use**: how much of the model's memory (context) the conversation has filled, the
  highest level since the model was loaded.

On Windows the graphics driver does not report how much memory each program uses. Inference Brain
still shows the loaded model's share: it measures how much the card's free memory dropped while the
model loaded, and falls back to its own estimate where it cannot.

More: [load, stop, switch, sleep and wake](running-models.md#what-the-memory-bars-show).

## GPU lease and Recent

"GPU lease" shows whether another app borrowed the graphics card. While it is lent, the model
steps aside; when the loan ends it loads again and gets its memory back. "Take GPU back" ends the
loan at once (the other app may lose its work).

"Recent" lists what happened: started, stopped, put to sleep, switched, lent. "Show all" opens
[Activity](activity.md).

## When the background service does not answer

Inference Brain runs a background service (daemon) that does the work; the window only shows it.
If it stops answering, a banner says "The background service (daemon) is not answering", with
"Try again" and "Open logs". If you stopped it on purpose (Settings, Connection, "Stop the
service"), the Start screen says so and offers to start it again.
