# Settings

"Settings" (under "Advanced" in the sidebar) has two views. **Simple** shows the everyday
sections. **Expert** adds three more and shows, beside each setting, the name it has in the
configuration file. Switch with the tabs "Simple" and "Expert" at the top right; the "Detail level"
in the menu at the top left of the sidebar is the same switch and also applies to the model pages.

A setting with "Restart needed" applies after the background service restarts; "At next model
start" applies the next time a model starts.

## Simple view

### General

- **Language**: "Automatic" (follows Windows), "English" or "Deutsch". Applies to the window and the
  notification-area icon.
- **Start at login**: starts Inference Brain in the notification area when you log in to Windows,
  without opening a window. The model loads at the first request.
- **Load the last model at once**: loads the model you used last as soon as the app starts,
  instead of waiting for a request. It then takes GPU memory at once.
- **Default model**: loads when no model has been chosen yet.
- **Fallback model**: loads when a model is stopped or a start fails. "None" for none.
- **Models folder**: where model files without a full path are looked up. "Change…" picks another
  folder; models whose files are not in the new folder then show as "Not on this PC".
- **Export the model list**: "Export…" writes your list of models, engines and presets as a file,
  without paths, keys or passwords, to share or keep.
- **Version**: the installed version. "Check for updates" asks for the newest one now; "Update" installs
  it ([Update](install-windows.md#update)).
- **Look for updates automatically**: asks GitHub once a day and tells you when there is a new version.
  Nothing is installed without your click.

### Appearance

"Light or dark" ("System" follows Windows) and "Size" ("Compact", "Standard", "Large"), which scales
the whole window at once.

### Connection

- **Address**: the address for apps, with "Copy address".
- **Key**: "Show key", "Copy key". **"Generate new …"** makes a new key: every app with the old one
  is locked out until you give it the new one. The background service may keep checking the old
  key until it restarts; "Restart now" does that (and stops the running model).
- **Key required**: whether apps must send the key. This is fixed when the background service
  starts; Expert shows where it is set.
- **Reachable from the home network**: whether other devices can reach the address. It is "No" by
  default: only this PC reaches it.
- **Stop the service**: stops the background service and every model. Apps lose their connection
  until you start it again (from the Start screen, or by opening the app).

### Sleep and memory

- **Save memory when switching**: before a switch or a GPU loan the conversation is saved and
  brought back afterwards, so the model answers without reading everything again. Works with
  engines that can save their state (llama.cpp, Strata).
- **Sleep when idle**, with **Idle time before sleeping**: frees the graphics memory when nobody
  asks. The next request wakes the model; loading still takes a while. The line under it says how
  the running model sleeps (some engines unload and forget the conversation).
- **Saved conversations**: how many are kept ("At most") and how much disk space they may use.
- **Folder**: where saved conversations are kept.

### GPU lending

Which apps have borrowed the graphics card right now ("Lent now"). Another program on this PC can
ask Inference Brain for the card; the model then steps aside and comes back when the loan ends.

### Energy

The electricity price ("Set price", "Change price"), used for the costs on the Activity and Energy
pages.

### Credentials

- **Hugging Face**: a token, only needed for gated models. It is kept in the Windows Credential
  Manager, never in a file, and never shown here. "Set value …", "Remove …".
- **Another source**: a named secret a model can refer to.

### API

For programs that talk to Inference Brain:

- **OpenAI address**: the base URL, with "Copy base URL". It stays the same across a model switch.
- **The two routes** an app needs: `GET /v1/models` (the names a client may send) and
  `POST /v1/chat/completions` (the chat request).
- **Key**: the API key, with "Show key" and "Copy key".
- **Copy and run**: "A chat request" and "A Python client", filled in with your address and model.
  The key is never in an example.

In Expert this section adds what the `model` field does, the control socket and its routes, "The
status over the socket" as one more example, and where the full reference is. See
[connect an app](connect-apps.md) and [for agents](../../integrations/for-agents.md).

### Diagnostics

- **Diagnostic package**: **"Create package …"** writes one ZIP file for a bug report into a folder
  you choose. It is never uploaded. You can tick "Include the request history" and "Include the
  logs". Known secrets are removed, but logs can still hold private text: look through the package
  before you share it. See [troubleshooting](troubleshooting.md#make-a-diagnostic-package).
- **Check configuration**: "Check" reads the configuration and tests it without loading a model.
  "Check every model strictly" checks each model too. A model whose file is gone can be archived
  from here.

## Expert view

Expert adds:

- **Gateway** (the public port in front of the engines): the **Port** (8081 by default; changing it
  disconnects connected apps), the **Minimum run time before a switch**, the **Switches per minute**
  (0 means no limit) and the **Largest request**.
- **Approval sidecar**: a second, small model beside the main one, for example to check actions. It
  starts and stops with the main model.
- **Hooks before start**: calls to another program on this PC that holds the graphics card, sent
  before a model starts so that it can let go.

The Expert view of the other sections shows the configuration name of each setting and a few more
details, such as where "Key required" is set.
