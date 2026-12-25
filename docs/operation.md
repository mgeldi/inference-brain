# Operation

How Inference Brain runs on a machine: who owns the supervisor, which commands
control it, what readiness and GPU leases mean, and where its files live. Terms
such as launcher, daemon and approval sidecar are defined in [Terms](#terms).

## Desktop app

The desktop app (`inference-brain`, the Tauri shell of the crate `desktop/src-tauri`
around the front end of `desktop/ui`) owns the supervisor the tray app's way. It:

- takes the per-user `app.lock`;
- starts `ib daemon --idle` as its child;
- attaches to a supervisor that already answers on the control socket;
- keeps the GPU empty until a model is selected;
- and shuts the daemon down on Quit.

The webview never talks to the daemon: every call is a typed command of the
shell, and one poller in the library pushes the dashboard to the window.

```bash
pnpm --dir desktop/ui install --store-dir ~/.local/share/pnpm/store
pnpm --dir desktop/ui build
cargo build --locked -p inference-brain-desktop --profile desktop-release --features custom-protocol
```

Closing the window hides it to the tray; only Quit stops the daemon. (A window that
sits beside the tray app, opened from its menu, has no tray of its own and ends when
it closes: see [the window beside the tray app](#the-window-beside-the-tray-app).)

When Windows does not take the tray icon at the start (`Shell_NotifyIcon` timing out,
os error 1460, while Explorer is busy after a sign-in), the start goes on:

- the window opens even for `--autostart` or `--no-window`;
- a notification says so with the system's words;
- closing the window minimises it until the icon exists;
- and the icon is asked again in the background for about four minutes.

A close destroys the webview and ends its web process, so the hidden state holds no
page, and showing the window again — the tray, a second launch — builds a new one on
the page and at the size the last one closed on. The shell's own process stays, with
the WebKit libraries the first window loaded, and so does WebKit's network process.

Measured under a virtual X display, the hidden app is about 165 MB against about
310 MB with the window open and 64 MB for a shell that never built a window
(`--no-window`). The 12 MB of the old tray app is not reached, and the figures of a
real session are not measured (method and table: [Development](development.md),
"Memory in the tray"). The kernel swaps most of the hidden process out when memory
is short.

What a form holds that was not saved is not kept across a close. A one-button setup
runs in the app's own process, so a Quit would end it: while one is under way, the
tray's Quit shows the window and asks first (the model and the bytes it has so far;
"Keep setting up" or "Quit anyway"), and so does the window's own Quit. Files that
came whole stay in the models folder, and "Set up" in the recommendation goes on from
them later; nothing tells of the interrupted setup after the next start.

Quit asks for a shutdown and waits up to 150 seconds, showing the elapsed seconds in
the window, and at the deadline it kills the model groups and a daemon this app
started. The window says that the model's memory is saved first only when a model is
ready, no switch is under way and its catalog row keeps its prompt cache
(`prompt_cache_enabled` of `GET /models`: the setting, the row's consent and a
backend that can save a slot). A model that is still loading, a catalog with the
prompt cache off and a switch in flight are told as the plain stop they are.

**Force stop** cuts a running Quit short, and nothing else does: closing the window
while a Quit runs only hides it again, and the process leaves when the daemon is
gone. A daemon the app only attached to is asked to shut down and waited for; it is
never killed. With `--attach-only` Quit asks the daemon for nothing and the process
leaves at once, and the window shows no stopping state, because no service is
shutting down: that flag never starts, stops or touches a daemon of yours.

The tray icon carries the state of the daemon (idle, loading, ready, sleeping,
lent, error, gone), its tooltip is the status line, and its menu:

- opens the window;
- starts and stops the model;
- switches between the catalog's models;
- takes the GPU back from a lease holder;
- opens the logs folder;
- opens a terminal with the dashboard;
- toggles start at login;
- and quits.

The menu, the status line, the tooltip and the notifications are in English and
German, following the language the window is set to (`auto` is the language of
the session's locale: `LC_ALL`, `LC_MESSAGES`, `LANG`, and on Windows, which
sets none of them, the display language).

The click on the icon, "Open window" and "Quit" are carried out on the thread
that heard them, because none of them can wait. Every other menu click goes to a
thread of its own, so a slow action (taking the GPU back, starting the daemon)
never freezes the window and never stands between a person and their window.
After a click the worker carried out, the whole tray is drawn again, so a check
mark always shows the setting as it stands. The left button opens the window.

On Linux the shell sends its notifications itself, to the desktop's notification service
(`org.freedesktop.Notifications`), named "Inference Brain" with the application identifier
(`io.github.mgeldi.inference-brain`) as the desktop entry. The notification plugin would name the
sender after the executable (`inference-brain`) and give no desktop entry, so a notification
server that looks the sender up by that name could show another installed program's name. The
desktop-entry hint resolves once a desktop entry with that identifier is installed:
`scripts/install-app.sh` installs `io.github.mgeldi.inference-brain.desktop` for the window (the
tray app's own `inference-brain.desktop` launches `ib app`), and on a machine without it a server
falls back to the application name, "Inference Brain". The
connection to the notification service is kept and gives a call 25 seconds to be answered. The other
systems name the sender from the application bundle or its user model id.

The desktop shell keeps a log of its own, `desktop.log`, in the log folder that
the "Logs" entry opens (`log_dir` of `app.toml`, beside the daemon's logs). Every
line the shell says on standard error is appended there too:

- a command the core rejected, written once with its whole sentence, sockets and
  paths included (the window words the same refusal in its own language and
  points to the logs where the sentence is the only explanation);
- a notification that did not go out;
- the render decision;
- a tray that was not updated.

Each line starts with the Unix time in seconds. The file is created private
(0600; one that was there with a wider mode is narrowed), is never written
through a link, and is moved to `desktop.log.1` when it would pass 1 MiB (the
file before that is replaced), so the shell keeps about 2 MiB. One writer never
passes the bound; writers at the same moment can by a few lines, because they do
not wait for the move. A line is cut at 4 KiB and made one line (control
characters become spaces).

A write that fails is said once on standard error and never fails the command;
the lines said before the core has told the folder wait for it. The log carries
no credential value: a credential's value travels only inside a job, and a
command rejected before a job exists is rejected with words that name an action,
a socket, a path or an id.

The daemon an app starts (the desktop window and `ib app` alike) has no terminal,
and a failure of its first moments (a catalog it refuses, a socket path it
cannot bind, a program that does not load) happens before its own log writer
runs. The app therefore takes the daemon's standard error itself and keeps it in
`daemon-start.log` in the same log folder (`log_dir` of `app.toml`). The app
makes the file, not the daemon, because the app always knows the folder, and so
the file also holds a failure that comes before the daemon has read its
arguments or its catalog, a loader error or a panic message.

The stream is a pipe for the start only: the app starts the daemon with
`--release-stderr`, and once the daemon serves it points its own standard error
at the null device, so the pipe closes and the app's reader ends. On Windows
the null device becomes the process's standard-error handle. The handle that
was standard error is left open (but no longer inherited by the daemon's own
children) until the process exits, because closing a handle under a thread that
still holds it can hand that thread's next write to a handle number the system
gave to another object; there the reader ends when the daemon exits.

Nothing the daemon does later waits for its owner to read, and an owner that
dies (a crash, a kill) cannot turn the daemon's next line into a failed write
in the middle of the stop that its death asks for. The daemon's own lines are
written so that a stream that is gone is no failure either. Each start begins a
new file and moves the last one to `daemon-start.log.1` (a retry does not erase
the failure you are looking for), the file is private (0600, never written
through a link) and takes 64 KiB, and the rest is not kept (the file says so at
its end). The stream is read until the daemon closes it, whatever the file does.

When the daemon exits before it answers, the last meaningful line of that
stream becomes the reason of the error (when `ib`'s own `error:` label heads
the last twelve lines, as it does for a multi-line report such as a catalog
that does not parse, that line is the reason, because it is the headline). On
that line:

- escape sequences and control characters are dropped;
- whitespace is collapsed;
- the `error:` label is removed;
- blank lines, lines without a letter or a digit and the trailer of a panic
  (the backtrace hint and frames) are passed over;
- and the line is cut at 300 characters.

The tray app shows that error in its notification, `ib app` prints it as
`error: <text>`, and the window's dialog words it as above. A daemon with
nothing to say is told by its exit status alone.

A daemon that dies **after** it has answered cannot say why on that stream: it gave
it up when it began to serve. It leaves its **last words** in the log folder
instead. A daemon started with `--release-stderr` and a log folder, when it ends
on an error after it served (the error `ib daemon` would print as `error: <text>`,
or a panic on its main thread), writes the headline and the lines of that error to
`daemon-last-words.txt`. One fixed name, replaced as a whole through a temporary
file, private (0600) and at most 4 KiB (a longer text is cut and says so).

Every line goes through the scrubber of the diagnostic package, and the quoted
lines of a parser's report of a source it could not read, which hold what a person
wrote, are left out; the package itself never carries the file. A clean stop
(`ib daemon` asked to stop) writes nothing, and a daemon that serves removes the
file of an earlier run. An error before the daemon serves is a start failure and
is told by `daemon-start.log` (above), not by this file; a panic on any other
thread is not the daemon's last word and is not written.

The app reads the file when it sees the daemon it started gone, only if the file is newer than the
moment it started that daemon, as a regular file (a link is not followed) and at most its first
4 KiB. The first line that says something, cleaned and cut at 300 characters like a start failure's
reason, is the reason: `ib app` prints `error: the Inference Brain daemon exited unexpectedly:
<reason> (exit status: N)`, the tray app adds `Reason: <reason>` to its "Inference Brain stopped"
notification, and the desktop window's notification carries it as well and notes it in
`desktop.log`; the window's own page keeps saying "no daemon". A daemon that left nothing of its
run, one killed by a signal (`signal: 9 (SIGKILL)`) or one that stopped without an error, is told by
its exit status alone. A daemon the app only attached to leaves no handle and no file of ours to
trust, so it is told by its missed pings, with no status or reason.

The desktop window starts a daemon it started itself **again** when that daemon exits with a
failure (killed, crashed): at once the first time, then no sooner than 5 seconds after
the last try, and at most 3 starts within 5 minutes. A daemon that keeps dying is left down, the
window says so once, and its "Start again" stays the way back. A daemon that exits cleanly (a
shutdown someone asked for, from the window, the tray or a terminal) is a stop and is not started
again, nor is a daemon the window only attached to; and nothing is started once a quit has begun.
The daemon it starts parks the model that served last, so the next request loads it again.

A control socket path has to fit the address of a Unix socket: at most 107 bytes on
Linux (`sun_path` is 108 with its NUL; 103 on macOS and the BSDs, 107 on Windows).
A longer one is refused:

- `ib daemon` refuses it before it makes a directory or takes the lock;
- `ib app` and the desktop window refuse it before they start a daemon;
- and each says the length, the limit and where to change the path (`socket` in
  `app.toml`, `--socket`, `INFERENCE_BRAIN_SOCKET`), instead of the bind that
  would fail on it ("path must be shorter than SUN_LEN").

Flags of the shell:

| Flag | Effect |
| --- | --- |
| `--attach-only` | Never start a daemon: attach to one that answers, and say so when none does. It never stops one either: Quit and Force stop end the window and ask the daemon for nothing. The smoke run and the gate start the shell this way. |
| `--autostart` | Started by the session: obey the "Start at login" toggle and leave at once when it is off; when it is on, wait in the tray without opening the window. |
| `--no-window` | No window, the tray only: how a session with no display is exercised. |
| `--app-config PATH` | Run on this `app.toml` (its socket, catalog and log folder) instead of the default one. The tray app passes the file it runs on when it opens the window, so the window reads that tray's daemon. |

A second launch focuses the first window; the `app.lock` is the hard guard behind
it, so the desktop app and `ib app` cannot own a daemon at once.

A start that cannot go on (the lock held by an owner whose daemon does not answer,
a foreign owner of the socket, a missing `ib`, a daemon that dies while it starts) is
answered with a message, not with a hang and not with a crash. A notification and a
dialog say why ("Another Inference Brain owns the daemon" for the lock), the reason
goes to standard error too, and the process leaves with status 1 once the dialog is
dismissed.

A daemon that exits before it answers is told as "The background service
(daemon) stopped while starting", then the last meaningful line of what it wrote on
standard error as it stands, then "Details are in the logs": the whole of it is in
`daemon-start.log` (above), and the shell's own line with the reason is in `desktop.log`
beside it. A socket path longer than the platform's limit is refused before any daemon is
started, with the limit named (above). A session start that the "Start at login" toggle
refuses leaves with status 0 and nothing to say.

The window shows the app's own pages and nothing else. A link that would navigate
it to a web address opens in the system browser instead, and any other address is
dropped. The gateway token that "Copy" puts on the clipboard stays there for thirty
seconds, as long as the reveal shows it, and is taken off again if the clipboard
still holds it by then. A build for release needs the `custom-protocol` feature
(the command above): without it the binary would load the front end from a dev
server on a loopback port, and the build refuses to compile.

### The window beside the tray app

The tray app (`ib app`, [Tray app](#tray-app)) and the window share the per-user `app.lock`, and
whoever holds it owns the daemon. A window never competes with the tray app for it: a start that finds
the lock held **and a daemon that answers on the socket** is that owner's window, the same whether
the tray's "Open Inference Brain" opened it (`inference-brain --attach-only --app-config
<the tray's app.toml>`, started detached like the terminal, so it may outlive the tray) or a person
started the program from the launcher while the tray runs. Such a window:

- takes no lock and attaches only, as `--attach-only` does: it never starts, stops or touches the
  daemon, and its Quit and Force stop end the window and ask the daemon for nothing. "Start the
  daemon" and the restart for a new gateway key are refused, as for any attach-only window;
- builds no tray icon: the tray app is the icon, and a second one would show the same daemon twice;
- ends with its window. Closing it (or its Quit) ends the process instead of hiding it to a tray, so
  no webview and no WebKit libraries stay in memory, and the tray app and the daemon run on. A second
  "Open Inference Brain" while the window is open focuses it (the single-instance plugin), so there is
  never a second window;
- leaves the notifications of the daemon's story (a model stopped from outside, reloaded, given up
  on, the daemon gone) to the tray app, which tells them whether or not a window is open, and sends
  the ones that are its own (a new gateway token, a download that was not added, a stop it asked for);
- keeps the login entry the tray app's: its "Start at login" is the same setting and writes
  `ib app --autostart`, not the window's own `--autostart`, so the light tray is not replaced by the
  window at the next login.

A lock that is held while no daemon answers (the owner is still starting, or its daemon died) is not a
window of anything and stays the refusal "Another Inference Brain owns the daemon". If the tray app
quits while its window is open, the window stays and shows the lost connection; a window started after
the quit finds the lock free and owns its daemon in the ordinary way. A window that holds the lock
(it owns the daemon) is not this window: its close hides it to its own tray, as above.

### Start at login

The toggle is `autostart` in `app.toml` and an autostart entry. **On Windows** the
entry is the value `InferenceBrain` under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, with the data
`"<install folder>\inference-brain.exe" --autostart`; there is no file and no marker
line, and the setting shows as on while that value exists. A copy that runs from a
build folder (a `target` folder) writes nothing and says so; the uninstaller removes
the value.

The rest of this section describes **Linux** unless it says otherwise: an XDG
autostart entry beside `app.toml`,
`$XDG_CONFIG_HOME/autostart/io.github.mgeldi.inference-brain.desktop` (default
`~/.config/autostart/`), named by the application identifier. The entry names the
desktop executable with `--autostart` (in double quotes when the path holds a space
or another character the Desktop Entry Specification reserves); a session that reads
no entry can call the program with the same flag, and the toggle decides.

It is one setting: the window's toggle (a `set_autostart` product action) and the
tray's "Start at login" are the same call and write both. The tray app writes the
same entry with `ib app --autostart`; the last writer wins, so choose one of the two
on a machine. A window that sits beside the tray app
([above](#the-window-beside-the-tray-app)) writes the tray app's line, not its own.
Turning the setting off removes the entry.

**What is Inference Brain's, and what is not.** The entry carries the line
`X-Inference-Brain-Managed=true`, and that line is the whole of the product's claim on the file.
Inference Brain rewrites and removes a file that carries it and nothing else. These are never
written through, replaced or removed, and are not counted as "on by Inference Brain":

- a file at the name without the line (one a person or a desktop tool made, an entry from an
  older build, which wrote no line);
- a link (kept in a dotfiles repository, say, even one that points at a file with the line);
- a directory;
- or a file it cannot read.

Turning the setting on then fails with "An autostart entry that Inference Brain did not create is
already there; it was left as it is." in the window, and a start that finds one says so in the log
and shows "Start at login" off; turning the setting off records it in `app.toml` and leaves the
file. The name earlier builds used, `inference-brain.desktop`, is never touched either; if it
still starts the app, the second start finds the lock and leaves quietly
([Tray app](#tray-app)). The entry is written atomically through `app::autostart`, the one writer
(the desktop shell's too).

**What "on" means.** The setting is on until a person turns it off, so a machine can hold the
setting without the entry. The tray app (`ib app` with a tray, once its icon is up) and a desktop
window that owns its daemon close that gap when they start. The entry is written when the setting
is on and the entry is missing, or when it is Inference Brain's own and starts a program that is
gone or is another copy of this one (an install that moved).

An entry that is in place is kept as it is, and so is one the desktop switched off
(`X-GNOME-Autostart-enabled=false`, `Hidden=true`): a person chose that. Every menu, snapshot and
Done step then says "on" only while the setting is on and Inference Brain's own entry is in
place, switched on and starting a program that is there. The tray and the window read both again
at every poll, so a change by the other one, a desktop tool or a person shows within a second.

When it is not on although the setting is, Settings says why under the switch: a file Inference
Brain did not create is there, this copy runs from a build folder, the desktop switched the
entry off, or the entry is missing. A window that only attaches (`--attach-only`, or the window
of the tray app's daemon) writes nothing. A write that fails leaves `app.toml` as it was; the
tray tells it in a notification and the reason, with the path, is in the log (`desktop.log` for
the window, standard error for the tray app).

**A session that runs no autostart entries.** An XDG autostart entry is only read by a session that
runs it: a desktop environment does, and so does a session manager that starts systemd's
`xdg-desktop-autostart.target`. A compositor started without one (Hyprland, Sway or niri from a
console or a display manager entry, without a systemd wrapper such as uwsm) never reads
`~/.config/autostart`, so the entry the app writes starts nothing there, and the real starter is a
line in the compositor's own configuration. The app tells that when it can tell. The session
counts as running no entries when:

- `systemctl --user show` reports the target as loaded and inactive (an owned child with a
  two-second deadline, asked again after thirty seconds, and after five while the answer is
  "inactive", because a session manager such as uwsm may still be on its way to the target when
  the app starts);
- **and** `XDG_CURRENT_DESKTOP` names none of the desktop environments that run entries
  themselves (GNOME, KDE, Xfce, Cinnamon, MATE, LXQt, Budgie, LXDE, Unity, Pantheon, Deepin,
  UKUI).

Where systemd cannot be asked (not installed, no user manager, a slow or unreadable answer, a
missing or failed unit), the app says nothing: it claims "this session starts nothing" only when
it knows. A test process reads nothing of the real session (`platform::session`); a test names
the session it stands in.

Then Settings (under "Start at login") and the setup's last step say so in the window's language,
and show the exact line to add, with the absolute path of the program the entry starts, and a
button that copies it:

- `exec-once = /path/to/ib app --autostart` for the Hyprland configuration (`hyprland.conf`;
  a `#` in the path is written `##`, which hyprlang reads as a literal one);
- `hl.exec_cmd("/path/to/ib app --autostart")` for a Hyprland Lua configuration (the session's
  configuration directory, `$XDG_CONFIG_HOME/hypr`, holds `hyprland.lua` and no `hyprland.conf`;
  the call runs when the configuration is read, and a second start leaves quietly);
- `exec /path/to/ib app --autostart` for Sway (which expands a `$name` it was given with `set`,
  also in a path: that is for the person to adjust);
- `spawn-at-startup "/path/to/ib" "app" "--autostart"` for niri;
- and the bare command `/path/to/ib app --autostart` for any other session (the compositor is
  read from `XDG_CURRENT_DESKTOP`; a path that needs it is quoted for the shell, or as a string
  of the niri configuration).

The entry is still written: it is harmless there and works if the session changes. The line can
stay in the compositor's configuration whatever the switch says, because
`ib app --autostart` follows the saved setting and leaves at once when it is off; a session that
runs the entry and the line both finds the second start already running and leaves quietly
([Tray app](#tray-app)). The setup's last step does not say "now starts with the desktop session"
in such a session; it says that the session runs no autostart entries and shows the line. A copy
that runs from a build folder shows no line, because its path would end up in a configuration that
outlives the build. The snapshot field is `autostart_manual` (`ManualStart`: the configuration and
the line); the web fixture shows it with `?login=hyprland` (or `hyprland_lua`, `sway`, `niri`, `other`).

**A copy that runs from a build folder writes no entry.** A copy counts as running from a build
folder when its executable is below a directory called `target`, or when `CARGO` or
`CARGO_MANIFEST_DIR` is set in its environment (Cargo sets both for what it runs). Such a copy
writes no entry, neither at its start nor when asked, and removes none: its path would be in a login
that outlives the build. Settings says "Not set up: this copy runs from a build folder." (the setup's
last step says it too), and the log says it once at the start. An installed copy is not affected.

**The setup's last step** asks for the entry only on the first run (the setting is off, or the
entry is missing). It says what became of it: "starts with the desktop session" only when the
entry is in place and the session runs it, and why not when it is not (the sentences above, or
"could not be turned on. Settings has the switch."), or the line to add where the session runs no
entries. A second visit to that step does not turn on a setting a person turned off, and does not
rewrite an entry that is in place.

### The first run

A machine with no catalog has no daemon: the app opens on the setup, and the window says
the service is not there (its connection is `gone`) without a warning banner, because
nothing was lost. The start page says "Not set up" and offers "Set up" instead of "Start
again" for as long as the catalog is missing or holds no model.

The setup's second step, "Recommendation", shows the model and engine pair that the library
judged best for this PC (`pairs` of the product snapshot, `src/product/pairs`), for "Everyday use"
and for "Coding":

- the top pair, whose own line says why it is the top (the best answers at a comfortable speed
  that fit this PC, the only pair of the list that fits, or the best answers that come slowly on
  this PC);
- up to three alternatives, each with the reason it is there (better answers, faster, longer
  memory, smaller download, also a good fit);
- and a pair that needs preparing first, which is listed as "Set up by hand" with no button.

Each pair shows how good its answers are, the answer speed (a class marked "estimated", or a
measured figure with the machine it was measured on), the memory (context), where it runs, the
download and the engine. A model the person has already run on this PC is a measurement of the
last kind: this PC's own use counts after 2000 generated tokens over 3 sessions, and the pair
then shows the rate this PC answered it at (the history is the daemon's own file, read only; see
[Model and engine pairs](configuration.md#model-and-engine-pairs)).

The step only reads: it computes nothing. "Set up and start" sets the chosen pair up by itself
([The recommended setup](#the-recommended-setup)). "Choose manually" leads into the
engine, model and memory steps, which work as before, and the engine step's "Back" returns to the
recommendation. A window that opens with an engine registered and no model resumes at the
recommendation when the library has a top pair for either purpose, and at the model step when it
has none. When no model of the list fits, the step says why (the memory, the disk space or an
unreadable memory) and "Choose manually" is its one way on.

When the page file has a fixed size (or there is none), Windows cannot enlarge its commit (the
memory reservation the system grants, which a model on the card also uses up), and a page file of a
custom size grows only up to its maximum. A pair that needs more than is free plus what the page
files may still grow by, with 4 GiB to spare, is still offered with a caution ("Page file too
small"): it is never the top while a pair without one exists, and the list per engine still shows
it. A page file Windows manages grows by itself (measured: 6 to 20 GiB while the largest Strata
model started, and back afterwards), so it cautions nothing, and neither does a setting that cannot
be read. The setting is read once per process; it is the one Windows uses from the next boot.

The setup's first write, installing or adopting an engine, makes the catalog: a starter
(`schema = 2`, no model) in the file `app.toml` names as `config`, else in the directory
that holds `app.toml` (for example `~/.config/inference-brain/inference-brain.models.toml`),
never in the directory the app was started from, and it writes `config` and `workdir` into
`app.toml`. A daemon cannot load a catalog that holds no model, so none is started until the
model step has added one: a launch on such a catalog opens no daemon either and the window
opens the setup again, and "Start again" and "Restart now" are refused in the words of the
setup.

The moment the catalog first holds a model, from a file the person chose or from a
verified download, the app starts the idle daemon by itself, once per run of the app and only on
a real first run (no daemon held, none ever started or stopped in this run, an app that does not
only attach). The model step, the fit verdicts and the memory step show what the daemon knows,
and none of them waits for a person to start it. If it does not come within twenty seconds the
step says so and offers "Try again", which starts it the way "Start again" does.

The first start of a model with no daemon held (the setup's loading step, the Models page, the
tray's "Start") starts the idle daemon the way "Start again" does, attaching to one that already
answers, grants the window its lifecycle controls and then asks it to switch. That holds after a
daemon exited, or was stopped on purpose, as well: a start of a model is always a person's click,
and the daemon is never started on a timer or on a reconnect. The one exception is a daemon the
app started that **died** (it exited with a failure: killed, crashed): the app starts it again by
itself, at once and then no sooner than five seconds after the last try, at most three times
within five minutes, and says so when it gives up. "Start again" stays the way back.

A daemon that exited with success (a shutdown someone asked for, from the window, the tray or a
terminal) and one the app only attached to are never started in its place. The
daemon started this way parks the model that served last, as below. With
`load_last_model` on, the daemon that is started this way begins to load the model it
remembers at the same moment the switch request arrives.

### The recommended setup

"Set up and start" on the recommendation installs the engine, downloads the model and starts it,
in that order, as one job: "Set up {model} with {engine}" in the app's job list, which carries the
progress of the three parts (`setup` of the job in the product snapshot, a code per part and per
state; the window words them). Each part goes through the same doors as the window's own action
for it (the allow-list, the catalog the daemon names, the starter catalog the first install or
adoption makes, the start of the idle daemon on a first run), so nothing here can do what a click
elsewhere cannot.

- **The chain runs in the app, not in the window.** Closing the window or leaving the setup
  stops nothing; opening the window again shows the progress from where it is, and follows it to
  the loading step. Quitting the app stops the chain: a download keeps its partial file, and the
  next press resumes it. One setup runs at a time; a second press (or a second window) is
  refused in words.
- **Every part looks at what is there first**, so "Try again" and a second press go on where the
  chain stopped.

  - The engine is used as it is when the catalog defines one of its kind (the managed one first,
    then the highest version; an engine of the configuration always counts).
  - An engine that is registered but that the catalog does not define (the catalog was deleted, or
    made without it) has its block written by asking for its registration again exactly as it is
    held, which changes nothing about what it is: a managed install stays managed, with its
    rollback and the removal of its files.
  - Otherwise the engine is installed from the verified recipe.
  - The model is used as it is when an available catalog row names that file. A whole file of the
    same name and size in the models folder is registered without a download. A file of another
    size stops the part ("Another file of that name is in the models folder"). Otherwise the file
    is downloaded, checked against the hub's digest, and its row is added by the download itself.
  - A row is never written over another. Its key is chosen inside the write, under the catalog's
    lock, against every name the daemon would find in use then (the shared file, the user
    catalog, an alias, a served id, a row another writer has just added), the first free of `id`,
    `id-2`, …. The key that came back is the one that is started.
  - A model that is not this one, running, is left running: the part is skipped and the setup ends
    well ("Not started: another model is running"; Models starts it).
- **The row the setup writes** carries the memory (context) the card showed, and the place the
  pair runs in as a typed profile (`[models.profile.placement]`):

  - the experts of a mixture-of-experts model in system memory (`moe_experts_in_ram = "all"`);
  - no layer on the card for the processor (`gpu_layers = 0`, which also keeps a PC with a card
    the model does not fit from putting layers on it);
  - and nothing for a model that fits the card.
  - The experts placement states the prompt batch with it (`prefill_chunk = 2048`, and the row's
    `-ub 2048`, which the typed profile has no field for). One step then moves the experts'
    weights over the bus once for four times the tokens, which measured about 3× faster prompt
    processing with the same decode, while the engine's default batch is fast on the card and the
    processor has no card to move weights over.
  - A catalog older than schema 2 cannot take a profile: the part fails before anything is
    downloaded, saying that the catalog is in an older format, that nothing was downloaded and
    what to do (`ib migrate`, or "Choose manually").
- **The picture reader.** A pair whose model reads images (the candidates that state a
  `[candidate.projector]`, see [Model and engine pairs](configuration.md#model-and-engine-pairs))
  gets images **on** by itself when they fit easily, and **off but switchable** when they do not.

  - Before any download the setup places the pair twice, without the reader and with its bytes
    counted; images are on when both runs agree (the same place, the same memory, the same
    low-RAM mode, a caution in both runs or in neither) and the disk has room for the reader.
  - A reader that would change the placement, or would not fit the disk, is not downloaded: the
    pair card says which (less memory, no room beside the model, no room on the disk), and
    "Understand images" on the model's page switches it on later.
  - When images are on, the model part runs one more sub-job after the row exists and before the
    part ends, the product's `set_vision` action, which fetches the reader (checked against the
    pinned SHA-256) and switches images on; the model that runs is restarted once when its row
    changed. It runs for a model that is already here too, so a second press brings the reader.
  - A reader that cannot be fetched never fails the setup: the model is ready, the progress
    carries `vision_failed` with the sub-job's words, and the last step says the picture reader
    could not be fetched. The chain decides again once the model is on disk: when the list said
    "Reads images" and the disk has no room for the reader any more, nothing is asked for and
    `vision_failed` says "there is no room on the disk for the picture reader".
  - The download size of the pair and its card figure include the reader only when images are on
    (and the file is not on the PC yet).
- **Cancel** ends the part that runs. While the model downloads, once bytes have arrived, the
  window asks first, because cancelling deletes the part of the file downloaded so far (the
  download's own cleanup), or the whole file while it is checked; the engine stays installed. Cancelling while the engine installs
  leaves nothing registered, and the start has nothing to cancel.
- **A part that fails** says what failed, in one sentence per cause, keeps the job's own words
  under it, and leaves what is done as it is. The causes are:

  - the engine;
  - the download;
  - the row of a downloaded file;
  - the row of a file that was found;
  - a catalog of the older format;
  - a file of another size;
  - the start;
  - the memory check.

  "Try again" asks for the pair again, with the memory and the place its card shows now. After the
  daemon's memory check stopped the start, the primary button is "Lower the memory", which leads to
  the memory step with the model.
- **Where it ends.** A model that was started goes straight on to the loading step; with another
  model running, the step says the model is set up and was not started, and "Continue" leads to
  the last step.

The engine's route (installed by the product, guided or adopted by hand) comes from the engine
ranking: a pair whose engine the product cannot install, and a pair that needs the model prepared
first and states no steps for it, is listed as set up by hand and has no button. The memory check of the daemon at the start
stays the gate that counts; the recommendation does not judge the fit again.

### What kind of PC gets what

This is guidance, not a promise of speed. The setup decides from the real memory of the PC and
states the basis of each pick (measured on the same hardware, the maintainer's recommendation, or
estimated).

| The PC | What the setup tends to offer |
| --- | --- |
| No dedicated graphics card | llama.cpp on the processor, with a smaller GGUF model |
| AMD card | llama.cpp with Vulkan; the ROCm build is opt-in: offered, untested (no AMD hardware) |
| NVIDIA card with modest memory | llama.cpp with CUDA, with a model that fits in the card's memory |
| NVIDIA card with a lot of memory and plenty of system memory | Larger models, for example on Strata, which uses system memory beside the card; the other NVIDIA engines where they fit |

The builds of llama.cpp and what each engine needs are in
[backend installers](backend-installers.md).

### The engine the setup installs

"Install and continue" on the llama.cpp card installs the build that suits the PC, not a fixed
one: the CUDA build for an NVIDIA card whose driver, compute capability and CUDA libraries fit it,
the Vulkan build for a card Vulkan can drive, the processor build for a PC without a card. The card
and the install decision on the Engines screen say which build gets installed and why, in the words
of the window's language, with the size of the download. When a card is there but a library it
needs is not (the Vulkan loader, a driver for its maker), the processor build is installed and the
card says what to install.

Right after the install the build is asked which devices it can drive (`llama-server
--list-devices`, never while a model serves). A GPU build that cannot load its backend runs on the
processor without a word, so the answer is kept and said: the Engines row and the wizard card show

- "Runs on the processor here" with the reason (the CUDA libraries are missing, the Vulkan library
  is missing, Vulkan has no driver for the card);
- "Switch to the CUDA build" (or Vulkan), when this PC can run a build that uses the card now.

The switch installs that build beside the one that is there; the old build is kept, and Roll back
restores it. The rules and the files are in
[Backend installation recipes](backend-installers.md#which-build-is-installed).

"Install" on the Strata card does the same for Strata on Linux and on Windows with an NVIDIA card. The
card and the install decision name the engine that suits the graphics card, the download (about
0.75 GB, or 1 GB for the CUDA 12 engine) and what is needed, in the window's language. The engine that
suits the graphics card is the CUDA 13 engine for a driver of 580.65 or newer and a card it holds code
for, else the CUDA 12 engine for 575.51 or newer on Linux, 576.02 or newer on Windows.

Strata's runtime and engine are installed and checked; **no model is downloaded or started** by that
card. A model is set up by the wizard's one button. Strata's recommended model, on hardware that meets
its floor, is the shipped candidate Swift 1.5 IQ3_S (`strata-swift-1-5-iq3-s`, about 84 GB in two
files, 62 GB of RAM and 67 GB of RAM plus card memory at the least). It is shown as Strata's pick;
the overall top pick is the same with and without it on every machine the tests cover.

The one button takes over files already in the models folder by their size (not their digest), and its
download line leaves them out, together with the part a setup that was interrupted left in the staging
folder (the pair's `found_bytes`: a resumed setup announces what is left). It makes the pack with
`tools/iq_pack.py` (no download, a few seconds), then makes the **draft layers (MTP)** as Strata's own
setup does:

- `tools/mtp_fetch.py` takes the layer's tensors (4.86 GiB) from the base model's checkpoint on
  Hugging Face at the revision the tool pins and checks each against the SHA-256 written in the tool;
- `mtp_pack.py` and `mtp_rt.py` build the engine's files with llama.cpp's gguf-py;
- `draft_vocab.py` writes the runtime's draft vocabulary beside them.

It registers the row with `--spec 4 --spec-min-p 0.5 --mtp <work>/mtp/rt` and starts it, with no
manual step.

The four MTP steps are optional: one that fails (no connection to huggingface.co or
raw.githubusercontent.com, a tensor whose digest is not the pinned one) is named in the job's log, the
model is ready all the same, and its start leaves `--mtp` off while the folder is incomplete. Pressing
the setup again goes on at the first MTP step not done.

A row set up before (an older Swift row without `--mtp`, or one whose MTP steps failed) stays set up
and usable. Its card menu and its page offer "Schneller machen (MTP nachladen · 4,9 GB)" / "Make it
faster (load MTP · 4.9 GB)", with the bytes of the steps not done only, which opens the setup on that
pair.

It runs only the steps not done and shows the fetch's bytes as it goes, adds the options the row lacks
under the same key (the model is not downloaded again, the person's own values stay) and restarts the
model if it runs and the steps succeeded. When an optional step fails, the setup says the model is
ready and the speed-up was not set up, with the tool's own last line, and the action stays offered.

Measured on 2026-11-14 on the PC below (32K, temperature 0, 300- and 1000-token answers, decode
tokens/s through a streamed client, first token excluded): with MTP 222 to 247 median, drafts
accepted 70 to 78 %; without MTP 149 to 166; the layer takes about 1.05 GiB of the expert cache, not
of the reserve. The card names both licences: Swift Open License 1.0 (commercial use only up to
1 million USD annual revenue) and, for the base model, the Qwen Community License.

**Verified natively once, on one PC** (RTX 5090 with 32 GB, driver 621.14, about 94 GiB of RAM,
Windows, Strata 0.1.57 cuda13, 2026-11-11): ready after 52 s, 112 to 126 tokens per second in five
short chat prompts. The engine used 78.8 GiB of Windows commit (the pair judge says 76.75), the free
commit fell from 74.2 GiB to 0.45 GiB, and the system-managed page file had to grow by itself (limit
99.6 to 105.7 GiB).

With less free commit than that the pair carries the `commit_tight` caution, a note on its card and
never a "not enough memory" verdict; it ranks below clean pairs unless it is the curated balanced pick
of the PC's class, as IQ3_S is on this one. The charge includes a fixed 2400 MiB for the engine's host
process, what the engine's private commit stood above the rest of the sum for all three models
measured on 2026-11-12. That night the page file grew by itself from 6 to 20 GiB for the largest
model, the answers came without stalls and nothing failed (the desktop itself was not tried).

On 2026-11-12 the same PC measured three quantizations the same way, which is what `pairs/measured/`
ships: warm, after a warm-up (short prompts and one long one until the page file stopped growing),
15 short prompts at temperature 0.7, through the product's endpoint. The results:

- IQ3_S 117.7 tokens per second (median 114.5; its file now carries 183.1, measured with MTP on
  2026-11-14 by the method its file states);
- IQ3_XXS 128.7 (median 127.2; `strata-swift-1-5-iq3-xxs`, the curated faster pick of a 32 GB card
  with 90 GB of RAM);
- Unsloth's UD-IQ4_XS 106.2 (median 103.8; `strata-unsloth-ud-iq4-xs`, set up through the chain with
  no shard passed by hand).

The first two answers after ready were 5 to 16 % slower (means 98.6, 121.6 and 93.5): the files keep
them. IQ3_S stays the top pick.

UD-IQ4_XS is the curated better-answers pick of that class, set up by the one button. Its preparation
(`iq_pack.py --compat-bf16`) needs llama.cpp's gguf-py, which no Strata release carries. So the setup
fetches that package pinned (eleven files of one commit from raw.githubusercontent.com, each checked
by size and SHA-256; a folder with any extra entry is replaced, and the check is repeated before
every preparation step) before it downloads the model, and ends there with the URL or the file named
when it cannot. The product's own fetch ran natively on a fresh profile (Windows 11, RTX 5090):
eleven files fetched and checked in about 3 s, the preparation ran with them, and the model was ready
with no step by hand. Not verified on other NVIDIA cards.

A PC with no NVIDIA card, a driver below 575.51 or a card below compute capability 6.0 is told so
before anything is downloaded and can adopt an existing Strata instead. The build reads as unverified
rather than tested on the Engines screen, and `prompt_cache_writeback` keeps the synchronous save,
until the release's engine can be recognised (see
[Strata on Linux](backend-installers.md#strata-on-linux-with-an-nvidia-card)).

**A model file of the person's own on Strata.** Every way a model is added (the wizard's own file,
Models "Add model", a Hugging Face download added to Strata, a found file) ends in `RegisterModel` or
the download's add, which give a Strata GGUF without `--pack` its pack first (`service::strata_own`).
The form comes from the file's header by Strata upstream's model table (`backends::strata_own`).
`qwen4exp` files (Qwen3.8 Flash Next, Swift 1.5, the Coder, Unsloth's) are packed with
`tools/iq_pack.py` into `<models>/<key>.prepared/pack`, with `--compat-bf16` and the pinned gguf-py
for a file that is not a GSQ-RCO build.

The row gets the pack, `--expert-cache auto --prefill auto --spec 4 --kv int8`, the card's reserve,
the expert placement of upstream's low-RAM rule (`--resident-experts` or `--mmap-experts` when RAM
does not hold every expert with 10 GB beside) and, for the Coder's 256 experts, its profile; the
context stays the one asked, at most the file's own. Qwen3.6-35B-A3B (`qwen35moe`, upstream's own
path with `--native` and `--mtp 2`) and every other architecture go to the installed Strata's own
setup (`service::strata_setup`), which prepares what that version of Strata supports. A Strata without
such a setup, or one that does not know the model, refuses it with `strata_cannot_run` and its reason.

A card of an older Strata row without its pack is judged by the same rule (`product::setup_fault`,
the catalog summary's `file_fault` and `fault_detail`):

- a file Strata can pack offers "Finish setup", which adds the row again and so prepares it;
- a file Strata does not run says so with the architecture and offers "Add with llama.cpp" (the row
  added again under llama.cpp, same key), or "Set up llama.cpp" (the Engines page) where llama.cpp
  is not installed, and "Remove …".

A folder row that lacks a file its engine needs (Edge0's members, or `config.json` and the weights
for vLLM) names the file (`member` of the detail) and offers the released model of that engine by
the setup's one button, "Choose another folder …" (the row added again with that folder, checked by
the add) and "Remove …".

The setup's model step does not offer such a row, and Home offers no start of a default that is one
and shows its reason and ways in every state of the daemon. The sentence of a fault names exactly
the ways its place draws as buttons (Home and the model page remove no card, so they do not name a
removal).

The summary's `files` lists, per row, every shard with its bytes and the `<key>.prepared` folders its
arguments name, which the archive dialog lists as what an archive deletes or keeps.

Adopting an engine by its folder reads the version of every engine for the person, files first:

- a Strata or PolyStrata checkout states it in `engine/BUILD.json`;
- llama.cpp in the build info of its build tree;
- a Python environment in the metadata of the engine's package;
- a source build in the `VERSION` of its `CMakeLists.txt` or in the commit of its git checkout.

Only for llama.cpp, when no file states it, is the program run once with `--version` (NInfer and
vLLM are never started for a version), and nothing is run while a model serves. The window says why
the version was not read: "a model serves" while one is running, and "Waiting for the background
service" while the background service's state is not yet known; the probe runs once the core has
said a model does not run, which also covers a PC whose daemon is not there at all. The Name starts
as the engine's own name.

When nothing could be read the window says "Version not found", the person may type one, and the
engine is adopted with the version unknown if they do not. An adoption gets an id of its own
(`<engine>-<version>`, or `<engine>-<folder>`), so adopting a second installation never replaces the
first.

Engines that the catalog (or the machine overlay beside it) defines in `[backends.*]` blocks count as
installed engines on the Engines screen, "from your configuration", even when nothing was installed
or adopted through the product. They show their version when their files state it (never by running
the program), "version unknown" otherwise, and a program that is gone as "Program not found" with
its path.

The product never changes, rolls back, moves, repairs, installs over, or deletes the files of such
an engine, and an install or an adoption never writes over its block: a default id (`llama-cpp`)
that is such a block gets `<id>-<version>` beside it, and is refused when that is one too.

The one change it makes is on request: *Remove from configuration…* on the Engines screen takes the
`[backends.<id>]` block out of the catalog the app edits — never the files, never the machine
overlay, never a block the user catalog redefines. It is refused while the effective catalog runs a
model on it (“Removing an engine the catalog configures”, below under *Commands*). A catalog that
does not load whole still lists the engines its own file names, and the page says so in plain words.
After a hand edit, "Check again" (or the daemon's next reload) reads the files again.

### Newer engine versions from the release feed

The Engines screen can offer a build of llama.cpp newer than the one this release pins, and only
while the "Offer newer, untested versions" switch is on (it is until the person turns it off).
The offer is the build of the newest **stable** llama.cpp release: a `vX.Y.Z` release carries one
file, `nightly-tag.txt`, naming the build it stands for, and that build's files carry the SHA-256
the release publishes. The nightly builds between stable releases are never offered. A recipe pin
may itself be a nightly ahead of the latest stable release (as `b13677` is while `v1.2.0` stands
for `b13368`); a stable release whose build is not above the pin is not offered either, and the
offer returns when a stable release stands for a newer build.

Three requests are made, and nothing else. Each goes to one host the app names, over HTTPS, on port
443:

| # | The request | The host |
| --- | --- | --- |
| 1 | `GET https://api.github.com/repos/ggml-org/llama.cpp/releases/latest` (the newest stable release) | `api.github.com` |
| 2 | the `browser_download_url` of that release's `nightly-tag.txt`, the file naming the build it stands for | `github.com`, which redirects to `release-assets.githubusercontent.com` or `objects.githubusercontent.com`: the app follows at most three hops, and to those two hosts only |
| 3 | `GET https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/<build>` (the files of that build) | `api.github.com` |

Any other host, any plain-HTTP address, a port other than 443, a user info part, a fourth hop or an
answer over 4 MiB (64 bytes for the tag file) is refused, and so is a connection that stops
answering. The client's timeout is 20 seconds: the app's client applies it to the connect and to
each read of a body, so a host that keeps answering slowly is bounded by the cap on its bytes. Every
refusal names the host, the status or the shape — never the body. Each request carries
`Accept: application/vnd.github+json` and the product's name; no account, no token and no cookie
goes out.

The app asks in the background, and only while the switch is on. A check is **asked for**: turning the
switch on asks at once, the Engines screen asks when it opens and whenever an engine is clicked (a
row, a family tile or a row's button), it asks again when the registered engines change (an install,
an update or a removal has ended), and "Check now" beside the switch asks for one right now. A read of
the Engines facts never asks for anything: it answers from the documents on disk and says when they
were written. One check runs at a time and one more may wait behind it, so a burst of clicks is two
checks and not nine. GitHub answers sixty requests an hour to one address, and a check that finds
nothing new asks for one per installed engine and one more for llama.cpp (it reuses what the last document already holds while the
newest release has not moved), so at most six checks start in an hour; the Versions card then says
when the next one may start instead of showing an old time as a new one. Nothing at all is asked while
the switch is off. What a check answers is kept in `feeds/llama-cpp.json` and `feeds/releases.json`
under the app's data folder ([Runtime data](#runtime-data)), and the next reading of the screen shows
the offer.

The engines that publish release archives of their own are read the same way, each with its own
rule: Basalt (`jesdga95/basalt`) and NInfer (`natpate/ninfer-windows`) name the archive of a
build after the version (`basalt-v0.11.0-windows-x64.zip`), and Strata (`Niko1221/Strata`)
publishes a feed of its own beside its archives (`strata-feed.json`) that names the Control
bundle and the engine package of every platform and build. The app asks for the releases of each
repository and for that feed, reads the digest of every file from the release that carries it, and
writes `feeds/releases.json`. An engine whose release publishes no digest for the file is left
out. A package that Strata's feed names by its file alone is in the release that carries the feed. A
newest release that cannot be read hides no other engine: that engine keeps what the last check read,
and the Versions card names it with the words of the refusal.

An offer is a plan, never an install. It names the build, the file, its size and the digest the
bytes are checked against, in the same plan "Install" uses. The download address is the release's
own, built by the app from the build and the file's name —
`https://github.com/ggml-org/llama.cpp/releases/download/<build>/<file>` — and never an address a
download answer named, so nothing the feed reads can point an install at another host.

The row says
the build is not tested (the facts compare its version to the pin) and the dialog says it again,
with the way back. **Nothing is downloaded, unpacked, registered or started until the person presses
Install**, and a build the release publishes no SHA-256 for is never offered: an asset without a
digest is left out.

An offer appears
only over a build the app installed itself, only for a build number above the installed one and
above the pinned one, and only for the variant the installed build is (a CUDA 13 build is offered
the release's CUDA 13 file, a processor build the processor file). So the install lands in a folder
of its own beside it and the old build stays for a roll back. The engines that publish archives
follow the same rule with their own versions: the release must be newer than the installed build
**and** newer than the pinned one, part by part (`0.7.10` is newer than `0.7.9`), and the
build of the installed runtime is the one offered (a Strata build of `0.1.93-cuda13` is offered
the CUDA 13 package of the release).

Strata publishes its Control bundle and its engine packages separately, and its newest release may
pair a newer Control with the engine package of an older release. Where the installed engine is the
one that release names and the Control installed beside it (read from the bundle's own `BUNDLE.json`)
is older than both the feed's and the version this release has tried, the app offers that pair as
`Control <version>`: the engine stays the version it is, and the update installs the newer Control
beside it.

A check that fails changes nothing the screen shows: the offer of the last round that answered
stays, the old document is kept, and one line naming the host, the status or the shape it refused
goes to `logs/engine-releases.log` (the llama.cpp releases) or `logs/engine-archives.log` (the
release archives; never the answer's body). The line is left by the last failed
round and is removed by the next one that answers. The Versions card says that the last check got no
answer, with the feed's own words, instead of the time of an older one. The facts read never fails
because of a check, and no engine is updated by it.

### Restart the daemon

The window offers "Restart now" after a new gateway key, because a running daemon
reads the key only when it starts. It is the typed control action
`restart_daemon` (`ControlAction::RestartDaemon`), and only the desktop shell
carries it out.

The shell owns the daemon, so it asks the daemon to shut
down, waits for it as a Quit does, and starts the idle daemon again the way it
starts one at launch, on the same gate as "Start again".

`ProductService`, which
has no daemon of the shell's, refuses the action with a typed error.

Every precondition is checked before the daemon is stopped, and a refusal leaves
it running, with words the row shows:

- An attach-only window (`--attach-only`) never stops or starts a daemon and is
  refused; so is a window once the shell is quitting.
- The catalog `app.toml` names must be there and hold a model: the new daemon
  cannot start without one.
- It is refused while something would be cut off, read from the newest dashboard
  and the window's open jobs:

  - a GPU lease is held (leases live in the daemon's
    memory, so a restart would revoke it and, with `load_last_model` on, load the
    model onto the card the borrower is using);
  - a model is waiting for the card to come back from a lease;
  - a switch, start or stop is under way;
  - a context probe runs;
  - or a job of the window (a download, an install) is still open.

  Restart once it is done. A Quit is not held back by any of these.
- A daemon the shell only attached to is replaced by the shell's own only when it
  says it runs the catalog `app.toml` names. One on another catalog, or one that
  does not say (an older daemon, one without a catalog file), is left running: the
  new daemon would load `app.toml`'s catalog under it.

The model that ran is loaded again only when `load_last_model` is set, and not
when the owner unloaded it ([`load_last_model`](configuration.md#settings)).

### Hibernation policy from the window

The window writes the policy through the daemon's own `POST /hibernation`
([control API](control-api.md#hibernation-policy)), as the typed control action
`set_hibernation` (`ControlAction::SetHibernation`): `enabled`, `idle_minutes`,
`max_contexts` and `max_cache_bytes`, each optional, an absent one kept as the
daemon runs it now. The service reads the policy (`GET /hibernation`), puts the
edit in, validates the result as the daemon does and sends it; the daemon
validates it again, writes `hibernation.json` atomically and privately where
`ib hibernation settings` writes it, and takes it up at once. An edit that names
no field, or that the policy rules refuse (zero minutes, zero conversations, a
zero cache size), is refused before anything is sent.

### Electricity price from the window

The window sets the electricity price through the daemon's own `POST /energy/tariff`
([control API](control-api.md#energy-history-and-tariff)), as the typed control actions
`set_tariff` (`ControlAction::SetTariff`: the price, its currency and whether it holds `from_now`
or for the `whole_history`) and `clear_tariff` (`ControlAction::ClearTariff`, which removes every
price). The service checks the price and the currency as the daemon does and sends the body; a price
the daemon would refuse is refused before anything is sent.

It takes no lock a model start holds (a
price must not wait for a model to load; the daemon serialises tariff writes itself), but it asks for
the lifecycle permission like every write to the daemon: a service attached read-only changes no price
and removes none.

The window reads the figures from `GET /energy/history` (the `energy_history`
command) and shows them as they come. A daemon whose dashboard has no `energy` component (a build
older than the ledger) is told so in a sentence and offered no price; a read that fails is an error
with "Try again", and a period in the past is asked again every minute until it is answered.

A price an older window kept in `ui.toml` (`energy_price`, `energy_currency`) is handed over once,
and **the first client that hands over an old price wins**. When the first dashboard that has an
`energy` component shows no price and a history the daemon can keep, the window posts it as
`{"applies": "whole_history", "if_absent": true}` and, on a 200, removes both keys
([configuration](configuration.md#uitoml)).

Any later client, the terminal dashboard with its own old
price included, finds that the daemon already has a price, drops its own old key and sends nothing:
no client ever overwrites a price of the daemon with a value from an old file, and a price that was
removed never comes back. The window says what it did with the old value in `desktop.log` (for
example "the older electricity price 0.28 CHF in ui.toml was not handed over: the background service
already has a price"), so that a person who wanted that one can type it again.

A daemon that cannot
keep a price now (`persistence.status` is not `writable`) is asked again at the next dashboard. The
window's own write of `ui.toml` and the removal of the old price take turns (one change of the file
at a time), so a preference changed in that second is never lost and the old price is never written
back.

### A window that stays blank

With the proprietary NVIDIA driver, WebKitGTK paints an empty window unless it is
told to leave the DMABUF renderer alone, under XWayland and on a native Wayland
session alike. The shell sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` at startup
whenever that driver is loaded, in every session type, and leaves any other driver on
the toolkit's default. The shell logs the decision in one line on standard error
(`render: ...`) and never overwrites a value you set. If a
window stays blank, the shell's first-paint watchdog says so in a notification and
a log line after eight seconds, for every window it builds. `INFERENCE_BRAIN_DESKTOP_SAFE_RENDER=1` forces the
safe render path for a session the probe reads wrong (see
[Configuration](configuration.md#behavior-switches)).

### A window that glitches while the card is full

The card of this product belongs to the model, and a window that composites on the GPU
asks the last of its memory for a few hundred megabytes. With the proprietary NVIDIA
driver loaded the shell therefore sets `WEBKIT_DISABLE_COMPOSITING_MODE=1` at startup,
whatever the session: the page is composited on the CPU, so the window needs less GPU
memory than a GL-composited one does. How much it still takes from the card is not
measured (the virtual display of the measurements has software GL only). The shell logs the decision in one line on standard error
(`render: ...`) and never overwrites a value you set: start it with
`WEBKIT_DISABLE_COMPOSITING_MODE=0` to ask for the GPU back. The variable is read when
the web process starts, which is why this is a default and not a reading of the free
memory at the start (see [Configuration](configuration.md#behavior-switches)).

### Tiling compositors

The window asks for native decorations and 1280 x 800 with a minimum of
800 x 520. A compositor that tiles every new window puts the webview into a tile
and its own rules decide the size; a floating rule honours the size the app asked
for. The window is known by two names: the Wayland app id is the application
identifier (`io.github.mgeldi.inference-brain`, because the shell sets
`enableGTKAppId`), and under XWayland the class is the program name
(`inference-brain`, not checked on a running window yet). Read the name a
compositor gives it before writing a rule: `hyprctl clients` prints it as `class`.

```hyprlang
# Hyprland (the `windowrule = match:..., effect` form of 0.53 and later): float the
# window and keep the size the app asked for. Both names are listed.
windowrule = match:class ^(io\.github\.mgeldi\.inference-brain)$, float on, size 1280 800, center on
windowrule = match:class ^(inference-brain)$, float on, size 1280 800, center on
```

The page stops its polling, chart motion and animations while the window is hidden
(`document.hidden`, or the shell says so) and catches up from the data without
animating the gap. A window without focus goes on: it may stand on a second screen.
After a minute without focus the shell asks the background service every two seconds
(every second while an answer runs) instead of every second.

## Tray app

The tray app (`ib app`) is the older front end of the same ownership: it owns the
supervisor, shows its state in a status icon of the desktop's own, and quits it on
Quit.

```bash
scripts/install-app.sh
~/.local/bin/ib app
```

The installer writes private machine paths to
`$XDG_CONFIG_HOME/inference-brain/app.toml` (default
`~/.config/inference-brain/app.toml`), installs the executable and desktop entry
for the current user, and keeps an existing app configuration. Inference Brain
uses app ownership rather than a systemd service. The installer removes a
leftover `inference-brain.service` user unit if one exists.

The installer also builds and installs the desktop window next to `ib`
(`~/.local/bin/inference-brain`): the front end with pnpm, then the shell with
`--profile desktop-release --features custom-protocol`, and the launcher entry
`io.github.mgeldi.inference-brain.desktop`, named by the window's application identifier so that
notifications and the launcher show "Inference Brain". An install that finds the window's older
name (`~/.local/bin/inference-brain-desktop`, the name an earlier installer wrote) removes that file, so the machine is left with one app, not two. It needs node, pnpm and the WebKitGTK
development files, checks for them before it builds anything, and stops with the missing names
when one is absent. `--no-desktop` installs the tray app alone; `--dry-run` prints every command
and file without running or writing any; `PNPM_STORE_DIR` names the pnpm store (default
`~/.local/share/pnpm/store`, never inside the checkout).

### Install from the release package

A person who does not build takes the release tarball: `scripts/package-linux.sh` writes
`inference-brain-<version>-x86_64-linux.tar.gz` with its `SHA256SUMS`, and how that package is
built and tested in containers is
[Building a Linux release package](development.md#building-a-linux-release-package). Unpacked, the
directory carries its own installer, and that installer copies files: no build, no network, every
file it writes printed as it is written.

```bash
sha256sum -c SHA256SUMS
tar xzf inference-brain-<version>-x86_64-linux.tar.gz
cd inference-brain-<version>-x86_64-linux
./install.sh --user
```

`install.sh --user` (the default) installs where `scripts/install-app.sh` installs: `ib` and
`inference-brain` in `~/.local/bin`, the two launcher entries and the tray icons under
`$XDG_DATA_HOME`, and `app.toml` under `$XDG_CONFIG_HOME` **only when there is none** — the rule of
the source installer, kept. It pins no `config` and no `workdir`, because a package has no checkout
to point at: the window writes the catalog beside `app.toml` on its first run and pins it there
([`app.toml`](configuration.md#apptoml)). So the window is what a new install starts first: until
its setup has made the catalog, `ib app` has none and ends with the daemon's error. Add
`~/.local/bin` to the `PATH`, or call the binaries by their full path.

`install.sh --prefix DIR` (for example `./install.sh --prefix /usr/local`) installs for every user
of the machine, into `DIR/bin`, `DIR/share/applications` and `DIR/share/icons`. It needs the rights
that write there and never escalates its own: run it from an account that has them, after creating
the directory. A prefix install writes no `app.toml` — that file belongs to one account — so each
account that starts the tray app takes the per-user defaults.

`uninstall.sh` removes exactly what `install.sh` wrote: the manifest
(`$XDG_STATE_HOME/inference-brain/install.manifest`, and `$prefix/share/inference-brain/` for a
prefix install) holds one digest-and-path line per file that install wrote, and uninstall follows
that list and nothing else, then prunes the directories the install made once they hold nothing. A
file whose content is no longer what the install wrote is kept and named, so a settings file the
tray app rewrote since stays. The catalog, the settings, the data, the logs, the caches, the model
weights and the engine installs of a person are left alone, and the script says so.

The libraries the two binaries need, with their package names on Arch and on Debian and Ubuntu, are
listed in `packaging/linux/README.md` of the tarball. The Arch user package of the same tarball,
`inference-brain-bin`, is `packaging/aur/PKGBUILD`.

The tray menu opens with **Open Inference Brain**, which starts the window attached to the daemon
this tray runs ([the window beside the tray app](#the-window-beside-the-tray-app)), and
**Open dashboard (terminal)**, the terminal UI. Both need the daemon. The tray looks for the window's
program in this order: `INFERENCE_BRAIN_DESKTOP_BIN`
([configuration](configuration.md#launcher-control-socket-and-state)), the
`inference-brain` next to the running `ib`, then `PATH`. Where none is found the first entry
stays in the menu, disabled, as "Open Inference Brain (not installed)", so that a machine without the
window says why instead of showing a gap. A window that was there when the menu was drawn and is
gone at the click is told in a notification. A left click on the icon does the first entry's job
when the window's program is installed, and opens the terminal dashboard only when it is not;
while no daemon answers it does nothing.

The menu, the tooltip and the notifications of the tray app are in English or German, in the
language the window is set to: `language` in `ui.toml` beside `app.toml` (`auto`, `en` or `de`, the
setting of Settings > General). The setting is read like this:

- `auto`, no `ui.toml` and a file that cannot be read all mean the
  language of the session's locale (`LC_ALL`, `LC_MESSAGES`, `LANG`, in that order; on Windows,
  which sets none of them, the display language, such as `de-DE`): German for a `de` locale,
  English for every other.

The tray app reads the file at every poll (once a second), so a
language chosen in the window shows in the tray within a second. That covers every label of the
menu, the status line, the lease line, the four notices (with their buttons), the titles of a call
that failed ("action failed") and the sentences about "Start at login". What a typed error or the
daemon says of its cause, in the body of a "failed" notification, is the detail and stays as it is
(English). A desktop reads the menu the same way a test does:

```bash
busctl --user call <StatusNotifierItem> /MenuBar com.canonical.dbusmenu GetLayout iias 0 10 0
```

Validate the app configuration without starting the daemon:

```bash
~/.local/bin/ib app --check-config
```

**Start at login** controls app autostart. The app still starts its supervisor
idle. Sessions without XDG autostart support can call
`ib app --autostart`; it follows the saved toggle. A
single-instance lock lives in the user's state directory. A second `ib app` finds it held and starts
no second tray and no second daemon. With `--autostart` (the session's autostart entry and a line
of a compositor's own configuration may both start the app) it leaves quietly: status 0 and one
line in the log, "already running ... nothing to do". A start by hand, without `--autostart`, is
refused with that message and status 1.

## Terminal and headless use

```bash
./start-inference-brain.sh daemon --idle
```

The daemon runs in the foreground. Without `--idle`, it attempts to start the
remembered model, or the configured default. With `--idle` it starts nothing,
unless `load_last_model = true` is set in `[settings]`
([configuration](configuration.md#settings)): then it loads the remembered model,
and only that one, once it listens and answers; the load runs as a job of its own,
so a locked keyring or a slow pre-start hook never keeps the daemon from
answering. A model you unloaded (`POST /unload`) is not loaded again this way.

Without that setting an idle daemon parks the remembered model (or the default)
on its public port (the remembered model is the one that served last, whether a
control route or a client's request switched to it). The hibernation document
reads `sleeping`, nothing is loaded, and the first inference request loads it as
a wake does (its credentials are read then).

A model the catalog cannot plan — a default row that
cannot start as it is set up, such as an Edge0 folder without its files or a
Strata row without its pack that an update kept — parks the fallback model in
its place, as a start that failed does (see below). So a request that names no
model loads a model that starts.

This is what the app's start at login and a Quit
followed by a relaunch leave. An ordinary unload parks a cold load for the first request,
including on an idle daemon restart. A conditional unload holds the model stopped until
an explicit start. A model removed from the catalog is
forgotten when the new catalog is installed: the last-model file that names it
is removed and a port that sleeps on it stops, so neither a restart nor the
window's Start offers it again.

`--release-stderr` points the daemon's standard error at the null device once it serves; the app
passes it, because it reads the stream through a pipe only to learn why a start failed (see
`daemon-start.log` under "Desktop app"). With it, and a log folder, the daemon leaves its last
words in `daemon-last-words.txt` when it ends on an error. Run by hand in a terminal, leave it out
and the daemon keeps writing there.

Running the launcher without
arguments opens a daemon-backed TUI session; a daemon created for that session
is shut down when the session ends.

A minimal headless build omits both tray and host-performance integration:

```bash
cargo build --release --locked --no-default-features
```

Use `--no-default-features --features host-performance` when a headless build
should retain the D-Bus CPU performance guard. The guard is a protection, not a
precondition. On a PC with no system bus or no power-profiles service the daemon
starts models without it (`[settings].performance_hold`, default `"best_effort"`)
and says so once, in plain words, as a `host_performance_lost` event at the
severity `warn`, with what the system said in the daemon log; `"required"`
refuses the start instead.

`app --no-tray` suppresses tray
integration at runtime; it still owns its daemon. No model is started merely to
validate a build or configuration.

## Commands

`ib` is the one binary behind every interface. The launcher
(`start-inference-brain.sh`) runs it with the checkout's catalog; `ib help`
prints the full command list. The commands that change the model are under
[Model controls](#model-controls). The others:

| Command | Meaning |
| --- | --- |
| `status` | Print `GET /status` |
| `telemetry`, `stats`, `events`, `requests`, `logs` | Print the matching read route of the [control API](control-api.md) |
| `hibernation` | Print the hibernation policy and status; `hibernation settings` opens its editor |
| `tui` | Open the terminal dashboard on the running daemon |
| `models` | List the catalog's models, one tab-separated row each; needs no daemon (it reads the catalog [looked up as below](#which-catalog-a-command-reads)) |
| `gateway token` | Print the public inference port's bearer token, read from the OS keyring (credential `gateway-token`), to this terminal: how an operator hands the token to a client of the port (R-8). It is the one sanctioned door the value passes through; it reaches no event, log, control answer, `Debug` or `Display`. Needs no daemon, and a keyring that holds a token; a locked keyring asks its owner first |
| `uninstall-data [--yes]` | Print the folders the product keeps for this person; `--yes` deletes them |
| `health` | Operator report: whether the daemon answers, the model and approval sidecar, the GPU, and whether the fallback model is ready |
| `doctor`, `print-env` | Validate the catalog and print the resolved configuration; `doctor` prints a `request_telemetry=` line per row and `note:` lines on stderr |
| `launch [--preset NAME] [--port PORT] <model> [server args]` | Run a model's backend in the foreground, without a daemon; the launcher's `[opts] <model>` form runs it. Before it starts the backend it prints the same `note:` lines on stderr as `dry-run` (below), the `R-02:` and `R-10:` ones included |
| `dry-run [--effective]` | Takes the arguments of `launch`, prints the command with its environment, `@credential:` markers included, as the catalog wrote it; reads no credential and starts nothing |
| `performance-run [--application-id ID] [--reason TEXT] -- COMMAND` | Run `COMMAND` under the D-Bus CPU performance guard that also protects backend processes; exits with the status of `COMMAND` |
| `migrate (--out PATH \| --in-place) [--rename runtime_mode_profile:OLD=NEW]... [--overlay PATH]` | Rewrite the catalog (`--config`, a v1 catalog without `schema`) as a schema 2 catalog, see [Migrating a catalog](#migrating-a-catalog); reads no daemon and loads no catalog beyond checking the result |
| `profile set KEY FIELD=VALUE [--write]` | Set one knob of a schema 2 row's typed profile (`FIELD` such as `sampling.temperature` or `placement.gpu_layers`), see [Editing a profile](#editing-a-profile): prints the launch command and the speed-history and prompt-cache ids before and after, and changes the catalog (`--config`) only with `--write`; reads no daemon |
| `import-history [--dry-run] <FILE>` | Fold a schema 1 speed history (`FILE`) into the profiles of the catalog (`--config`) and create `<log dir>/telemetry/model-speeds.json` from it, see [Importing from a v1 layout](#importing-from-a-v1-layout). Never replaces a history that is there, refuses while a daemon runs (it answers on the control socket or holds the history's writer lock), and needs no keyring, network or GPU. `--dry-run` reads the same file, makes the same checks and prints the same report, but writes nothing |
| `mode <name>` | Relaunch the running model in a runtime mode; only llama.cpp rows with a `runtime_mode_profile` support it — a built-in profile (`qwen`, `qwen38`, `qwen40b`) or one the catalog declares as data, see [Configuration](configuration.md#runtime_mode_profilesname) |

The long lines of the table, in detail:

- `uninstall-data [--yes]`: the folders it prints are the data root (models, engines,
  logs, downloads), the settings folder beside `app.toml`, the user catalog's folder
  and, on Windows, the control socket's folder `%ProgramData%\IB-<hex>`. `--yes`
  deletes them with everything in them, paths beyond 260 characters included, and
  fails naming each folder it could not delete. It reads no catalog and talks to no
  daemon (quit the app first); the gateway key in the keyring or Credential Manager
  stays, and so does a model file added from another folder. The Windows uninstaller
  runs it when its box "Also delete models, engines and settings" is ticked, see
  [Hosted packages](development.md#hosted-packages).
- `doctor`, `print-env`:
  - `doctor` prints one `request_telemetry=` line per catalog row after its `model`
    line: `  model <key> request_telemetry=engine request_telemetry_source=<source>`
    when the engine reports request figures and from which source, or
    `  model <key> request_telemetry=gateway_only request_telemetry_reason=<code> request_telemetry_detail="<sentence>"`
    when it does not. Then only the public port's own counts exist, and the reason
    is the one the backend kind declares, the same words `GET /status` carries in
    `request_telemetry`, see [Request telemetry](control-api.md#request-telemetry).
  - `doctor` also prints a `note:` line on stderr for each launch it validated that
    ignores part of a preset. One `note:` per kind:
  - a `strata` or `polystrata` row whose runtime directory holds the engine of the
    other variant of the Strata family, a warning that never fails the run (a
    runtime directory the rule cannot read says nothing).
  - a `strata` row whose `--mtp` folder is missing or incomplete, naming the folder
    and the file, because the launch then runs without its draft layers, slower
    (the start records the same sentence as a `draft_layers_unavailable` warning,
    see [Strata models](configuration.md#strata-models)).
  - each `served_model_id` **shared** by rows of the catalog — a family name, with
    the count of rows that carry it, a note and never a refusal.
  - a catalog row whose artifact is a GGUF that exists and breaks a rule that needs
    a **fact of the model file**: `R-02:` when the block of the K/V cache type the
    launch states does not divide the attention head the file states
    (`R-02: head size 80 is not a multiple of q8_0's block of 32`). And `R-10:`
    when the launch asks for speculative decoding by MTP
    (`--spec-type draft-mtp`, alone or in a comma list or a repeated option) from
    the main file and the file announces no MTP head (no
    `<arch>.nextn_predict_layers` above 0 and no `blk.N.nextn.*` tensor). A launch
    that names a draft model of its own takes the head from that file and gets no
    `R-10:`.
  - The file is read only as far as its metadata and its tensor names, and only for
    a row that states a K/V cache type or asks for MTP (a header with a large
    vocabulary is megabytes), a note and never a refusal. A row whose artifact is
    missing, is not a GGUF, or cannot be read gets nothing at all, because the
    state of the file is then unknown; see
    [Configuration](configuration.md#validate-before-launch).
- `dry-run [--effective]`:
  - `--effective` prints the command as the daemon spawns it behind its gateway
    instead: the engine on its private port, with the metrics flag where the
    engine has one, and without the staging transport option.
  - The private port: `--host 127.0.0.1 --port <private>` at the end, replacing the
    row's host and port; `<private>` is the first choice, public + 10000, and the
    daemon takes another when that one lingers.
  - It shows only what needs no daemon: the options the daemon adds for the
    conversations (their slot directory, the stage directory of a staged cache
    write), the ones it takes out when the cache directory is unusable and
    NInfer's request log depend on the cache directory, the conversation policy
    and the log directory of a running daemon. So they are not shown.
  - A `--slot-save-path` the catalog row renders for an enabled prompt cache is
    part of the command and stays.
  - The private port needs a published port, so `--port 0` is refused.
  - `--effective` is read as an option wherever it stands, like `--preset`, so it
    cannot be passed on to the server; without `dry-run` it is refused.
  - A `note:` line on stderr for each source of the launch the backend ignores
    (a preset argument for vLLM), also with `--effective`.
  - Where the launch states a K/V cache type or asks for MTP, one `R-02:` or
    `R-10:` line for a rule of the model file the launch breaks
    (`note: R-02: head size 80 is not a multiple of q8_0's block of 32`), a
    warning that changes neither the command nor the exit status. The numbers are
    the GGUF file's, whose metadata `dry-run` reads for that, as far as the rule
    could look and not at all for any other launch.

Control commands connect to the socket named by `INFERENCE_BRAIN_SOCKET`, or to
the default path; see [Runtime data](#runtime-data).

A command shown here without arguments takes none: `ib status extra`,
`ib events --bogus` and `ib version extra` are refused with the command's usage
line and exit 1, like an unknown command, so a mistyped option is never ignored.

### Which catalog a command reads

The commands that read the catalog (`models`, `doctor`, `print-env`, `health`,
`dry-run`, `launch`, `import-history`, `migrate`, `profile`, `daemon` and the
session of a bare `ib`) look for it in this order, and the first place that names
one wins, so a service or a shell profile finds it from any directory:

1. `--config PATH`;
2. the `INFERENCE_BRAIN_CONFIG` variable (an empty value is unset; a relative path
   is read from the current directory);
3. `inference-brain.models.toml` in the current directory, **when it is there**: it
   is the catalog every earlier version read, and a catalog the desktop pinned never
   takes the place of the one you are standing by;
4. the catalog `app.toml` pins: its `config` key
   ([`app.toml`](configuration.md#apptoml)), which the desktop app writes. A
   relative `config` is below the file's `workdir`. A pin to a catalog that is not
   there, and an `app.toml` that cannot be read, are passed over;
5. for a command that only reads (`models`, `doctor`, `print-env`, `health`,
   `dry-run`), the catalog the running daemon names: `configuration.catalog_path`
   of its [`GET /status`](control-api.md), asked once with a one-second patience.
   A command that writes a catalog or starts something (`launch`, `daemon`,
   `import-history`, `migrate`, `profile`, the bare `ib` session) never takes its
   catalog from a daemon.

When none of them names a catalog, the command fails on the file in the current
directory, as before, and adds a `note:` that says how to name one.

**A command that writes a catalog or state, or starts something, names the catalog
before it acts.** `migrate`, `profile`, `import-history`, `launch`, `daemon` and the
bare session print one line on stderr first, unless you typed the path with
`--config`:

```text
note: catalog /home/me/.config/inference-brain/inference-brain.models.toml (from app.toml /home/me/.config/inference-brain/app.toml)
```

A write that resolved from the variable or from the `app.toml` says so in that
line (`from INFERENCE_BRAIN_CONFIG`, `from app.toml <file>`), and one run in a
folder with its own catalog says `from the working directory`. To change a
particular catalog, pass `--config PATH`.

`ib --verbose <command>` (before the command, so that `ib launch <model> --verbose`
still passes the word to the server) prints the same line for every command, and
the places that were passed over and why (a pin to a catalog that is not there, an
`app.toml` that cannot be read).

`ib doctor` prints that line by itself whenever the catalog came from the variable,
the `app.toml` or the daemon: a catalog you typed (`--config`) or the one in the
current directory is not announced there.

`ib status`, `stop`, `switch` and the other control commands load no catalog; they
need only the socket. `ib version` (also `ib --version`, `-V`) prints the version and
needs neither: it is how a fresh install is checked before any catalog exists.

### Migrating a catalog

`ib migrate` rewrites a v1 catalog (no `schema` key) as a [schema 2](configuration.md#modelsprofile)
catalog without changing a row. It puts `schema = 2` in front of the file (after a byte order mark,
in the file's own line ending) and replaces the values a rename names; every other byte, comments,
spacing and each row's `args` included, is the file's own. The result must load as a catalog, so a
file that cannot (a value the reader does not know, a missing key) is refused with the reason and
nothing is written.

```bash
ib --config inference-brain.models.toml migrate --out /path/to/new/catalog.toml
ib --config inference-brain.models.toml migrate --in-place   # a retry after a failed rewrite reuses the backup if it is identical
ib --config old.toml migrate --out new.toml --rename runtime_mode_profile:OLD=NEW --overlay old.local.toml
```

- `--out PATH` writes a new file; an existing one is never replaced, and the input is never
  touched. Missing directories on the way are created (private).
- `--in-place` (alone, or with `--out` naming the catalog) rewrites the catalog where it is. The
  backup is written first, as `<catalog>.v1.bak` beside it. A backup that is already there is
  kept when it is a byte-for-byte copy of the catalog (a run whose rewrite failed left it);
  any other file at that name stops the command before anything changes. `--out` naming the catalog without `--in-place` is refused.
  A file changed by someone else while the command runs is not overwritten.
- `--rename runtime_mode_profile:OLD=NEW` (repeatable) replaces the value `OLD` of that key in
  every row with `NEW`, in the quotes the file used. The reader accepts no aliases, so a profile
  spelled differently migrates only when told what to call it. `NEW` is a catalog key (ASCII
  letters, digits, `.`, `_`, `-`) — a built-in profile name, or the name of a
  [`[runtime_mode_profiles.<name>]`](configuration.md#runtime_mode_profilesname) table the migrated
  file declares; the only key a rename may name today is `runtime_mode_profile`.
- `--overlay PATH` copies the machine overlay to `inference-brain.local.toml` beside the new
  catalog, where the loader looks for it; the source is only read, and an overlay already there is
  never replaced. If the copy fails after the catalog was written, the error names the file that
  was written.
- A file that a rewrite could not reproduce byte for byte (mixed line endings, a multi-line string
  whose line endings differ from the file's) is refused: make them uniform first. The same check
  is what lets the editor insert keys into the migrated file later.

It prints the rows, each rename and the number of rows it changed, and the rows no rename touched.

A catalog reads its relative paths, `${config_dir}` and the overlay `inference-brain.local.toml`
beside itself, and `ib migrate` rewrites none of them. Written to the directory the input is in
(`--in-place`, or `--out` beside it) the migrated catalog builds the same launch commands by
construction. Written to another directory it resolves them there, so the command prints a `note:`
line on stderr for each relative path setting and each use of `${config_dir}`, for an overlay
beside the input that was not copied, and a closing line naming the two directories. Make those
paths absolute or move the files they name, and copy the overlay with `--overlay`. A `--rename`
that matched no row is noted too. Through the launcher (`start-inference-brain.sh migrate ...`)
the command runs where you are, so a relative `--out` or `--overlay` is relative to your directory.

### Editing a profile

`ib profile set KEY FIELD=VALUE` sets one knob of a row in a [schema 2](configuration.md#modelsprofile)
catalog. `KEY` is a model as `ib launch` takes it, and `FIELD` a place of the typed profile as the
catalog names it (`sampling.temperature`, `reasoning.mode`, `placement.gpu_layers`, `kv.k`,
`slots`, `max_output_tokens`, ...). The row's engine decides which exist, and an unknown one is
refused with the list.

The edit is a lift: the raw arguments of `args` that state the field, and
the fields that go with it (`kv.v` takes `kv.k`; the slots take their count, policy and context),
move into the row's profile, and the field takes the value. Every other argument keeps its value
and its place.

A lift changes how the row is spelled, never what the engine does, so it refuses
what it cannot move without a change: an argument of another name that sets the same thing
later in the command, a tensor-override order the profile cannot reproduce, a value the option
does not take. The lift of a context that an engine states as a ceiling (NInfer, vLLM) moves the
row's `context` key into `context_per_slot`, and the key leaves the row in the same edit.

```bash
ib --config inference-brain.models.toml profile set my-model sampling.temperature=0.6
ib --config inference-brain.models.toml profile set my-model placement.gpu_layers=40 --write
```

It prints the launch command of the row before and after (as `ib dry-run` prints it: the default
preset, paths expanded), what the lift took out of `args`, and the two identities of the launch
before and after. Each identity is computed from its command: the speed-history profile id (the one the model
history files its measurements under) and the prompt-cache identity (what a saved cache fits).

Sampling, reasoning and the output length are in neither, so an edit of those prints `identity unchanged`; any other
edit starts a new speed history and leaves the saved prompt cache unusable, and the two lines say
so before anything is written. Without `--write` that is all: the catalog is not changed. With
it the catalog is written through the same guarded replacement as the other editors (a file
changed by someone else meanwhile is not overwritten), keeping its permissions. An edit that
leaves the catalog as it is says so and writes nothing.

- The file is what is edited and what the lift reads: `${model_dir}` and `${config_dir}` stay as
  written, in `args` and in the profile, and a path you type is written as you typed it. Only the
  command printed on screen shows the expanded paths. A value is written in the profile's words
  (`reasoning.budget=-1` is `"unlimited"` for llama.cpp) and a whole number as a number.
- A catalog without `schema` is refused ("run `ib migrate`"); this never converts a file. A model
  that the user catalog defines (its row wins over the catalog being edited) is refused.
- Comments, key order and every argument that stays are kept. An edit that only gives a field the
  file already states another value replaces that value where it stands, in the quotes the file
  used, and no other byte changes.
- An edit that removes arguments or adds keys puts the keys it
  adds into the row's `[models.profile]` tables. A comment that stood beside a removed argument
  stays in the list, on a line of its own where the argument was (or still ending the line of the
  arguments that stay on it), and the lines of the arguments that stay do not move. The byte order mark, the line
  endings and a last line without a line end are the file's own. For such an edit a file that a
  rewrite could not reproduce byte for byte (mixed line endings, a multi-line string whose line
  endings differ from the file's) is refused with nothing changed: make them uniform first.
- The result is loaded as the daemon will load it before anything is written, from the text: the
  catalog's path only names the directory its relative paths, `${config_dir}` and the overlay
  resolve in. Nothing is staged on disk, so a run without `--write` works in a read-only directory
  and leaves it as it was; an edit that gives a catalog the loader refuses is refused with the
  reason.

The same path is a product action: `ProductAction::ApplyProfileEdits { key, edits, catalog_revision }`
 takes a list of typed knob edits (`{field, value}` pairs, the shape the profile preview
stages) and applies them to the row `key` through the shared lift (`profile_edit::apply`), writing
the candidate through the service's catalog binding: the catalog the daemon names, validated before
it is published. The action and `ib profile set` are two doors of one engine (`profile_edit`: the
lift, the text edit, the check for a catalog without `schema` and the check for a row another layer
redefines). The model-detail screen still sends `edit_model` and switches to this action in a
later task. Every refusal is typed and happens before anything is written:

- a preview that was made from another text than the catalog holds now (the action carries the
  preview's `catalog_revision`; a caller that sends none is held to no preview) is refused with
  "changed since the preview was made", so the owner never gets other arguments lifted than the
  ones the preview showed;
- a catalog without `schema` is refused naming `ib migrate`;
- a row the user catalog also defines is refused with the words `ib profile set` uses, because
  the user catalog's row wins as a whole and the edit would change a file and nothing the daemon
  runs. The candidate is loaded as the daemon loads it (the machine overlay and the user catalog
  the daemon names, from the text), and a catalog the loader refuses is refused with the reason;
- a moved binding refuses the write, and so does a file that changed while the validator ran.

Edits that leave the catalog as it is (an empty list, or values the row already states) write
nothing: the job ends with "Model profile unchanged" and the file keeps its inode and its time.
The file keeps its comments and its bytes outside the edited row. The row is found by its catalog
key: unlike `ib profile set`, which resolves an alias or a file name, the action takes the key
the preview answered with. A fresh starter catalog — the file the product writes on first open,
and `inference-brain.models.toml` — is written `schema = 2`, so the path applies to it out of the
box; an existing user catalog is never migrated silently. The tests are in
`product::service::profile_edit_tests` and `product::service::profile_apply_tests`.

The engine a model row runs on moves with `ProductAction::SetModelEngine { key, runtime }`
(UI8, `product::service::set_engine`); the model page's Engine select sends it after its own
confirm. `runtime` names a registered runtime of the product snapshot — managed, adopted, or
configured by the catalog itself.

The service refuses, before anything is written and in typed
words:

- an unknown row ("model `x` is not registered");
- an unknown runtime ("runtime `x` is not registered");
- a runtime whose program is no executable file ("runtime executable ... does not
  exist" — the same reading the Engines screen calls *Program missing*);
- a runtime whose kind cannot read the row's model file (the support matrix's `model_formats`: a
  GGUF file goes to the llama.cpp builds, a Strata pack stays with Strata, NInfer's artifact with
  NInfer);
- and a row the user catalog redefines (the words `ib profile set` answers with, since the
  candidate is loaded as the daemon loads it).

The write touches only `backend_kind` and `backend_runtime` of that one
row — the keys `edit_model` is pinned never to write — and keeps every other byte of the file as
it was (`config_edit::replace_engine`). The speed history's profile id and the prompt-cache
identity digest the backend and the runtime's program, so the old engine's history and saved
conversations stay under the old profile and the new engine starts fresh; the result line says
so, and the model page's confirm repeats it. A running model restarts onto the new engine only
when the person confirms the restart. The tests are in `product::service::set_engine_tests`.

### Images on a model row

`ProductAction::SetVision { key, on, file }` (`product::service::vision`) is the one switch of
"Understand images (Vision)", for every engine that can read images. What it does is the engine's own
declaration (`BackendCapabilities::vision`), written into the row of `key`:

| Engine | On | Off |
| --- | --- | --- |
| llama.cpp | the row's `mmproj` names the reader, and a typed `vision.projector = "off"` the row states goes back to `"auto"` | `[models.profile.vision] projector = "off"`, `mmproj` stays, so on finds the file again. A catalog without `schema = 2` cannot hold the typed word, so there the `mmproj` key leaves the row (the file stays on disk, and on finds it beside the model or by its pin). A reader named by URL (`--mmproj-url <url>` or `-mmu <url>` in `args`, which nothing typed stops) leaves `args` with its value |
| Strata | `mmproj`, and what a launch with images needs in `args`: `--vision`, `--image-max-tokens 1024` and `--vram-reserve-mib` (the setup's figure for the largest card, 2717 MiB at the least), each only when the row lacks it | `--vision` leaves `args`; `mmproj` and the two companions stay |
| NInfer | `--vision` is added to `args` (the weights carry the reader) | `--vision` leaves `args` |
| Edge0 | `mmproj`, and the pair `--strata-arg --vision` appended to `args` unless the row states the flag behind the wrapper already; nothing else, because the reader runs on the processor (no image bound, no reserve). The launcher writes the engine's launch template from these two words (`launcher::reader_template`) | the pair leaves `args`, every other word behind `--strata-arg` stays where it is; `mmproj` stays |
| vLLM, FreeToken, PolyStrata | refused with `vision_no_switch`: the engine decides by the model, or reads no images | |

Edge0's "On", the flag behind the wrapper: in either spelling, `--strata-arg --vision` or
`--strata-arg=--vision`; a bare `--vision` is no word of Edge0's, and in
`--strata-arg --strata-arg --vision` the wrapper takes the second `--strata-arg` as its word. One
reading, `launch::vision::states_images` over `launch::argv::wrapper_words`, for the launch, the
launcher's reader template and this edit in `product::vision_wrapped`.

A raw `--mmproj <path>` (or `-mm`, or `--mmproj=<path>`) in `args` moves into the `mmproj` key first,
because the typed `off` is refused next to it; the path is kept as it was written, and no other
token of `args` moves. A row that already is as asked is not written ("Images were already as asked"),
so on twice and off twice are one change each. The edit is written into the catalog **text**
(`product::vision_edit`): comments, the order of the keys, spacing, other rows and line endings stay,
and a file the render cannot reproduce byte for byte is refused with nothing written. It goes
through the pinned `Operation` like every catalog change (validator, atomic write, a moved
binding or a changed file refuses it). The action stops and starts nothing: the caller restarts the
model once, and the window's bar says so before it applies.

"On" is the one action that fetches what is missing. It finds the picture reader, in this order and at
the first hit:

1. the file the row's own `mmproj` names, when it is there;
2. `file`, the projector file the person chose ("Choose file…"), which must be there (and, named like
   a GGUF, whole) and is **always taken as given**: no fact of the two headers is strong enough to
   refuse a choice;
3. the one a shipped pair pins for the model (`[candidate.projector]`). The row of a model that is a
   folder (Edge0's) names the folder, so it finds the pair of its repository by the folder's own
   path (`<owner>/<name>`); the file is fetched into that folder of the models folder;
4. a `mmproj*.gguf` beside the model file (inside the folder, for a model that is a folder) **that is the model's own**: its name, with `mmproj`, the
   quantisation words and the marks taken out, is empty or part of the model file's name (so
   `mmproj-gemma-3-27b-it-F16.gguf` for `gemma-3-27b-it-Q4_K_M.gguf`, never
   `mmproj-gemma-3-12b-it-F16.gguf`). One reader that qualifies by its name is taken whatever its
   header says (a legacy LLaVA converter wrote CLIP's own width there). Readers that differ in more
   than the quantisation are told apart by the header, the one that projects to the width of the
   model's embeddings (`clip.vision.projection_dim` against `<arch>.embedding_length`) being the
   model's, and are none of them when that does not single one out (a folder shared by several models
   gives none; the search goes on). Among the quantisations of one reader the engine's wanted list decides (F16 then BF16 for llama.cpp, BF16 then F16 for
   Strata), then the larger file;
5. the projector files of the repository the model came from (`[models.source].repo`, else
   `model_ref`), chosen by the wanted list and then the larger file, downloaded and verified against the SHA-256 the hub publishes,
   through the transfer of every model download (cancellable. A digest that disagrees leaves no
   file and no change of the row; a file of that name and size already in the models folder is not
   fetched again).

Three refusals, each with a code the window words itself and the file untouched:

- `no_projector_found`: nothing was found; the window offers "Choose file…", which sends the
  same action with `file`.
- `vision_encoder_missing`: a Strata whose install has no `engine/strata-vision`, or an Edge0 whose
  install has no executable `edge0-strata/build/strata-vision` (`.exe` on Windows), checked before any
  byte is fetched and before the reader is looked for. The sentence says "reinstall {engine} under
  Engines": an Edge0 installed before the reader program was part of it is made whole by the reinstall of
  the same version.
- `vision_engine_too_old`: a llama.cpp the product installed whose build does not know the model's
  picture reader and would end at the start. Muse 1.5 Glimmer needs `b13489` or newer, which
  every pinned build is but the Linux ROCm one; its text runs on older builds too. A model that was just added keeps images off for the same reason.

Edge0's check is the launcher's own (`launcher::reader_template::missing_program`:
the same program next to the registered one, the same test), so the switch refuses what a start would
refuse. A row that states `--strata-dir` and an install the product did not make (its program is not
below the product's `runtimes` folder) are the person's own, and neither the switch nor the start
refuses them. The job's error code carries no engine; a window names the engine of the row. The job's result is
`{"model": <key>, "vision": "on" | "off", "changed": <bool>}`.

A model that was just added gets the same default without the click, when its reader fits easily
(the design "Vision by default", section 3.2). The row is looked at once it is written — after a
Hugging Face download, and after `RegisterModel` — and nothing is done for an engine with no
automatic default (NInfer, and the engines with no switch) and for a row that reads images already.
The model's own chat template is no reason to skip it, because a template that names no image
proves nothing (MiniCPM-V, InternVL and Phi-3.5-vision). The reader is looked for as above (a file
reaches its folder only, a download the repository's listing too), and **nothing is fetched unless
images come on**. The default, per engine:

- llama.cpp: the resident fit of the row (its own memory, the file's header, the
  largest card emptied less its reserve) says `gpu` both without and with the reader's bytes. A
  mixture-of-experts model that is larger than the card also gets it: it runs partly in system
  memory either way, and the engine's fit makes room for the reader.
- Edge0: always, because its reader is a program of its own on the processor and takes nothing of
  the card (about 1 GB of system memory); only a missing reader program (the install is refused
  with `vision_encoder_missing`, kept as the add's `vision_error`) or no reader to find stops it.
- Basalt: always when the pack holds a picture reader (its `vision/mmproj` section), which costs the
  card nothing at rest.
- Strata: the row states a `--vram-reserve-mib` of at least 2048 and no `--batch` or `--slots` of
  two or more (the reader starts on demand inside the reserve). A Qwen4 model needs no stated
  reserve on a card of 16 GB or more, and a Muse model none where the card holds its file, its reader
  and 5 GiB; "on" writes the reserve.

The result of the download carries
`"vision": "on" | "off" | "failed"`, and for `failed` `"vision_error"` with the words; the add itself
stays as it was, and `RegisterModel`'s result carries the same word when there is one. "Also delete the
model file" deletes the row's reader too when it lies in the model folder and no other row, archived
or not, names it.

What the page is told of the switch is `vision` of each model of the product snapshot
(`ModelSummary.vision`, absent for an engine this build does not know): `{"switch": "projector" |
"flag" | "own" | "none", "can": true | null, "reader": {"bytes": <number or null>,
"here": <bool>, "on_demand": <bool>}}`. The fields:

- `projector` is llama.cpp and Strata (a reader file; Strata's flag is written beside
  it), `flag` is NInfer, `own` the engines that decide by the model and `none` PolyStrata.
- `can` is `true` when the row names a reader (or a projector URL), one lies beside the model file
  or a pair pins one (for NInfer: the row states `--vision` or its `capabilities` hold `vision`),
  or the model file's own chat template names an image part; else `null`. It is never `false`: a
  template that names no image proves nothing, and a reader beside the model or in its repository
  is what decides, so the switch stays live and "on" looks for the reader.
- `reader` is what "on" would load: the file the row names or the one beside the model
  (`here: true`, its size), or a pinned one that is to be fetched (`here: false`); absent when "on"
  has to look for it.
- `on_demand` is `true` for an engine that starts the reader with the first picture and
  stops it after a while without one, so that it holds no GPU memory between pictures (Strata, one
  request at a time). A Strata row with `--batch` or `--slots` of two or more, and llama.cpp, keep
  the reader on the card (`false`, and for a service that does not say).
- `on_processor` is `true` for an engine whose reader is a program of its own that runs on the
  processor for as long as the model runs and holds no GPU memory at all (Edge0's, which its launch
  template names); it is `false` for every other engine, and for a service that does not say.

The word `null` of the daemon's
`/models` row (`vision`) says whether the launch reads images **now**; this says what the switch can do.

The picture reader the model page has staged but not applied is counted by the profile preview
(`DesktopCore::profile_preview_staged(key, edits, args, reader)`, `edits` the fields to set and the
fields that leave the row (`StagedEdits`), `reader` being `{"on": <bool>,
"bytes": <number, optional>}`). The estimate and the fit count the bytes for the projector when on, none
when off, and nothing at all (no figure, never zero) for an on with no size. The memory check at the
restart stays the gate. The tests are in `product::vision_tests`, `product::vision_edit_tests`,
`product::service::vision_tests`, `product::service::hf::vision_hub_tests`,
`product::service::remove_reader_tests` and `desktop::preview_reader_tests`.

### Moving every model of an engine

`ProductAction::MoveModels { from, to }` (EN5, `product::service::move_models`) moves **every**
model row that runs on the runtime `from` onto the registered runtime `to`, for the owner who
installs a build beside their own, or takes an engine out, and should not open eleven model pages.

A row runs on `from` when the catalog, loaded as the daemon loads it (catalog, user catalog and
machine overlay), says so: its `backend_runtime` names `from`, or it names none and the default id
of its adapter is `from`.

The rows are written as `SetModelEngine` writes one (`backend_kind` and
`backend_runtime`, through `config_edit::replace_engine`), one after the other on the same text.
The validator sees one candidate and the file is written **once** — either the old text or the whole
new one, through the binding like every other catalog write (a moved binding or a file that
changed meanwhile refuses the write). Nothing else of a row changes: each model keeps its
settings, and as for one row the speed history and saved conversations of the old engine stay
under the old profile while the new engine starts fresh.

- A `to` that is not registered (`runtime `x` is not registered`) or whose program is gone
  (`runtime executable ... does not exist`) refuses the action whole. So does a `to` equal to
  `from` (`same_runtime`), a `from` no row runs on (`no_models`), and a catalog or text edit the
  loader refuses. `from` needs no registration: rows that name an engine that is gone are what the
  move is for.
- The per-row refusals of `SetModelEngine` keep **that row** where it is and name it with a stable
  code, while the other rows move. The codes: `cannot_read` (the kind of `to` cannot read the row's model file;
  a row of the target's own kind always can) and `shadowed` (the user catalog redefines the row, or
  defines it alone, so the edit would change a file and nothing the daemon runs).
- When **no** row can move, the job fails with `ProductError::ModelsNotMoved` and changes nothing;
  its `result` is `{"error_code": "models_kept", "from", "to", "kept": [{"model", "code"}]}`.
- Otherwise the result is `{"from", "to", "backend", "moved": [keys], "kept": [{"model", "code"}],
  "running": [keys]}`. A model that is running right now is moved in the catalog too and takes the
  engine at its next start (`running` names it); no model is stopped, started or restarted.

The Engines screen offers it in two places. In the remove dialog, after the service refused the
removal with `runtime_in_use` and another build of the same engine kind is registered (a managed
one first, else the first that works), the primary button *Move all N to <build> and remove* sends
`MoveModels` and then the removal. If some rows were kept it does not remove, lists them by the
names the Models screen shows with the reason, and stays open. On a build's card, *Move models
here from <source>* (an engine of the same kind with models on it) asks first, saying that each
model keeps its settings and that a running model changes at its next start. The tests are in
`product::service::move_models_tests`, `desktop/ui/src/screens/engines/__tests__/moveModels.test.tsx`
and `desktop/ui/e2e/engines-move-models.spec.ts`.

### Removing an engine the catalog configures

The entry of an engine the catalog configures itself leaves the configuration with the same
`ProductAction::RemoveRuntime { id, delete_files: false }` the list's removals use (owner
feedback F13, `product::service::remove_configured`); the Engines screen sends it from
*Remove from configuration…*, in the row's menu and in the engine's panel. The state file decides
which kind the id is: a managed or an adopted registration is taken out of the registrations, as
before; nothing registered, and the block is an engine of the configuration, whose
`[backends.<id>]` block is the entry. Refusals, each with a stable code the failed job carries in
its `result` beside its words, which the window words in English and German:

- a model row of the **effective** catalog runs on it — the rows of the catalog, the user catalog
  and the machine overlay, loaded as the daemon loads them, so the answer is what would stop
  running. The code: `RuntimeInUse` (`runtime_in_use`) names up to five rows in its words and
  counts the rest ("and N more"), and carries `models` (the same names) and `total` in the job's
  `result`. This is one rule for a managed, an adopted and a configured runtime, made before any
  file is touched;
- the files were asked for (`delete_files: true`): `ConfiguredFilesProtected`
  (`configured_files`) — such an engine's files are the owner's, in a place the product does not
  own, and nothing here deletes them, as for an adopted one;
- the **machine overlay** sets its program: `ConfiguredRuntimeInOverlay`
  (`configured_in_overlay`). The loader refuses an overlay entry whose catalog block is gone
  (`ConfigError::UnknownLocalRuntime`), so taking the block out would stop the whole catalog
  loading. One change reads and writes one file, and the overlay is the machine's own file, which
  this service never writes: the refusal names the file and the `[backends.<id>]` entry to take out
  of it first, and the catalog is left untouched;
- the **user catalog** defines the engine as a `[backends.<id>]` block of its own, which wins whole
  over the catalog being edited: `ConfiguredRuntimeShadowed` (`configured_shadowed`). Removing the
  block here would change nothing the daemon runs, and the winning file is one this app never
  writes — the same reading `SetModelEngine` makes of a row the user catalog redefines;
- the text without the block would not load as the daemon loads it: `ConfiguredRuntimeUnreadable`
  (`configured_unreadable`), naming what the loader said.

The write takes the block out of the catalog text with the existing `remove_backend_table` and goes
through the binding like every other catalog change: the validator on a staging copy, the atomic
write, the snapshot told. Every refusal leaves the file byte for byte as it was; no removal ever
touches a model row, a state file, a runtime folder, the overlay or the user catalog. The window
leaves the entry **enabled** for an engine of the configuration even where it counts models on it,
because the service judges the whole effective catalog and the page sees only the snapshot's rows.
The refusal lands in the open dialog with the names and the hint that a model moves to another
engine on its page (the Engine card) or is removed. The tests are in
`product::service::remove_configured_tests`; the Engines page's own in
`desktop/ui/src/screens/engines/__tests__/removeConfigured.test.tsx` and
`desktop/ui/e2e/engines-remove-configured.spec.ts`.

### Importing from a v1 layout

A v1 layout is the set of files an earlier installation of this program kept: a catalog without
`schema`, a speed history, the last-model file, the hibernation and dashboard preferences and the
learned expert profiles. Nothing is read from it automatically. Every file is copied, never moved,
so the v1 files stay where they were and going back needs no restore. Do this before the first
start of the daemon, because the importer writes into an absent history only:

| v1 file | Goes to | How |
| --- | --- | --- |
| Catalog and machine overlay | beside the new catalog | `ib migrate`, see [Migrating a catalog](#migrating-a-catalog) |
| Speed and energy history, `telemetry/model-speeds.json` in its log directory | `telemetry/model-speeds.json` in the log directory (see [Runtime data](#runtime-data)) | `ib import-history`, below |
| Last-model file (one line) | the last-model file (see [Runtime data](#runtime-data)) | `cp` |
| Hibernation preferences, `hibernation.json` (mode 0600) | `hibernation.json` beside `app.toml`, see [Runtime data](#runtime-data) | `cp -a`, which keeps the mode |
| Dashboard preferences, `tui.toml` | `$XDG_CONFIG_HOME/inference-brain/tui.toml` | `cp -a` |
| Learned expert profiles, `expert-profiles/*.experts` in the prompt-cache directory | `expert-profiles/` in this catalog's `prompt_cache_dir` | `cp -a` (whether a Strata launch reads them is shown only by a launch) |

The saved prompt states and conversations next to them are not copied: a state carries the
identity of the program that wrote it and is not used by another, so the cache starts cold.

```bash
ib --config inference-brain.models.toml import-history --dry-run /path/to/v1/model-speeds.json
ib --config inference-brain.models.toml import-history           /path/to/v1/model-speeds.json
```

A speed history keys its measurements by (model, profile id), and the id is a hash of the launch.
So a history written under another build of the engine holds several ids for one launch that the
catalog launches under a single id today, all with the same label.

`import-history` derives the
profile of every catalog row that renders a command (its default launch: the id and label the
daemon files that row's history under, worked out from the command as the adapter renders it,
without probing an engine) and folds the file into them:

- a stored profile whose model is such a row and whose label is the label of that row's launch moves
  to the launch's id; the profiles that move to one id are pooled: `sessions`, tokens, seconds and
  the electricity block are summed, `peak_vram_mib` and `last_used_ms` take the largest. Pooling
  runs of different engine builds that state the same label is the accepted cost of keeping
  their history;
- every other profile (another label, a model the catalog does not have, a row that renders no
  command) is kept as it was under its own id. The daemon shows it as `other_profiles` of the row
  and keeps it until the global limit of profiles evicts it;
- the result is sorted as the writer sorts, so the same file folded again with the same catalog is
  returned unchanged;
- it is refused, with nothing written, when:
  - `schema_version` is not 1;
  - a model and id are listed twice;
  - a label is over the limit of 1024 bytes;
  - a profile is one the daemon would not load;
  - a profile kept under the id of a launch has another label than the launch and profiles would
    fold into that id;
  - and a sum would not fit its counter.

The report prints the rows merged and the stored profiles pooled into them, the profiles kept, and
the profile count, sessions, tokens, seconds and electricity totals before and after; the totals are
equal, which is the check that nothing was lost. A row that renders no command gets a `note:` line on
stderr.

The new file is created atomically as the daemon writes its own (mode 0600, in a directory of mode
0700 where the command had to make one). The command refuses when that file exists, naming the
path, and has no option that replaces it. And it refuses when a daemon is running, which would
write over the file at its next save: one that answers on the control socket of this environment,
and any one that holds the history's writer lock (`model-speeds.lock` beside the file, taken by
every daemon that can write the history, whatever socket it listens on).

The command takes that lock itself while
it creates the file, so a daemon that starts meanwhile opens the history read-only, and leaves it
free afterwards. `--dry-run` makes the same checks (it only looks at the lock, and makes no file or
directory), so a dry run that succeeds is a run that will succeed.

The log directory is the one `ib`
resolves for a daemon (`INFERENCE_BRAIN_LOG_DIR`, or the default of [Runtime data](#runtime-data)); a
daemon started with `--log-dir` or an `app.toml` `log_dir` is not followed, so name the same directory
with `INFERENCE_BRAIN_LOG_DIR`. Through the launcher (`start-inference-brain.sh import-history ...`)
it is the launcher's, and the command runs where you are, so a relative `FILE` is relative to your
directory.

## Model controls

| Command | Meaning |
| --- | --- |
| `start` | Load the last/default model; leave a serving model alone |
| `switch [--override] <key>` | Replace the current model with a catalog selection; `--override` starts a model the memory preflight refused (`409`), see [below](#memory-preflight-and-the-out-of-memory-killer) |
| `restart` | Restart the current selection |
| `unload` | Stop the model and approval sidecar and allow the next inference request to load a model |
| `stop` / `fallback` | Switch to the configured fallback |
| `shutdown` | Stop the daemon and its owned backends |

These are `ib` commands. The launcher forwards the common
controls; run `start`, `unload`, and `shutdown` with `ib` itself. Per-launch
backend flags belong in the catalog. A configured approval sidecar is an
additional owned backend, not another primary GPU tenant.

Tool calling (`tools` in a request) depends on the engine: llama.cpp serves it
from the model's chat template; vLLM needs a tool-call parser at its start, which
its adapter adds for the model families vLLM has one for and which a row of any
other family states in its `args` (see
[Adapter differences](configuration.md#adapter-differences)).

## The routed switch on the public inference port

A catalog that must never lose a model to a request sets `[settings].gateway_routing = "fixed"`
([reference](configuration.md#settings)): the port then serves the model that runs, and a name
of any other model, a family name while a stranger runs, and a role that asks another mode of
the model that runs are answered 409 `model_not_served` before anything is fenced. That is the
cure for a model that runs without a [GPU lease](control-api.md#gpu-leases) (one started by
hand, or by a program that owns the card) and shares a served id with the catalog's default:
the shared id would evict it.

A catalog whose clients take their model name from somewhere else than the model that runs sets
`[settings].gateway_routing = "loaded"`. The port then serves the model that runs, or the
sleeping one the launch gate would wake, for **any** name, the name of another model of the
catalog and a name the catalog does not have included, and fences, stops and starts nothing for
it.

A harness that changes models through the control socket and names one from the endpoint's list
is the case: with `fixed` its request is a 409 `model_not_served`, with `loaded` it is answered.
The body the backend gets names the id that model serves, so a backend that checks the name is
satisfied; the answer is what the backend says.

The gate's own answers stay (503 while nothing runs and nothing would wake, a stop, a lease), and
so do the token, the body limits and the 400 of a body that names a model twice or cannot be
read. The day's figures count a request under the name it sent
(`GET /gateway/usage`, [the day's figures](control-api.md#the-days-figures-of-the-public-port)),
and the event log says each distinct name once, as a `gateway_request_routed` event, never once
per request.

`GET /v1/models` lists the model the port answers for **first** in every word, so a client that
takes the first name of the list names the model that serves.

The rest of this section is the default, `route`.

A request to the public inference port that names a routable model the port does not answer for
costs a stop and a load: the model that was serving is stopped and the named one starts in its
place, on the same public port. There is one model per public port, so this is a lifecycle
mutation of the endpoint and not a per-request event.

The switch is **fence then drain**: the endpoint is fenced first (nothing new is admitted on the
model that runs), the port then waits for what is already running to end. Only on that quiet
fenced endpoint the host is asked — once per round of that attempt, concurrent requests naming
the same target joining it and asking nothing — to read the credentials, run the memory
preflight and start the switch.

A switch never cuts a stream that is already answering, and it cancels nothing that is waiting:
the fence advances no epoch, so a request queued when the fence landed keeps its place in the
queue and is answered by the switch's outcome. The launch that lands ends that wait with 503
`stale_authority`, a code a client re-routes on, and a fence handed back with nothing moved runs
it on the model it was routed to. The stream that outlives a handed-back fence keeps its archive
(`complete_context`) and the rule that an unfinished response makes the activity on the card
unknown.

The request that asked for the switch is admitted after the switch and keeps its place on the
new model over the whole stream. While the fence stands, every request the endpoint turns away
answers 503 `model_switching` with `Retry-After: 30`.

The fence has one owner: the reservation id stamped on it, and every writer of the endpoint's
state is fence-aware. A hibernation-policy update or a lifecycle note on why inference is blocked
leaves a `Switching` fence they do not own standing. The activity of the card — confirmed by a
validated generation request, declared unknown by one that cannot be matched to the archive, left
uncertain by a response that ended in a transport error — and the target a policy update
remembered for the running launch are recorded under the fence.

They are stamped with the id of the fence that recorded them, and applied by the hand-back of
that reservation only. The endpoint that opens carries the fact and not the fence's word.

A `commit()` drops the fact, and so does a lease, a stop, a launch or a wake that takes the
endpoint over: the taker keeps its own words, and the launch that follows reads the activity of
the model it started, so no refusal of a gone endpoint's activity outlives a switch that fell
back. A manual unload asked for while a fence stands is refused with 409 `transition_busy`, as a
lifecycle step in flight. A failed teardown's rollback writes back only the state its own
reservation fenced.

A fence is released only when the host's switch attempt has finished — success, refusal or
error: a client that walks away mid-call leaves the attempt running, and the endpoint opens when
the step that stops the model it serves is over, never under it.

An attempt is never kept without an owner. The round of a host that answered `Waiting`, with its
leader gone, is settled by the task that carried it — the fence handed back, the entry removed,
and the next request for that target switching on an attempt of its own instead of joining a
ghost for the whole of the switch's bound.

Which of the two guards settles is one atomic decision: the handoff of a round stands `ATTACHED`
while the leader's loop owns it, moves to `DETACHED` when the leader's future is dropped
mid-call, and to `KEPT` when the task hands a `Waiting` round back. Every move is a
compare-exchange, and the side that finds the state already moved settles the attempt. The ghost
this closes is the client that disconnects in the gap between the task's check and the leader's
next poll.

What an operator sees:

- a `switched` lifecycle event, beside the gateway's `gateway_switched` (info, naming the model
  and the public port) when a routed switch's launch is ready;
- `gateway_switch_failed` when the host refused it, its launch ended before it was ready, the
  port did not drain in 60 s (warn, at most once a minute), or the switch's host call ran past
  its deadline (**error**, written by the deadline's own arming, not throttled);
- 503 `model_switching` with `Retry-After: 30` for a client whose switch will not
  start inside its bound (60 s of drain, polled every 20 ms): the streams the port
  is finishing are left to finish;
- the deadline of the switch's **host call**,
  `[settings].gateway_switch_deadline_secs` (600 s):
  - a switch whose lifecycle step runs past it answers every request waiting on it — the one that
    triggered it and every joiner of its attempt — with that same 503 `model_switching` and the
    same 30 s, and writes `gateway_switch_failed` naming the deadline's seconds, the port and the
    model's catalog key;
  - the fence is **not** handed back: the call still owns it, the attempt's entry, the window's
    place and the settlement, so the endpoint stays closed under a step that is stopping the model
    it serves;
  - a later request for that target joins the answered attempt and is refused at once, and no
    second host call starts;
  - the call's own return settles the fence as it always did — committed for a switch that
    landed, handed back for one that did not;
  - a call that never returns is wedged in one of two places, and the way out depends on which;
  - a wedge **before the lifecycle lock** — the keyring read standing at an unlock prompt, the
    memory preflight measuring a machine that will not answer — holds no lock, so the other
    writers of that state end the call. A stop (`ib stop`) or a GPU lease takes the endpoint over
    and clears the fence's token, and the wedged call, finding the gate's state when it reaches
    the lock, is refused with the stopped (or leased) state's own words and hands back nothing;
  - a wedge **under the lock**, in the launch itself waiting on a backend process that will not
    come back, is ended by no control command. A stop and a lease are lifecycle steps too, so
    they wait for the lock the wedged call holds, and an unload (`ib unload`) is no way out — it
    waits for that lock as well, and when the lock is free it is refused at the fence that
    stands;
  - the way out of that wedge is to end the stuck backend process the call is waiting on — the
    call then returns and settles the fence as it always did — or to restart the daemon;
- a pause between the rounds of one attempt: a host that answers `Waiting` (the endpoint is not
  its quiet fenced self, a lifecycle step is moving, the lock budget ran out) is asked again
  after 250 ms, clamped to what the bound has left, and the whole attempt ends at the 60 s
  bound. An endpoint is not fenced and reopened twenty times a second while a switch waits, and
  a round that starts at the bound asks the host nothing;
- the anti-thrash answers:
  - 503 `switch_dwell` with a `Retry-After` of the seconds left while the loaded model became
    ready less than `[settings].gateway_switch_dwell_secs` (30 s) ago and is not idle — the
    dwell reads the pair, so a role that asks the model that runs in **another mode** is held by
    it too;
  - 503 `switch_backoff` with a `Retry-After` for 30 s after a routed switch to that model
    failed;
- a routed switch's refusal on the public port names the model and not the
  failure: "this port could not start MODEL; the daemon's log says why" (503
  `model_unavailable`), or the catalog-row words (409 `conflict`) — the host's
  own sentence (paths, programs, the failed start) goes to the event log,
  `gateway_switch_failed`, and never to the client;
- the rate limit of the routed switch: **a switch attempt that
  starts takes one place in the window, once each**.
  - The leader of a fresh attempt takes its place by one operation that checks and records under
    a single lock — so two leaders at two endpoints cannot both read the same count and pass —
    and it takes it **before the fence**, which is why a refused request fences nothing;
  - The rounds of that attempt ask for no place: a host that answers `Waiting` twenty times is
    one place, not twenty, and a round the host answered `Waiting` to hands that one place back
    to the attempt, so the give-back is the **attempt's** and belongs to **any** of its rounds
    (N-m1);
  - A place is **given back** when the host refuses the attempt before it stopped anything — the
    memory preflight's 409, a state of the gate (the lease, a stop), a catalog row the host
    cannot start, a mode the model applies not, a credential the keyring would not give (N-m2),
    `Served`, the dwell;
  - A place is kept when the answer is a launch that moved the endpoint, including one that
    failed after the stop;
  - A place the attempt **holds** while its rounds run counts against the cap like a kept one,
    and the hint is read from the oldest entry of either kind (N-m3);
  - The refusal is 503 `switch_rate_limited` with a `Retry-After` of the whole seconds until the
    oldest place leaves the minute, **rounded up** and at least 1; the cap is
    `[settings].gateway_switch_max_per_minute` (6, `0` is no limit), and the dwell and the
    backoff cost no quota;
- the answers that do not move: a GPU lease is still refused before the body is
  read (503 `gpu_lease_active`, `Retry-After: 30`), a stop is still 503
  `stopped_by_user` with no `Retry-After`, and a queue that runs out is still 504
  `queue_timeout` with no `Retry-After`;
- the slot ledger of a launch that has several places to run answers 503 `slots_full` with
  `Retry-After: 1` when every place it numbers is running **and** its line of 64 waiting places
  is full. The bound is a hard bound, so a place that comes free behind a full line is the head
  of that line's and never a newcomer's, and the one request the bound never refuses is the one
  the ledger serves at once — a place standing free with nobody ahead of it in the line;
  - a request takes its place in the line only after the hibernation gate has given it its turn,
    and is counted as running by the gate while it waits for a slot;
  - the capacity of an endpoint is one `gateway_slots_admitted` row per launch, which states the
    number and whose number it is: the slots a launch states, the gateway's quota for a pool, or
    the count of an engine that places its own requests;
  - a request that goes away while it waits gives its place back and the line moves, and a
    request whose launch moved on under it is ended at once with 503 `stale_authority` — the
    same word the gate gives a ticket of a generation that is gone;
  - the model row's `slot_admission` says what the port does with a client's `id_slot`, and the
    whole rule is in
    [the inference endpoint](control-api.md#parallel-streams-the-slot-ledger);
- a launch the memory preflight refuses answers with the control API's 409 and the sentence that
  names `ib switch --override`, and the model that was serving keeps serving. The override is
  the control socket's door — `ib switch --override` — and a client's `x-inference-brain-override`
  header is ignored on the public port — with the token as without it (the token has no scopes
  yet). The header does not reach the backend either way, and the body carries no control key.

## Guarding the public port: the token, the Host, and an explicit LAN

The public inference port answers whoever can reach its host, so it asks every
peer — the clients on this machine included — for a bearer token (R-8):
`Authorization: Bearer <token>`, checked **after the request head and before
the body is read**, so a peer the port will not serve costs it nothing.
The answer is 401 `not_authorised` with `WWW-Authenticate: Bearer`; the compare
is constant time over the whole presented value, the length difference included.

- **The token's life**.
  - The daemon reads the credential `gateway-token` from the OS keyring at every start. The
    keyring's own **"no such item"** answer — on Linux `secret-tool lookup` with a bare exit 1
    and nothing on stdout *or* stderr, on Windows `CredReadW` failing with `ERROR_NOT_FOUND` —
    is the first start: the daemon generates 32 OS random bytes, stores them, and uses them;
  - **Every other read failure is not a first start**: locked, unreachable, empty, a tool that
    failed with a code, a text on stderr, a deadline missed;
  - On Windows the same rule, in the same variant: a `CredReadW` failure that is not
    `ERROR_NOT_FOUND` — access denied, no logon session for a service account — is a keyring
    that could not be asked, and so are a credential that carries no value and bytes that are
    no text. (N-1: the version that answered all of those with "there is none" overwrote the
    token every client was given, and an empty value left a port that 401s everyone in
    silence.);
  - Nothing is generated on such a read, and nothing is kept in memory, because a daemon that
    drew a token on a read error overwrites the value its clients were configured with, and a
    token held only in memory is a value `ib gateway token` cannot print. A store that fails
    after a genuine miss is the same case: the generated value is dropped;
  - The port is then **bound and unusable**: it stays a token-mode port (`GET /gateway` reads
    `auth: token`), the publish rule is the token mode's, and **every request of the public port
    is answered 503 `gateway_token_unavailable`** — the fixed words naming the keyring and the
    remedy, no `Retry-After`, no token text. One `Error` event of the kind
    `gateway_token_keyring` says the same, and the requests the port turns away are told as a
    `Warn` event of the kind `gateway_token_unavailable`, at most once a minute;
  - The way out is the operator's: make the keyring readable and restart, set
    `[settings].gateway_auth = "off"` for a loopback bind, or write the credential **through the
    product**, the one writer of the bytes the daemon reads. On Linux `secret-tool store
    --label='Inference Brain credential' service inference-brain name gateway-token`, the name
    the daemon and `ib gateway token` read; on Windows the desktop app: Settings, Connection,
    "Generate new ..." stores a new `gateway-token` through the product, as UTF-8, the same door
    the daemon takes at its first start (the Credentials list of Settings refuses that name);
  - A Windows entry typed into the Credential Manager, or written by `cmdkey /pass:`, is UTF-16,
    and the read takes the blob as UTF-8: the daemon gets a value of NUL and text, binds its
    port, and every request that presents the printed token is a 401, in silence;
  - A keyring that asks for a passphrase it is not going to get, and answers its bare exit 1 to
    a question it never heard, is the one case this rule cannot tell from a real miss. That
    answer is the documented one, and the way through it is to unlock the keyring before the
    daemon starts — the item is already there, and seeding it by hand replaces the token the
    clients hold;
  - The value never reaches an event, a log line, a plan, an identity, a `Debug`, a `Display`,
    the `GET /gateway` read, an error body, a doc or a commit. `ib gateway token` prints it to
    the operator's terminal — the one door — and says in words when the keyring holds none.
- **The gateway strips its own token** from `Authorization` before forwarding:
  the backend is not this port's client. Every other value the client sent
  reaches the backend unchanged.
- **The `Host` must name an address of the port** — the bound host, a loopback name, the
  `host:port` form, or an entry of `[settings].gateway_allowed_hosts`. A port bound beyond the
  loopback (`0.0.0.0`, the home network) also answers to this machine's interface addresses, its
  host name and `<host name>.local` — else 403 `host_forbidden`: the DNS-rebinding protection,
  stated against the HTTP/1.1-only gate.
  - Exactly one `Host` value and at most one `Origin` are allowed: a second value is read by no
    rule and would reach the backend unchecked, so the request is refused;
  - After a bracketed IPv6 only a port may follow: `[::1]@evil.example` is not the loopback;
  - An empty name matches nothing, which is why a `gateway_allowed_hosts` entry of spaces is
    refused at the load;
  - A request that carries an `Origin` is held to the same name rule; a request without one is
    not refused for that, and the port answers no CORS preflight (no `Access-Control-*` header —
    an engine's own are stripped from its answer — and `OPTIONS` rides the existing method
    path);
  - in token mode a preflight, which carries no credentials, is answered 401, and an HTTP/1.0
    request without a `Host` is 403 even with a valid token;
  - The refusals reach the event log as `gateway_auth_rejected` and `gateway_host_forbidden`,
    each at most once a minute, in words for a person ("An app was turned away: it sent no valid
    key.");
  - The desktop app's own Test button on the start page presents the token like any other client
    of the port: it reads it from the keyring on the job's thread, sends it as
    `Authorization: Bearer` and nowhere else, and sends none to a port that runs with
    `gateway_auth = off`. A refusal of the port ends the test in a sentence and a code, never
    the raw body.
- **LAN exposure is explicit**. `[settings].gateway_auth = off` is
  honoured for a loopback bind only: a non-loopback bind of an open port is not
  published, and the refused load names the key. A non-loopback bind **with**
  a token is published, and `GET /gateway` on the control socket says so —
  `address`, `port`, `auth`, `lan_exposed`, never the token. The bind is the
  host option of the row's `args`: `--host 0.0.0.0` (in the window, the
  model's raw arguments) binds the model's public port on every interface,
  while the engine itself stays on the loopback behind its private port. The
  window accepts the host option and refuses only the port option, which the
  gateway sets at every start; an engine whose adapter refuses `--host`
  everywhere is served on the loopback only.
- **One client, one /64**: the per-address connection caps and
  the body share key on the IPv6 **/64**, not the exact address, so rotating
  temporary addresses buys no new allowance. Which cap applies is read off the
  peer's **own** address first: `::1`, `127.0.0.1` and the IPv4-mapped
  `::ffff:127.0.0.1` are this machine and keep the loopback cap, and only a
  non-loopback IPv6 peer is moved into its /64. The /64 is one client, so a
  whole LAN segment shares the 32 connections and the 128 MiB body share: one
  host of the segment can hold them for the others — the reason a
  non-loopback bind is a decision, not an accident.
- **A local reverse proxy makes every client loopback** (R-1), and the loopback
  is the address this port trusts: a proxy on this machine puts every client
  behind `127.0.0.1` (`::1`, or a mapped `::ffff:127.0.0.1`), which is the peer
  the per-address connection caps and the 128 MiB body share are keyed on, and
  the peer `gateway_auth = off` is honoured for. Behind such a proxy the
  per-address caps are off, `off` is an open port to everyone who can reach the
  proxy, and in `token` mode every client of it presents the one credential.
  Bound the port to the loopback, keep `token`, and put any wider access control
  in front of the proxy, not in it.

The full rules and the answers are in
[the token, the Host and the Origin](control-api.md#the-token-the-host-and-the-origin).

A routed switch is slower than a request for the model that is already loaded, and it is a model
change: run it on purpose, from a catalog that says which models a port is expected to answer
for.

And know its cost: two clients naming two models alternate a stop and a load on one port, and so
do two clients naming two **modes** of one model through two roles, and every routed switch costs
the port another load of tens of seconds. The throughput limit for now is that no client gets a
switch while another's streams, or its own ping-pong, hold the endpoint. Per-model pools are the
cure; until then, dwell and backoff keep the worst of it off the card.

## Memory preflight and the out-of-memory killer

A `POST /switch` is checked against the VRAM the new model will have (free plus
what the model about to stop holds) and the whole memory of the machine before
the running model stops. A launch that may not fit still starts and the reply
says so (`preflight`, and a `preflight_warning` event), beside the same finding
as numbers (`preflight_facts`, on the reply and on the event). One whose weights
alone exceed the VRAM and the RAM together is refused with `409` and the old
model keeps serving, unless the request sends `"override": true` (`ib switch
--override`).

The terminal dashboard shows both findings. The warning is one line in the
footer, in the warn style, with both figures (`may not fit: needs ~45000 MiB,
32000 MiB available`), read from the reply's `preflight_facts` when it carries
them and from the two the sentence states when it does not. It stays until
`Esc` dismisses it, a newer error replaces it, or the next action or notice
does.

A switch that went ahead over a refusal says so (`started over the preflight`).
A refusal asks "Start anyway?" in the confirmation box, and only `y` says yes:
it resends that switch with `"override": true`. `Enter`, `n` and `Esc` all send
nothing, and a `y` that lands within 400 ms of the box opening is ignored, so a
key pressed (or held) for the switch cannot override a refusal.

The dashboard recognises the refusal by its `error_code` (`preflight_blocked`)
and reads its figures from the object of the same reply. A daemon that predates
them gets today's error line and no question, and so does a refusal that
arrives while a text field or another question is open. A figure the host
cannot report is unknown, and unknown never refuses. `ib doctor` prints the
same finding as a `note:` line for each model it gates, judged against the
whole card and all the RAM since it reports on the machine and not on what
runs on it today.

The rules are in [Control API](control-api.md#memory-preflight). The desktop
window asks the same question from a modal: a refused start reaches it as the
failed job's `result` (the `409` body, figures included), and its "Start
anyway" resends the start with `override`.

Every backend the daemon spawns for serving (the model and the approval
sidecar) gets `oom_score_adj` 500 on Linux, so when memory runs out the kernel
picks the backend before the daemon that supervises it. The daemon only raises
the value: a backend that already has 500 or more (inherited from a daemon
started with its own) is left alone, and that is not an event. Raising needs no
privilege.

A write that the kernel refuses with "permission denied" is tried again for up
to 200 ms. While a process is in the middle of an exec (a launcher script that
runs the engine through `env`, `python` or another script execs more than once,
and the daemon only waits for the first), the kernel lists its files in `/proc`
as owned by root for a few microseconds. A refusal that lasts (the process is
already gone, or `/proc` is locked down) is recorded as an
`oom_score_adj_failed` event and the start goes on.

The context-probe backends are not adjusted: they exist to push memory. Windows
has no such control; the adjustment is a documented no-op there. The value is
written to the process right after it is spawned and is inherited by what it
forks afterwards; a wrapper script that forks before the write leaves those
children at the old value.

### Backends in their own systemd scope

`oom_score_adj` steers the kernel's killer, which picks a process. On a desktop with
`systemd-oomd` the one that acts first is a different killer: it picks a whole
control group (a cgroup), by its memory or swap use, and kills every process in it.
A backend that shares a cgroup with the daemon, the gateway and the desktop session
makes the session the victim: one memory-hungry model load once ended a session of
about a thousand processes, the daemon and the gateway with them.

On Linux with a systemd user manager, the daemon therefore moves each backend into a
transient scope of its own, right after it spawns it:

- Every backend the daemon spawns is moved into
  `inference-brain-backend-<model>-<pid>.scope`, where `<model>` is the model key
  reduced to letters, digits, `_`, `.` and `-`. This covers the model, the approval
  sidecar and the backend of every case of a context probe.
  - A probe pushes memory on purpose, so its backend is the one a killer is
    likeliest to pick. Its scope is the same as any other, without a `MemoryHigh`
    (a probe measures how far the machine goes, and a level would measure the
    level), and its case log says how the placement went (`scope=`).
  - The backend is still the daemon's own child, in its own process group, and
    dies with the daemon as before; only its cgroup changes.
  - The daemon asks the user manager over its private socket
    (`$XDG_RUNTIME_DIR/systemd/private`, `StartTransientUnit` with the backend's
    process id) and then reads `/proc/<pid>/cgroup` to confirm that the process
    arrived, because the manager's reply only says that a job was queued.
- The daemon that the tray app (`ib app`) or the desktop window starts is moved into
  `inference-brain-daemon-<pid>.scope` the same way, so that the gateway does not
  share a cgroup with the app and the desktop around it. A daemon started by hand
  (`ib daemon`, the terminal UI, a user service of your own) stays where it was
  started: a service already has a cgroup of its own, and moving it out would end it.
- Every scope is made with `OOMPolicy=continue`: a systemd scope stops, with SIGTERM to
  everything in it, as soon as the kernel's killer ends one of its processes, and that
  would end the daemon together with a probe backend the kernel killed, or the daemon's
  scope together with a backend that is still in it. With `continue` the daemon sees an
  exit, as it did before. systemd knows the property from version 253; an older one
  refuses the call, the daemon asks again without it, and the event says so (an older
  scope does not stop on a kill at all).
- The scope sets no `ManagedOOMSwap=` or `ManagedOOMMemoryPressure=`. The manager takes
  both on a scope, and `oomctl` then lists the scope as watched, but
  `systemd-oomd(8)` says a unit set to `kill` is watched and not a candidate itself (only
  its leaf descendants are, and a scope has none), so they do not put the engine in the
  running. And a watched scope is judged by its own memory pressure, which a big model
  load raises on purpose.
- Setting `backend_memory_high_mib` in the [local overlay](configuration.md#the-local-overlay)
  adds `MemoryHigh` to every backend scope but a probe's (below).

To see them:

```bash
systemctl --user list-units 'inference-brain-*' --type=scope
systemctl --user status 'inference-brain-backend-*'
```

Each placement is one event in the log (`ib events`, `GET /events`): `backend_scoped`
(`info`) names the unit, and says so when the manager refused `OOMPolicy`. Where nothing
is placed the backend stays in the daemon's cgroup, exactly as before, and the start goes
on; one `backend_scope_unavailable` event says why.

It is `info` where there is nothing to ask (a container, a distribution without
systemd, a build without D-Bus support, or `INFERENCE_BRAIN_SYSTEMD_SCOPES=off`; on
Windows and macOS, which have no systemd, no event is written at all). It is `warn`
where the manager was there and refused, did not answer within two seconds, or did not
move the process within two seconds. The warning carries the manager's own words. A call
that timed out is not reported as a failure until the process has been looked at: the
manager acts on a call as it reads it, and the answer can be what was lost.

The daemon may run anywhere in the cgroup tree: below the user manager (started from the
desktop's launcher or its autostart) or in a login session's `session-N.scope` (started from
a shell). The kernel lets a user move a process only where it may write to the nearest
common ancestor of the two cgroups, which for a session scope and the manager's tree is
root's. But the user manager does not move the process itself when it cannot: it asks the
system manager to attach it, and that is allowed for a process of the same user, exactly as
for `systemd-run --user --scope` run from a login shell. The process then lists the new
scope in `/proc/<pid>/cgroup`, below `user@<uid>.service/app.slice`.

`systemctl --user stop 'inference-brain-backend-*'` ends the backend like any other
stop from outside: the daemon sees an unexpected exit. The daemon never stops a scope
itself; the scope ends when its last process does.

#### What is guaranteed, and what is not

Guaranteed, where a user manager is reachable:

- The engine runs in a cgroup that holds nothing else, so `systemd-oomd` can choose it
  without choosing the daemon, the gateway and the desktop with it, and the daemon an app
  starts has a cgroup of its own.
- A kernel kill of one process in one of these scopes does not stop the scope or take the
  daemon with it (`OOMPolicy=continue`).
- The start never fails, waits or changes because of it: the worst case is one event and the
  old behaviour, after at most about five seconds with a manager that does not answer.

Not guaranteed:

- **That oomd chooses the engine.** The session scope stays a candidate. Which cgroups oomd
  considers depends on the distribution:

  | Layout | Swap rule | Pressure rule | Is the session scope a candidate? |
  | --- | --- | --- | --- |
  | `user-<uid>.slice` carries both (for example CachyOS) | `user-<uid>.slice` | `user-<uid>.slice`, 80 % | Yes, under both rules |
  | Fedora, Ubuntu | `-.slice` | `user@.service` | Yes, under the swap rule |
  | Plain Arch, Debian | none | none | Nothing is watched: oomd kills nothing |

  The swap rule fires when the system's swap use passes its limit (90 % by default) and kills
  the candidate that holds the most swap. Swap holds what the kernel found cold, and on a
  desktop that is mostly the idle session's memory: the weights of a model that are mapped from
  a file are dropped when memory is short and never swapped, and pinned buffers of a GPU
  runtime cannot be swapped. A machine with its swap full (it does not take a model load) can
  therefore still have the session as the biggest holder, and lose it. The pressure rule ranks
  by reclaim activity and more likely picks the engine, but nothing makes it.
- **Memory the backend allocated before it was moved.** A cgroup v2 charge stays where the
  allocation was made; the move comes within milliseconds of the spawn, so it is normally
  nothing. While the manager is slow the window grows (and is what the 2 s limits bound).
- **Protection on a host where no oomd runs** (the last row above): there the kernel's killer
  is the only one, and `oom_score_adj` is the only lever.
- **Children a launcher script forks in the first milliseconds** stay in the old cgroup, as at
  the old `oom_score_adj`.

#### `MemoryHigh`: the lever you control

What makes the engine the cgroup oomd ranks first is that the kernel takes memory from it
first. `backend_memory_high_mib` sets `MemoryHigh` on every backend scope: above that level
the kernel throttles the backend and reclaims from it, swapping its coldest anonymous pages
out, and keeps the memory of the rest of the machine. Reclaim and swap then come from the
engine, which makes it the largest swap holder and the busiest reclaimer of the machine, the
two things oomd chooses by. There is **no default level**, because no number suits every model
and a level below what a model needs makes it crawl (mapped weights are dropped and read
again); the setting is yours.

A worked example: a machine with 96 GB of RAM runs a model whose weights keep 60 GB resident,
with a KV cache and compute buffers of about 4 GB, and the desktop and everything else need
about 15 GB. Measure what the engine holds in a normal run:

```bash
systemctl --user show 'inference-brain-backend-*' -p MemoryCurrent   # bytes, while it serves
```

Say it reads 64 GB. Set the level at that plus 8 GiB of slack, `73728` MiB, in
`inference-brain.local.toml`:

```toml
[settings]
backend_memory_high_mib = 73728   # 72 GiB: the 64 GB the engine holds, and 8 GiB of slack
```

Restart the model (the level is set when a backend is placed). The engine runs untouched
while it stays within 72 GiB; if it grows past that, the kernel starts to take from it at
once, and 24 GB stay with the session. A level too close to what the model holds throttles it
during a normal run: if tokens per second drop after you set one, raise it.

## Lifecycle and readiness

Lifecycle operations are serialized. Reads remain available while a command
saves cache, stops a process group, waits for GPU release, or spawns a backend.
`transition.phase` exposes this progress. `/switch` returns after spawn; callers
must wait for `startup.state == "ready"`.

An engine that states its refusal of a start in a line of its own has that text
as the reason (`backend_kind::refusal`; Basalt's line starts with
`[server] error:`, the other engines declare none). While the launch is not
ready, the first such line becomes `startup.last_error` and `transition.error`
(`startup.state` is `failed` until the process ends, then `cancelled`). The
event log gets `model_start_refused` (error) with
`the engine refused the start: <text>`, and the events of the exit that follows
end in `reason=<text>`: `model_exited_unexpected`, and under `stay_stopped`
`model_stayed_stopped_after_unexpected_exit`, which is also the `last_event` of
`GET /status`,
`model_stayed_stopped_after_unexpected_exit: <text>`.

The engine ends right after the line, so the daemon may reap it before its log
has been read: the words of the exit's events then lack the reason, and
`startup.last_error` and the refusal event have it a moment later. Measured on
Basalt 0.4.1 with the 27B pack on an RTX 5090 (32 GB, 1.5 GiB used by the
desktop): `--max-context 262144` ended with `[server] error: qwen35: 2
session(s) of 131072 cells need 11182 MiB, 13679 MiB are free; lower
--max-context or --parallel` and status 1, and that text is what the status
then carries.

The GPU release wait after a stop waits for the card's free memory to rise by
what the stopped model held. Where the driver lists no memory per process
(`nvidia-smi` under WDDM, on every Windows PC) there is no such figure: the wait
then watches the card's free memory until it has been still for 2 s, at most the
5 s blind wait, and records `gpu_memory_released` (info). Only a card that cannot
be read at all holds the blind wait and warns `gpu_memory_release_unknown`.

A start whose engine port another program answers on is refused before anything
stops: the command says so, and the event log keeps it as `model_start_refused`
(warn), so the window shows it too (the same kind at error is an engine's own
refusal, above). Behind the gateway the engine's port is settled at every
launch, after the old model has stopped: the port derived from the public one
(public + 10000, wrapping above 65535) when a bind with no reuse flag passes,
else the next free port of the 31 after it.

A port that is only not free yet (the connections of the engine that just
stopped hold it for about a minute, whatever reuse flag that engine listens
with) is passed over, not refused, so a switch back to the model that just ran,
or to another, starts at once. The status names the port in `backend_port`.
That port can differ from one launch to the next, a restart of the same model
included: a client talks to the public port only and never caches or scrapes
the engine's.

The next free port is also not one that another daemon on the host stands for (a
scratch home on the next public port, say), and a window of 31 ports with none
free refuses the start naming the first choice. The default port and the
approval sidecar's are skipped, and a first choice that only lingers is passed
over after 150 ms.

A start without the gateway and the approval sidecar keep their configured
port, and a port that only lingers is still refused there. On Windows nothing
changes: a port that does not bind still counts as taken (the probe connection
counts a timeout as an answer), and the passing over is not qualified there. A
daemon whose public port another program holds does not start; its message names
the port and the remedy, `default_port` under `[settings]` of the catalog.

When state restoration is attempted, `restoring_cache` precedes readiness.
Cache errors are recorded and normally allow cold serving. For Strata, an
unconfirmed native restore or explicitly unloaded native engine leaves the
backend unavailable; a reachable HTTP server alone is insufficient readiness.

After a restore, a health or idle probe that times out, is refused or reads no
valid document is asked again until the readiness deadline; only the engine's
own negative (`loaded=false`) or the deadline ends the wait unconfirmed.
A running backend that is unavailable serves nothing and holds its port, so
the exit watchdog (once a second) ends its whole process tree, the native
engine's server included, and records it as an unexpected exit. The event, the
crash folder (`last_crash_log_dir`, the window's "Why?") and the recovery policy
below are those of a backend that died by itself.

A readiness deadline records a timeout and reports failure while the watcher
continues checking. It does not kill the backend. A backend becoming ready
later can recover its ready state while retaining the timeout history, and the public
endpoint, which refused it while it was late, serves it again.

`[settings].recovery_on_unexpected_exit` defaults to `"stay_stopped"`. An
unexpected backend exit remains stopped for the owner to handle. The optional
`"fallback"` policy attempts fallback after a backoff. A replacement failure
after the old model was stopped can also select fallback under either policy.
Check the switch outcome's `active_model` and `fallback_cause`.

A launch that exits before it became ready (a truncated weights file, an engine
that refuses the model) is a start that failed, not a model that died while it
served. When nothing was started in its place:

- the public port parks the fallback model (nothing loads; the first request
  that names it, or none, loads it);
- the remembered model is forgotten so the next daemon start does not load the
  broken one;
- a routed request naming the broken row is refused by the switch backoff.

A fallback that is the broken model is parked as well, so a request naming
another model still loads that model.

## GPU leases

A cooperating local process borrows the GPU through `POST /lease` rather than
stopping the supervisor. The first lease unloads the model and waits for device
memory release before granting the lease. Each holder supplies its process ID;
the supervisor observes holder exit and PID identity to retire abandoned leases.

During a lease, conflicting model controls return HTTP 409. After the last
lease ends, the remembered model resumes when available GPU memory is sufficient
and stable. If that condition is not met within the resume window, the daemon
remains idle. A lease acquired while idle resumes nothing. Shutdown discards
leases. `status.lease` reports holders and pending resume progress.

See [the control API](control-api.md) for request bodies. Owner revocation ends
all leases and initiates reload; use it only after the GPU borrower has released
its resources.

## Runtime data

Where each file lives on Linux and what moves it. Windows locations are given
only where the table names them.

| What | Default location | Moved by |
| --- | --- | --- |
| Control socket | `$XDG_RUNTIME_DIR/inference-brain/control.sock` when `XDG_RUNTIME_DIR` is an absolute directory that this user owns and that is not writable by the group or others, else the same under `/run/user/<uid>` when that directory passes the same test, else `/tmp/inference-brain-<uid>/control.sock`; the directory has mode 0700 and the socket 0600. `ib print-env` prints the one in use. Windows: `%ProgramData%\IB-<24 hex characters of a SHA-256 of the account SID>\control.sock`, or, when `ProgramData` is unusable, `%WINDIR%\Temp\IB-<the same hex>\control.sock` | `INFERENCE_BRAIN_SOCKET`; `ib daemon --socket PATH`; `socket` in `app.toml` |
| Catalog | `inference-brain.models.toml` beside the launcher; `ib` without a place named reads it from the current directory | `ib --config PATH`; `INFERENCE_BRAIN_CONFIG`; `config` in `app.toml`, which `ib` reads only where the current directory has no catalog; for a read-only command, the catalog the running daemon names (see [Which catalog a command reads](#which-catalog-a-command-reads)) |
| Local overlay | `inference-brain.local.toml` beside the catalog | `INFERENCE_BRAIN_LOCAL_CONFIG` |
| User catalog ([configuration](configuration.md#user-catalog)) | `$XDG_CONFIG_HOME/inference-brain/catalog.toml`, default `~/.config/inference-brain/catalog.toml`; Windows `%APPDATA%\inference-brain\catalog.toml`. A relative `XDG_CONFIG_HOME` or `HOME` is ignored | `XDG_CONFIG_HOME` |
| Desktop GUI data: runtimes, models, staging, logs, `downloads/`, `product-state.json`, `credentials.json`, `feeds/llama-cpp.json`, `feeds/releases.json`, `feeds/app-update.json`, `app-update/`, `hardware/memory-bandwidth.json` and `logs/engine-releases.log`, `logs/engine-archives.log` (the files in detail below) | `$XDG_DATA_HOME/inference-brain`, default `~/.local/share/inference-brain`. Windows: `%LOCALAPPDATA%\InferenceBrain` | none |
| Tray app settings (keys: [`app.toml`](configuration.md#apptoml)); `ui.toml` and the desktop's working catalog `inference-brain.models.toml` lie beside it | `$XDG_CONFIG_HOME/inference-brain/app.toml`, default `~/.config/inference-brain/app.toml`. Windows: `%LOCALAPPDATA%\inference-brain\app.toml` | `ib app --app-config PATH` |
| Tray single-instance lock | `app.lock` in `$XDG_STATE_HOME/inference-brain`, default `~/.local/state/inference-brain`. Windows: `%LOCALAPPDATA%\inference-brain\app.lock` | `XDG_STATE_HOME` |
| Dashboard settings (keys: [`tui.toml`](configuration.md#tuitoml)) | `$XDG_CONFIG_HOME/inference-brain/tui.toml`, else `$HOME/.config/inference-brain/tui.toml`. Windows: no file unless `XDG_CONFIG_HOME` or `HOME` is set to an absolute path, which a normal Windows session does not do | `XDG_CONFIG_HOME` |
| Hibernation preferences | `hibernation.json` beside `app.toml`: `$XDG_CONFIG_HOME/inference-brain/hibernation.json`, default `~/.config/inference-brain/hibernation.json`. Windows: `%LOCALAPPDATA%\inference-brain\hibernation.json` | `INFERENCE_BRAIN_HIBERNATION_FILE` |
| Logs (the daemon's, the desktop shell's `desktop.log` with its one older `desktop.log.1`, and `daemon-start.log` with its one older `daemon-start.log.1`: the standard error of the daemon an app started; and `daemon-last-words.txt`, why that daemon ended after it served; and, in the desktop app, `jobs/<job name>.log`, what the tools of an install job wrote: see [Pinned Python recipes](backend-installers.md#the-job-log-and-the-error-words)) | `$XDG_STATE_HOME/inference-brain/logs`, default `~/.local/state/inference-brain/logs`. Windows: `%LOCALAPPDATA%\InferenceBrain\logs` | `INFERENCE_BRAIN_LOG_DIR`; `INFERENCE_BRAIN_STATE_DIR` (launcher); `ib daemon --log-dir PATH`; `log_dir` in `app.toml` |
| Energy history and electricity tariff | `telemetry/energy/` in the log directory: `<year>/<YYYY-MM-DD>.json` (one file per UTC day: minute rows for 35 days, then hour rows for ten years), `tariff.json` (the price timeline) and `energy.lock` (the writer lock); the quick-restart handling is below | `INFERENCE_BRAIN_LOG_DIR`; `INFERENCE_BRAIN_STATE_DIR` (launcher); `ib daemon --log-dir PATH`; `log_dir` in `app.toml` |
| Last-model file | `$XDG_CACHE_HOME/inference-brain/last-model`, default `~/.cache/inference-brain/last-model`. Windows: `%LOCALAPPDATA%\InferenceBrain\last-model` | `INFERENCE_BRAIN_LAST_MODEL_FILE`; `INFERENCE_BRAIN_CACHE_DIR` (launcher); `ib daemon --last-model-file PATH`; `last_model_file` in `app.toml` |
| Unload mark | `last-model.unloaded`, beside the last-model file. Ordinary unload suppresses eager load at idle startup. Conditional unload also prevents request-triggered loading. Starting a model removes the mark. | none |
| Native prompt cache and its staging area | `/tmp/inference-brain-<uid>/slot-cache` and `/tmp/inference-brain-<uid>/cache-staging` (the runtime directory is too small for them). Windows: `%LOCALAPPDATA%\InferenceBrain\cache\slot-cache` and `...\cache\staging` | `prompt_cache_dir` and `prompt_cache_stage_dir` in the catalog or overlay; `INFERENCE_BRAIN_PROMPT_CACHE_DIR` and `INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR` |
| Backend runtimes and model files | Where the catalog and overlay point: `runtimes/` and `models/` beside the catalog in the starter catalog | the overlay; `INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM`; `INFERENCE_BRAIN_MODEL_DIR` |

The `Desktop GUI data` row in detail:

- `downloads/`: the part of a runtime archive a cancelled install left, under
  the name of the SHA-256 the plan pins, with `<name>.meta` beside it. The next
  install of the same file continues it, a verified file moves out of it, and an
  entry no install has touched for 7 days is removed at the start of the next one.
- `product-state.json`: the registered runtimes, the autostart flag and
  `offer_newer_engines`, the choice made with the switch of the Engines screen for offers
  of newer, untested engine versions, which are on without one.
- `feeds/llama-cpp.json`: the build of the newest stable llama.cpp release that a
  background check read, with the SHA-256 of each of its files. The Engines
  screen's offer is read from this file and never from the network, and a check
  runs only while the switch is on.
- `feeds/releases.json`: the newest release of every engine that publishes release archives
  of its own (Basalt, NInfer, Strata), with the file of each build, the release that
  carries it and the SHA-256 the release publishes for it. The Engines screen's offer of
  those engines is read from this file and never from the network.
- `feeds/app-update.json`: the newest published version of the app itself, when that was asked, whether
  the daily look is off, which version was told, and the download that is ready to install.
- `app-update/`: that download (the Windows installer, or the unpacked Linux package). It is removed at
  the first look after the update.
- `hardware/memory-bandwidth.json`: this PC's measured system memory bandwidth:
  one figure per hardware fingerprint, see
  [configuration](configuration.md#the-measured-bandwidth-of-this-pc).
- `logs/engine-releases.log`: the one line of the last check of llama.cpp's releases that
  was refused.
- `logs/engine-archives.log`: the one line of the last check of the release archives of the
  engines that publish them that was refused.

The `Energy history and electricity tariff` row in detail. A second daemon that
starts while the first is still shutting down (a quick restart) waits up to 2
seconds for the lock. If it is still held, it runs memory-only
(`persistence.status` is `locked`) but keeps the directory. At a later write,
once the lock is free, it takes it over:

- it reads the open days back from disk and merges only the rows strictly after
  the other daemon's newest on-disk row (so the time both measured is not
  counted twice);
- it adopts the on-disk price (a price change is refused while locked);
- it makes the start audit and roll-up it skipped while locked.

From then on it runs as the writer (`writable`). Time the daemon did not run is
not recorded. See [Energy history and tariff](control-api.md#energy-history-and-tariff)

Two user accounts on one PC each run their own daemon and each records the same
hardware, so their energy figures overlap and must not be added together.

The desktop GUI keeps its own catalog beside `app.toml`; it is not the
checkout's `inference-brain.models.toml`. The launcher and `ib` read the
checkout's catalog unless told otherwise. The variables are described in
[Configuration](configuration.md#environment-variables).

On Linux the default locations are per user, so two accounts on one host do not
meet. The control socket is in the user's `XDG_RUNTIME_DIR`; when that is missing
or not usable, it is in `/run/user/<uid>`, where a login session puts it, so a
shell that lost the variable, such as ssh without a login session, cron or `su`,
still meets the daemon of the session. Or, when neither is usable, it is in
`/tmp/inference-brain-<uid>`. The prompt-cache directories are below
`/tmp/inference-brain-<uid>`, which many systems clear at reboot.

A default directory is created with mode 0700 and checked before use: if it is a
symbolic link, is owned by another user (an account that created the name first)
or has group or other permission bits, the daemon and the cache refuse it with
an error that names the path, and change nothing in it. A directory in the
sticky `/tmp` that another account created cannot be removed by you; ask root to
remove it, or leave it and name a place of your own: set
`INFERENCE_BRAIN_SOCKET` (or pass `--socket`) for the control socket, and
`prompt_cache_dir` and `prompt_cache_stage_dir` (or
`INFERENCE_BRAIN_PROMPT_CACHE_DIR` and
`INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR`) for the caches, to paths in a
directory of your own.

A socket you set explicitly (`INFERENCE_BRAIN_SOCKET`, `--socket`, `socket` in
`app.toml`) is used as written, and so is a cache or staging path
(`prompt_cache_dir`, `prompt_cache_stage_dir` and their variables), with two
exceptions. A path that lies inside a default location (below
`$XDG_RUNTIME_DIR/inference-brain`, `/run/user/<uid>/inference-brain` or
`/tmp/inference-brain-<uid>`) is held to the strict rule of the default.

And the directory of an explicit control socket is judged like this, whoever named it: a
missing one is created with mode 0700; an
existing one must be a real directory (never a link), owned by you or by root, and
not writable by the group or others unless it has the sticky bit (as `/tmp` does).
Any other directory is refused with an error that names it, and nothing in it is
changed or created: another account could stand in for the daemon there. Check the
directories of an older setup with `ls -ld`; a mode 0700 or 0755 directory of
yours passes, a 0775 one does not.

What that rule does not cover: the verdict is taken from the directory that was opened, and
that descriptor is closed before the daemon lock and the socket are taken, which go by path,
and the parent of the socket directory is not judged. An account that can write that parent
can swap the checked directory between the check and the bind, and the daemon then binds in
the stranger's directory.

It reads nothing through that socket: every client asks for the
user id of the process that serves it, on the connection, before it sends a byte, and refuses
a socket served by an account that is neither its own nor root (the next paragraph). The
residual window is a denial of service — the stranger can remove or replace the socket the
daemon bound, and your clients then refuse it — and the way out is the same as for every other
directory rule: bind in a directory whose parent only you can write to, which each default
location is.

Every client (`ib`, the dashboard, the tray app) reads the user id of the process
that serves the control socket from the connection, before it sends a byte, and
refuses a socket served by a user who is neither you nor root (`refusing to talk
to <path>: it is served by user N ...`); it never attaches to it, and `ping` is
false. Run as root, only root's own sockets pass, so `sudo ib` does not talk to a
user's daemon; run `ib` as that user.

Upgrading from a version that used the shared `/tmp/inference-brain/`: that
directory is not read, cleaned or used any more; remove it when no old daemon
runs. A `socket` in `app.toml` (written by an older `scripts/install-app.sh`) or an
`INFERENCE_BRAIN_SOCKET` that equals `/tmp/inference-brain/control.sock` is read as
the default. The notice goes to the standard error of the process that reads the
setting — once per process, by every `ib` command, the dashboard, the tray app and
the daemon at its own start — and into no log of its own, for the daemon's log holds
the model server's output. No file is rewritten; remove the line or name a path of
your own.

New installs write `socket` into `app.toml` only when
`INFERENCE_BRAIN_SOCKET` was set during the install, and `ib app` writes that key
back only when the app's socket is one you named — the socket it resolved for
itself is left out, so the file keeps following the session it is read in.

The speed-history profile of a llama.cpp or
Strata row that has the prompt cache on changes once (it no longer includes the
cache directory, which used to be hashed into it), and the history recorded
before shows as `other_profiles`; the prompt-cache identity still includes the
directory, since saved states live there. New private Linux runtime directories
use mode 0700 and sockets and locks use 0600; Windows uses current-user ACLs and
private process Job Objects. An existing operator-provided log root keeps its
permissions.

Raw logs, crash diagnostics, request history, and native context snapshots may
contain sensitive data. Keep them private and outside the repository. Automatic
hibernation is disabled initially; its policy and storage requirements are
documented in [hibernation](hibernation.md).

## Model downloads from Hugging Face

The desktop product searches Hugging Face in the formats of its engines (GGUF, Strata, Basalt and NInfer), what is trending first; a query that names a format searches that one alone. A full repository ID opens its file listing directly. Both are **user-initiated**, and both contact the hub from Rust: the
window is never given the address of a request, the bytes, or the token. The two requests are
`ProductAction::SearchModels { query }` and `ProductAction::DownloadModel { repo, file,
expected_sha256, add, parts }`, each a job a window watches in the product's job list; neither starts a
model or touches the daemon, and a search writes nothing. A download writes the catalog only when
it carries `add`, the row of a flow that told the person the file would be added (see "Whether a
download adds a model" below). `parts` are the other files of a split model: the same job fetches
them first, passing over one that is in place with its digest, so the download goes on with the window
closed and the row comes when every part is there.

**A download the end of the app cut off.** A download whose app was killed keeps its partial in
staging, and the same download started again continues it.

The window remembers the download it started (the job and the request). After a restart, a job
the product no longer lists for a file that is no model here is shown on Models as interrupted,
with **Continue** (the same `DownloadModel` again) and **Discard**, which sends
`ProductAction::DiscardDownload { repo, file, expected_sha256 }`. The partial of that file at
that version is deleted with the staging folders it leaves empty. A partial a running download
holds is refused, and one that is not there is nothing to do. No catalog is written.

**What is contacted, and only that.** A request goes to the hub over **HTTPS**, on `huggingface.co`
(or `hf.co`) and on a subdomain of either — that is where the hub's own API is and where its signed
download URLs live. Nothing else is reached: the client does not let the HTTP library follow
redirects, takes each hop in hand and judges its target **before** sending a request to it, so a
hop to any other host ends the transfer with the words `not a Hugging Face host` and no byte is
sent there.

A plain-HTTP address is refused the same way, including a loopback one: only the tests'
client is built on a loopback hub, and that is a build-time door, not a setting. No address of the
hub is a key in a catalog, an overlay, `app.toml` or `tui.toml`; there is no `hf_endpoint` to point
somewhere else, and no environment variable moves it.

**What the hub answers is the authority.** A repository's own answer states the licence, whether it
is gated, the commit it stands at, and for every file its size and — for a large file — the
**SHA-256 the hub publishes** (`lfs.sha256`).

A download verifies the bytes against that digest, asks for them
at that commit (so a commit that lands in between cannot change the file), and refuses when the
caller named a different digest.

A file the hub gives no SHA-256 for is not downloaded: an LFS
pointer's digest is what "verified" means here, and a git object id is a SHA-1, which is not offered
as a substitute for a file that is downloaded by itself. The one door for a file of that kind is a
small file of a **model folder** downloaded from the tab, whose SHA-256 the tab derives from the
bytes after holding them to the listing's git object id (below); the download of the file is then
checked against that SHA-256 like any other.

A card that records **no licence** blocks the download with words that say why; the
choice is the author's, not this program's. An empty licence and `unknown` record none, `other`
records one only with the name the card gives it (`other: <name>`), and a card whose `other` only
**links** to the licence is refused in words that name that case: a link is not a word a person
reads, and this client does not follow one.

The word is shown as plain text of at most 64
characters, with control characters, bidirectional and zero-width marks, the line and paragraph
separators (U+2028, U+2029) and the Unicode tag characters (U+E0000–U+E007F) removed.

**What the checksum proves, and what it does not.** The digest comes from the hub's API on
`huggingface.co` and the bytes from the CDN behind it, so the check ties the bytes to the repository's
LFS pointer and catches corruption by the CDN, the network or a resumed transfer. It does **not**
protect against a malicious repository author or a compromised hub: both publish the digest of
their own file. The `expected_sha256` a window passes comes from the same listing, so it only
detects a change between the search and the download. A GGUF file stays untrusted input to the
engine that loads it; the licence gate and the hub's gating say who may publish a file, not that it
is safe.

**What a listing offers.** Only files a download accepts: a name of ASCII letters, digits, `.`,
`_` and `-`, ending in `.gguf`, `.ninfer` or `.basalt` (the one file a Basalt model is, weights, tokenizer,
template, drafter and picture reader inside it), at the top of the repository and no Windows device
name. A file is
listed as a model, one shard of a split model (`-00001-of-00003`), a multimodal projector or an
importance matrix, by its name. The quant fit chooses among the models only, says how many other
files it set aside, and reads the quant from a name that separates it with `-` or with `.`
(`model.Q4_K_M.gguf`). A search lists at most 200 files per repository, smallest first; the fit and
a download read them all. A search hit whose id is not a repository name is dropped.

**A repository that is one model folder.** A repository whose top level holds `model.json`,
`experts.bin` and `model-skeleton.gguf` together is an Edge0 model folder (`service::hf::model_folder`),
not a set of quants: neither GGUF file is a model, and a download of one would add a row that cannot
start. Its search hit lists no file and chooses no quant (`files` is empty, `fit` is `null`) and
carries `model_folder` instead:

| Field | Meaning |
| --- | --- |
| `engine` | `edge0`. |
| `files`, `bytes` | The members the folder's download takes. |
| `vision` | `true` when the members hold a picture reader, else `false` (always there): the window tags the folder "Images". |
| `setup` | The shipped candidate that sets up this very repository (`pair`, `label`, `runs`), else `null`. |
| `revision` | The commit of the listing (40 hex digits), or `null` when the hub names none. The setup asks for exactly this commit. |
| `fit` | `{runs, basis}`: whether this PC runs the folder (`null` where the PC states no card or no system memory) and what that rests on. |
| `here_bytes` | The bytes of members that are whole in the models folder already (by path and size). |
| `need_bytes` | What the download still has to fetch. |
| `free_bytes` | The free bytes of the disk the models folder is on, or `null`. |
| `block` | Why the tab does not offer the download: `{code: "no_commit"}` or `{code: "incomplete", file}` (the first of `EDGE0_MODEL_FILES` and the default `latent_dense_q8.bin` that the listing lacks); else `null`. |

Detail behind the table, for the three cells above:

- **`files`, `bytes`**:
  - Every GGUF and folder file except `assets/`, `third-party/`, `release-scope.json` and
    `model-bench.json`, **the picture reader included**: the `mmproj…gguf` that holds the model's
    images is a member, downloaded and verified with the folder (one reader only: the one the
    engine's quant words choose, BF16 then F16; another is left out).
  - 69 files and 106,274,702,165 bytes for `Edge0/Edge0-145B-q3k` at revision `a19f88cc` (the 68
    files and 105,367,159,157 bytes of `pairs/candidates.toml` and `mmproj-BF16.gguf`,
    907,543,008 bytes), 21 files and 113,761,583,932 bytes for `Edge0/Edge0-145B-NVFP4`.
  - A folder of an older revision (no reader) is as valid as before: its members are all there,
    and the switch of the model page fetches the reader for it.
  - Every other file of the repository is left out and named so in the setup's log and in the
    job's result (`left_out`; each name as one plain line of at most 256 characters, the hub's
    words with no control or invisible character).
- **`fit`**:
  - `measured` is a shipped candidate's own placement (`pairs::judge`).
  - `estimated` is the Pack rule of the daemon's memory check at the start
    (`launcher::fit::pack`) over the listing's file sizes, at the launch the adapter gives a row
    that states no option (`du=q8`, the table read from the disk, the experts in the resident
    arena, the 4096 MiB reserve, the 131,072-token context). **And** the shipped folder entry's
    measured floor (`floor` of `edge0-145b-q3k`: 51,200 MiB of system memory, 67,584 MiB with the
    card, for 38,220 MiB of experts) moved by how much more or less expert weight the folder has.
  - The Pack rule's static test leaves out the engine's own process (45,470 MiB resident were
    measured for the 38,220 MiB arena), which the floor includes, so a folder with the shipped
    entry's files is never told "fits" on a PC that entry's floor refuses
    (`pairs::folder_setup::reaches_measured_floor`). The daemon's own start check shares the Pack
    rule's gap. It is worked out, not measured on this PC.
- **`need_bytes`**:
  - `bytes` less the whole members and less what an interrupted download left staged for the other
    members (a partial named for the listing's digest, at most the member's size). It is the
    figure the plan's disk check reads (`folder_plan::room_for`: `need_bytes` plus the 1 GiB
    margin against `free_bytes`; nothing to fetch fits any disk), so the tab offers a press
    exactly when the plan would accept it, and a download that was interrupted can be continued on
    a disk with room for the rest.

**The folder is downloaded whole from the tab**, by one command, `setup_model_folder` (`{repo, revision}`,
the commit the tab showed), which answers the id of the driver job of the one-button setup
(`service::folder_setup`, the same one-at-a-time gate as `setup_pair`). The job reads the listing again
and **plans** the folder before the engine part begins (`hf::folder_plan`): it writes nothing and asks
for no large byte.

Its doors, in order:

- a commit the listing names and the page showed (`folder_revision_moved`, `no_commit`);
- a licence the card states and, for a gated repository, a token;
- the files Edge0 needs (`incomplete`);
- every member's target and staged partial within the longest path the system opens (Windows
  `MAX_PATH`; no two members that differ only in the case of their letters);
- room on the models disk for what is still to come plus the margin a download leaves
  (`folder_no_room`);
- and a way to prove each file.

Then `model.json` is read and its `model_name` must be
one the Edge0 this app sets up registers (`EDGE0_MODEL_NAMES`, the pinned version's list; an Edge0 that is
installed already is not asked: `edge0-infer inspect` decides that at the start) (`folder_model_unknown`; a
Q3_K name also needs a `scales/*.f32`), after a few kilobytes and before any large file. Whatever the plan reads
into memory (`model.json`, a small file kept in git) is at most 16 MiB, also for a file the hub keeps in LFS: a
larger one is refused before a byte of it is asked (`TooLarge`).

The chain after the plan is the one-button pair's
(`pairs::chain`):

- the engine first (an installed one is used; a missing one is installed from the recipe
  of this platform, the source build on Linux, the release archives on Windows);
- then every file, each kept when whole in the models folder and downloaded with its SHA-256
  otherwise (resumable, cancellable);
- and the row, the images, the start.

The row is the folder, with no arguments (the adapter adds `du=q8`,
`ple-io=direct` and the reserve to every launch that states none) and the context 131,072; a repository
a shipped candidate sets up keeps that candidate's key, label, arguments and floor, and takes only the
listing's files and digests.

**Images**: when the plan lists a reader, the offer pins it (in the
folder's own repository, so the file lies in the folder). And the chain, once the row is written, asks
`SetVision` to switch images on, for any folder and on every PC (an Edge0 reader takes nothing of the
card; only a disk with no room for it leaves them off, `vision_failed`). The row is then written with
`mmproj` and `--strata-arg --vision`. An install without the reader program ends the setup well with
the row off and the refusal's words in the progress's `vision_failed` ("reinstall Edge0 under
Engines"); a plan with no reader asks for no switch.

**What proves a file of the folder.** A file the hub keeps in LFS is checked against the SHA-256 the hub
publishes, as every download is.

A small file the hub keeps in git has no SHA-256 there; its bytes are
asked at `resolve/<commit>/<path>`, their length must be the listed size and their git object id (the
SHA-1 over `blob <size>\0` and the bytes, `git_blob::object_id`, computed with `ring`) must be the
`blobId` of the listing (`git_object_mismatch` otherwise, with nothing written). The SHA-256 of exactly
those bytes is then the file's digest, and the download of the file is checked against it.

Only a file of at most 16 MiB that is no `.gguf` is taken this way (the hub keeps no file
above 10 MB in git); a `.gguf` and any larger file without a published SHA-256 end the plan
(`file_unverifiable`), so a weights file is SHA-256 or it is not downloaded.

A git object id guards
against a damaged, truncated or changed transfer; it says nothing about who made the file, and neither
does the hub's SHA-256.

A file that changes between the plan and its download fails there as a digest
that does not match (each file is held to the plan's digest wherever the hub now serves it, and a file
that changed in a repository that moved in between is refused by its own listing). And nothing is added
to the catalog before every file the download takes is in place.

**What is verified, when, and what the row records.** The plan states the digests; the chain holds every
file to its digest before the row exists.

A file already in the models folder with the planned size is
hashed whole and must match (else the setup stops with the part `other_file_there` and leaves the file
alone); every other file is downloaded into staging, hashed whole there and moved into the models folder
only when the digest matched.

The row is the last write: it records the folder, the repository (`model_ref`)
and the context, and **no digest and no commit**; the file downloads run with no `add`, so no
`[models.source]` is written either.

The evidence is the check that ran and the setup's log, which names the
commit and the number of files checked. Files of `models/<owner>/<repo>` that are not members (an older
release's leftovers, a file of the person's own) are not verified by the setup, although the engine may read
them.

A failed plan fails the job with `result.error_code` (`folder_revision_moved`, `no_commit`,
`incomplete` with `file`, `folder_model_unknown` with `name`, `file_unverifiable` and
`git_object_mismatch` with `file`, `folder_no_room` with `need` and `free` in bytes, `path_too_long` with
`chars` and `limit` (the Windows-only door), `unsafe_name` with `name`) and the words of the error beside
it. The window words each in its own language.

The driver job is labelled `Set up <owner>/<repo> with
edge0`, and has no `setup` progress while the plan step runs: the window finds a running setup of a folder
by that label, follows it again when its panel is opened anew, and counts it as running (one setup at a
time, the Quit question) from its first moment.

A cancel stops the plan at its next
request and the chain at its next look at the part that runs; it deletes the partial of the file in
transfer (the rule of the single-file download), and a quit, a stall or a full disk keeps it, so the
next press continues. The files that finished stay.

On Windows every path is built from the hub's
`/`-separated names by components. A name no Windows disk could write (`..`, an empty component, `\`, a
drive, a device name such as `CON`, `NUL` or `AUX`, a trailing dot) is no member and is left out, and
the files move into the models folder through the helpers the single-file download uses there.

**Where the bytes go.** The bytes are written to
`staging/<owner>/<repo>/<file>.<first 16 digits of the SHA-256>.part`, in the product's data
directory, and only after the digest matched are they moved to `models/<owner>/<repo>/<file>`, the
directory the desktop's own catalog reads weights from.

A cancellation, a digest that is not the
hub's and a size that disagrees with the hub's delete the staged partial, so the models folder
holds a complete verified file or nothing. Three cases keep the staged bytes on purpose, because
they are expensive to fetch again: a transfer that stopped moving, a disk with too little room, and
a refusal of the hub (an expired token). A hub that is busy (`429` or `5xx`) is asked again like a
dropped connection.

A verified file whose name is taken in the models folder stays staged as well,
and the refusal says where. The next download of the file continues from what is staged. A partial
of an older version of the file (another digest) is never resumed, and is removed when the file is
downloaded again.

A name that is taken in the models folder is **never** overwritten, and a name that
would climb out of a folder (`..`, a separator, a drive letter) is refused before anything is
asked. The models folder is looked at **before the hub is asked at all**: a file that is already
there — a symlink included — is not fetched again and no copy of it is staged.

A target path
longer than the system opens (Windows `MAX_PATH`, whose 260 counts the terminating NUL) is refused
at the same door, because the bytes would arrive and the models folder could never take them.

The move itself stays the atomic guard: a name that appears between the look and the move is refused,
and the verified bytes stay in staging, where the refusal says they are. A download registers no
model by itself: that is `ProductAction::RegisterModel`, a step a person takes, unless the download
was asked to add the row (next paragraph).

**Whether a download adds a model.** A download writes the catalog only when its action
carries `add`: `{ key, display_name, backend, runtime_id, context, fields }`, the row of a
`ModelDraft` without the file (which does not exist until the download has placed it) and without
`model_ref` (the repository it came from).

The flows of the window that say "added once the checksum
matches" send it — the Hugging Face panel of the Models sheet and of the setup wizard — and a
download without it never touches the catalog and leaves the file in the models folder for the
person's own action.

With `add`, the step after the file is in place is the one `RegisterModel`
takes. The row is written through the catalog binding the job is pinned to (a download that writes the
catalog takes the same door every catalog write takes, so a daemon that names no usable catalog
refuses it before a byte is asked for, and a daemon that moved off the catalog while the bytes came
down refuses the row). So a download that ends while no panel is open still leaves a model on the
list, which a panel waiting for the job's end could not promise.

Everything about the row that
needs no byte is checked **before** the hub is asked:

- the engine of the row is installed;
- the key is a catalog key with room for its number (at most 91 bytes);
- and the row builds (a context above zero, `fields` an object, no secret in plain text in `env`),
  as the write would refuse them at the end.

The job's result then carries `added` (`{ key, name }`, the key the row took) or `add_error` (the
words of the refusal): a row that cannot be written does not undo a verified file, the job still
succeeds, and the window offers "Add it again". No row is ever replaced by a download, and the key
is chosen at the write, hours after the window chose it: a name the daemon would find in use is
numbered (`key-2` to `key-9999`).

"In use" is read from the catalog loaded as the daemon loads it
(the machine overlay and the user catalog layered over the shared file), not from the shared file
alone. Every key, alias, served model id and role name counts, because they share one namespace, and
a row of the user catalog replaces a shared row of the same key as a whole.

When the catalog as it
stands does not load (a first model: no default yet), the shared keys are what is known; if the
candidate then loads with that key naming another row than the download's, the row is refused with
its words and nothing is written (`add_error`). A refused row also reaches the person when no panel
is on screen: see "In the desktop window" below.

**One download of one file.** A file that is being downloaded cannot be downloaded again: a second
request for it, from a double click, a second window or another process, is refused with the words
`already being downloaded` before the hub is asked anything.

The service keeps the list of running
downloads (case-folded, because a case-insensitive filesystem makes two spellings one file), and
the partial is held under an exclusive lock for as long as the download needs it, the digest and the
move into the models folder included, so no second writer can reach an inode that is about to be
published. The lock is taken on the opened file and then checked against the name, and that recheck
is the only guard between two processes: a writer that reached the partial before another job
published it finds a name that no longer states the file it holds, and opens again.

**Room on the disk.** Before the first byte, and again before every resume, the filesystem that
holds the staging folder is asked how much it has free. The rest of the file, a reserve of 1 GiB
**and the bytes the other downloads of this service still expect to write** must fit; otherwise the
download is refused in words that state what is needed, what the others are writing and what is
free. The reserve is there because a disk filled to zero stops the daemon's state files, the prompt
cache and every other program. Two 40 GB files with 50 GB free each fit the disk and do not both fit
it, so the second one is refused while the first runs; the count follows the rest of each file, so a
download near its end blocks far less than one that has not started.

**Progress, cancel and resume.** The job reports the bytes and the fraction of the size the hub
published. Cancelling ends the transfer at the next chunk, the verification at the next megabyte it
reads (a file of many gigabytes takes minutes to check), and the listing at the next request or read;
a cancel that arrives before the file has its name in the models folder publishes nothing.

A connection that drops mid-body is picked up: the client asks the hub for the rest with a `Range`.
A round that moved the file forward does not count against the transfer; four rounds in a row that
moved nothing end it. Between two rounds the transfer waits: 2 seconds after a round that moved, and
doubling after every round that moved nothing (4, 8 and 16 seconds), and a job takes at most 256
rounds.

A partial that is already as long as the file is verified without asking for
a byte; a longer one, a server that answers a `Range` with the whole file, and a `416` start the file
over. The digest of the **whole** file is what decides, so resumed bytes are never trusted.
The rounds are those of the shared downloader (`product::fetch`), which also downloads runtime
packages ([backend installers](backend-installers.md#downloads)).

**The token, if you use one.** A gated repository is served only to an account the author approved,
and the client asks for that account with the optional credential `huggingface-token`
([configuration](configuration.md#env-and-credentials)). It is read in the product process and sent
as `Authorization: Bearer` **only to `https://huggingface.co` itself**.

A redirect to the CDN a
download is served from, or to any other host, is asked without it: the signed URL carries its own
authorisation, and a token that can write must not be handed to an edge server. The token is
printed nowhere: a hub that echoes the header into its refusal is answered with `[token]`.

A repository that is gated and has no token to ask with is refused in words that name the credential to
store. A keyring that cannot be asked does not stop a public search or a public download: they go
ahead without a token and the answer carries a note that says so. A gated repository, which needs
the token, is then refused with the store's own words, never with "store a token".

**In the desktop window.** The window has this in two places, both the same search: the
"Add a model" window on the Models screen, and the model step of the setup wizard,
which also lets a suggestion that is not on the PC start its download there.

The window sends the
two actions above and reads the job: it contacts nothing itself, and says "contacts
huggingface.co" before the first search. A search runs only when the person presses Enter or the
button, never while typing.

A result shows the licence, the downloads, the quant the library chose
for this PC and its size on a fit bar; a repository shows its licence **before** the download button,
the versions it publishes with the chosen one first and the library's reason under it, and the
button names the size. A download that the library would refuse (no licence recorded, no checksum
published for the file) is offered disabled with its reason; a gated repository says so.

While
bytes arrive the panel shows the percent and the amount and a button that cancels; the end is said
in words: verified and added, cancelled (the partial file is deleted), failed the checksum (the
file is deleted and nothing is in the models folder) or stopped.

The download is sent with the row
to add (`add`), so the library registers the verified file in place (the repository as its source)
and the model is on the list even when no panel is open at that moment. The panel reads `added` or
`add_error` from the job, and if the row was not written the file stays where it is and the panel
says so and offers "Add it again", which is the person's own `RegisterModel`.

A download that ends with
a file and no row while no panel is on screen (the sheet was closed, the Models page was left, the
wizard moved on) is told once as a notification: "A downloaded model was not added", the file's name
and where to add it ("Add model", "File on this PC"). The library's words are not in it: they can hold the
catalog's path, and a notification also goes to the desktop.

The desktop core tells it, once per
job, as the notice `download_not_added` sent right after the product event that shows the job ended
that way (`desktop::unadded`, held in the watch over the product service), so a window that is
reloaded or opened again does not tell it a second time. A panel on screen that follows the job
(`watch-job`) tells it in place, with the library's words, and the window drops the notice. Closing the panel does not stop a
download.

The optional token is a masked field that goes to the keyring through `StoreCredential`
under the name `huggingface-token` and is empty again at once: nothing reads it back, so the
window can say that a token was saved, never what it is.

The rules are pinned by
`desktop/ui/e2e/huggingface.spec.ts` (`search_is_explicit_and_never_runs_on_typing_without_enter`,
`the_licence_is_shown_before_the_download`, `the_chosen_quant_states_why`,
`a_failed_checksum_is_shown_in_words_and_the_file_is_gone`, `progress_and_cancel`,
`the_hf_token_field_is_write_only`) over an invented hub of the fixture build.

**What was registered, and the test that pins it.** Each row is a user-visible rule of this feature,
and the named test is the one that fails when the rule is broken (all synthetic: every test talks to
a loopback hub that a test itself starts, and no test reaches `huggingface.co` or any network host).

| The rule a person can see | The test |
| --- | --- |
| A search lists repositories, with each one's files, quant, size, licence and published digest | `search_parses_a_synthetic_hub_listing` |
| The quant a machine fits is chosen by the memory it states, and the reason says so | `quant_is_chosen_by_vram_fit_with_a_stated_reason` |
| A download whose bytes are not the hub's digest is deleted and reported | `a_download_whose_hash_differs_is_deleted_and_reported` |
| A gated repository with no token stored says so, and names the credential to store | `a_gated_repo_without_a_token_says_so`, `a_gated_repo_that_the_hub_refuses_says_so_in_the_transfer` |
| Cancelling leaves no partial file in the models folder | `cancel_leaves_no_partial_file_in_the_models_folder` |
| A dropped connection is resumed where the partial ended | `resume_continues_after_a_dropped_connection` |
| The token is in no log line, no error, no job message, no snapshot | `the_token_is_never_logged_or_put_in_an_error` |
| A licence that is not recorded blocks the download, with words | `a_licence_that_is_not_recorded_blocks_the_download_with_words` |
| Only HTTPS hosts on the allowlist are contacted, and no hop escapes it | `only_https_hosts_on_the_allowlist_are_contacted`, `a_redirect_to_a_foreign_host_is_refused_and_no_request_goes_there` |
| A file the hub gives no SHA-256 for, and a file above the size limit, are not downloaded | `a_file_with_no_published_digest_is_refused_with_words`, `a_file_above_the_size_limit_is_never_offered` |
| The caller's digest must be the hub's own, and a size that disagrees stops the transfer | `the_digest_the_caller_names_must_be_the_hubs_own`, `the_transfer_stops_when_the_size_is_not_the_published_one` |
| Nothing is overwritten, nothing is registered, no catalog is written | `an_existing_target_is_not_overwritten`, `a_verified_file_lands_in_the_models_folder_and_nothing_is_registered` |
| A name that climbs out of a folder is refused before anything is asked | `a_name_that_climbs_out_of_a_folder_is_refused_before_anything_is_asked`, `the_names_a_download_accepts_stay_inside_their_folders_on_every_system` |
| The token goes to the hub's origin and to no other host, the CDN included | `a_cdn_hop_on_another_origin_never_sees_the_token`, `a_hop_that_stays_on_the_hubs_origin_keeps_the_token` |
| A file is never downloaded twice at once | `two_downloads_of_one_file_never_run_at_once`, `a_file_is_claimed_once_in_any_case_until_the_claim_drops`, `a_partial_has_one_holder_at_a_time` |
| A download that does not fit the disk is refused before the first byte | `a_download_that_does_not_fit_the_free_space_is_refused_before_the_first_byte`, `a_resume_asks_only_for_the_space_the_rest_needs` |
| A server that cannot resume starts the file over, and a complete partial is verified | `a_server_that_ignores_range_restarts_the_file`, `a_416_to_a_resume_starts_the_file_over`, `a_complete_partial_is_verified_and_published_without_a_transfer`, `a_partial_longer_than_the_file_is_cut_back_and_the_file_starts_over` |
| A link that keeps dropping and keeps moving is not given up on, and a stalled one keeps its partial | `a_transfer_that_keeps_moving_is_not_given_up_on`, `a_transfer_that_stops_moving_keeps_its_partial_for_the_next_attempt` |
| A cancelled job publishes nothing, and a cancelled search ends | `a_cancelled_job_publishes_nothing_even_with_every_byte_staged`, `a_cancelled_search_ends_instead_of_listing_every_repository_as_unreadable` |
| A partial of an older version is never resumed, and the bytes are asked at the listed commit | `a_partial_of_an_older_version_is_cleared_and_never_resumed`, `the_bytes_are_asked_at_the_commit_the_listing_named_and_at_main_without_one` |
| A keyring that cannot be read does not stop a public search or download | `a_keyring_that_cannot_be_read_does_not_stop_a_public_search_and_says_so`, `a_public_download_goes_ahead_when_the_keyring_cannot_be_read`, `a_gated_repository_and_a_keyring_that_cannot_be_read_say_what_is_wrong` |
| The listing offers what a download accepts, and the fit never picks a shard, a projector or a helper file (a draft head such as `mtp-…` beside its model, a tokenizer alone); a repository whose only models name themselves drafts offers them as models | `the_listing_offers_what_a_download_accepts_and_all_of_it`, `the_fit_never_chooses_a_shard_a_projector_or_an_importance_matrix`, `a_quant_is_read_from_either_separator`, `a_file_is_a_model_a_shard_a_projector_an_importance_matrix_or_a_helper`, `a_repository_of_draft_models_alone_offers_them_as_models` |
| A licence is a statement in plain words, and an id the hub made up is never asked for | `a_licence_is_a_statement_in_plain_words`, `an_id_the_hub_made_up_is_never_asked_for` |
| A card whose `other` only links to the licence is refused in words that name that case, and nothing invisible is in a word a person is shown | `a_licence_is_a_statement_in_plain_words`, `plain_text_is_one_short_line_with_nothing_invisible` |
| A download counts the free space the **other** downloads running now expect to write | `the_space_check_counts_the_bytes_a_running_download_still_expects`, `a_claim_states_the_bytes_it_expects_for_the_other_downloads_of_the_service` |
| A file the models folder already has is refused before the hub is asked, and nothing is staged for it | `an_existing_target_is_refused_before_the_hub_is_asked`, `an_existing_target_is_not_overwritten` |
| A target path longer than the system opens is refused before a byte is asked | `a_target_path_longer_than_the_windows_limit_is_refused_up_front` |
| A model folder is downloaded whole from the tab: every member gets a digest, a small file the hub keeps in git is held to its listed length and git object id and gives the SHA-256 the download is checked against, and the plan writes nothing | `every_member_gets_a_digest_and_only_the_git_kept_files_are_read_at_the_commit`, `the_names_of_what_is_left_out_are_one_plain_line_each`, `a_listing_gives_every_member_what_it_proves_and_names_what_it_leaves_out`, `bytes_held_to_their_listed_object_id_become_a_file_with_their_own_sha256`, `the_object_id_is_what_git_hash_object_prints` |
| Bytes that are not the listed git object, a file that changed size, a weights file with no published digest, a file above the cap (also a `model.json` the hub keeps in LFS, which the plan would read whole): refused before a large byte, nothing written | `bytes_that_do_not_match_the_listed_object_id_are_refused_and_nothing_is_written`, `bytes_that_are_not_the_listed_file_are_refused_whatever_is_wrong_with_them`, `a_file_that_changed_size_is_refused_whether_it_grew_or_shrank`, `a_weights_file_or_a_large_file_with_no_published_digest_is_never_admitted`, `a_large_file_without_a_published_digest_stops_the_plan_before_any_byte_is_asked`, `nothing_larger_than_the_cap_is_read_into_memory_whatever_proof_the_listing_gives_it`, `a_model_json_listed_far_above_the_cap_is_refused_before_a_byte_of_it_is_asked` |
| A moved commit, no commit, a missing file, a model the pinned Edge0 does not run, a Q3_K release without scales, too little room, a path no system could write, a name that cannot be written: each refuses at its door and carries its code | `a_commit_is_needed_and_it_must_be_the_one_the_page_showed`, `a_folder_that_lacks_a_file_edge0_needs_names_the_first_missing_one`, `a_model_the_installed_edge0_does_not_run_is_refused_after_its_model_json_alone`, `only_a_model_the_installed_edge0_runs_is_taken_and_a_q3k_one_needs_its_scales`, `a_path_the_system_cannot_open_and_a_name_that_is_no_path_carry_codes_the_window_words`, `the_room_is_for_what_is_still_to_come_and_a_folder_already_here_needs_none`, `the_paths_of_the_folder_are_written_where_the_system_opens_them_and_nowhere_else`, `a_name_no_system_could_write_is_no_member_and_is_named_as_left_out`, `the_refusals_of_a_folder_carry_the_code_the_window_words_them_by` |
| The search says whether this PC runs the folder (measured for a shipped repository, estimated for another: the memory check's verdict and the shipped entry's measured floor moved to the folder's experts), what is here, what is still to download and what is free, what is here and what is free, and why the tab cannot download it | `the_estimate_is_the_reading_and_the_pack_verdict_of_the_same_folder_on_the_disk_and_more`, `a_folder_with_the_shipped_entrys_files_is_not_judged_more_kindly_than_the_entry`, `the_floor_moves_with_the_experts_of_the_folder`, `what_the_download_still_needs_counts_the_whole_files_and_the_staged_partials_like_the_plan`, `a_folder_no_shipped_candidate_sets_up_is_judged_by_an_estimate_and_says_so`, `a_folder_that_cannot_be_downloaded_says_why`, `the_search_reads_what_the_models_folder_holds_and_the_room_its_disk_has`, `a_member_is_whole_by_its_path_and_its_size_and_a_staged_partial_counts_as_arrived` |
| The folder is offered as the chain takes it (engine first, by name; every file with the plan's digest; a row with no arguments; the shipped repository as its candidate), already here is adopted, a second press adds nothing, a cancel stops it | `the_engine_is_asked_for_first_and_by_name_then_every_file_with_the_plans_digest`, `the_platforms_own_recipe_installs_the_engine_of_a_folder`, `the_row_is_the_folder_with_no_arguments_and_the_engines_default_context`, `a_folder_already_whole_on_disk_is_adopted_without_a_download`, `a_second_press_finds_the_row_and_downloads_nothing`, `a_file_of_the_name_but_another_size_stops_the_setup_and_is_left_as_it_is`, `the_plan_of_the_shipped_repository_is_the_shipped_candidate`, `a_cancel_during_a_download_ends_the_setup_cancelled_and_adds_nothing` |
| The setup job plans in its own thread, fails with the plan's code and adds nothing, runs one at a time and ends cancelled | `a_plan_that_holds_starts_the_chain_at_the_engine_and_the_log_names_what_was_left_out`, `a_folder_the_plan_refuses_fails_the_job_with_its_code_and_adds_nothing`, `a_second_setup_is_refused_while_one_runs_and_a_cancel_ends_the_first_cancelled`, `a_folder_is_refused_while_a_setup_runs_and_a_malformed_request_makes_no_job` |
| The lock of a partial is refused on an inode its name moved away from | `a_partial_opened_before_its_name_moved_away_is_not_locked_on_the_published_inode`, `a_partial_that_was_published_is_no_longer_the_one_at_its_name` |
| A download that carries a row adds it once the file is in place; one without never touches the catalog | `a_download_that_carries_a_row_adds_it_in_place_once_the_file_is_there`, `a_download_without_a_row_never_touches_the_catalog`, `a_download_with_a_row_is_a_catalog_write_and_one_without_is_not` |
| A taken key is numbered and no row is replaced; a catalog that moved keeps the file and says why | `a_taken_key_is_numbered_and_no_row_is_replaced`, `a_catalog_that_moved_while_the_bytes_came_down_refuses_the_row_and_keeps_the_file` |
| An engine that is not installed, or a key that is no key, is refused before a byte is asked | `an_engine_that_is_not_installed_is_refused_before_a_byte_is_asked_for`, `a_key_that_is_not_a_catalog_key_is_refused_before_a_byte_is_asked_for`, `without_a_catalog_a_download_that_would_add_a_row_is_refused_before_it_starts` |
| A name the daemon knows (a user-catalog key, an alias, a served id, a role name) is numbered, a key that would launch another row is refused, and the key is chosen at the write | `a_key_the_user_catalog_has_is_numbered_so_the_daemon_runs_the_downloaded_file`, `a_name_an_alias_or_a_served_id_holds_is_numbered_instead_of_refused_after_the_transfer`, `a_role_name_of_the_user_catalog_is_a_taken_name_too`, `a_key_that_would_launch_another_row_is_refused_with_nothing_written_and_the_file_kept`, `the_key_is_chosen_when_the_row_is_written_not_when_the_download_starts`, `a_catalog_with_every_number_taken_has_no_free_key_and_says_so` |
| A context of zero, fields that are no object, a plain-text secret and a key without room for its number are refused before a byte is asked | `a_context_of_zero_is_refused_before_a_byte_is_asked_for`, `fields_that_are_not_an_object_are_refused_before_a_byte_is_asked_for`, `a_secret_in_plain_text_is_refused_before_a_byte_is_asked_for`, `a_key_with_no_room_for_its_number_is_refused_before_a_byte_is_asked_for` |
| A validator that refuses, or an engine removed on the way, leaves the catalog as it was and the file where it is | `a_validator_that_refuses_leaves_the_catalog_as_it_was_and_the_file_where_it_is`, `an_engine_removed_while_the_bytes_come_down_leaves_the_file_and_says_so` |
| A refused row is told once by the core, without the library's words, as a notification when no panel is on screen, and in place (no notification) when one is | `src/desktop/unadded_tests.rs`, `desktop/ui/src/app/__tests__/downloadNotAdded.test.ts`, `desktop/ui/e2e/download-add.spec.ts` (`a_row_refused_while_no_panel_is_open_is_told_once_as_a_notification`, `a_row_the_library_could_not_write_leaves_the_file_and_offers_to_add_it_again`) |

## Archiving a model card

Disk runs out, and an old model's file is often the part worth less than its row: the card can hold
well-tuned knobs, aliases, capabilities and a hint that took an afternoon to write. Archiving a model
deletes its **data** and keeps the **card**: the row stays in the catalog, with every knob it had, and
gains `[models.archive]` ([configuration.md](configuration.md#modelsarchive)). The presence of that
table **is** the state; there is no second list, and taking it off makes the row a model again.

The desktop app does it in the Models page and in the card's menu, as a product job on the same
binding, validator and atomic write as every catalog change:

| Action | What it does, and what it refuses |
| --- | --- |
| `ArchiveModel { key, source }` | Computes the row's artifact — the file, every shard of a split GGUF, the whole directory of an engine that reads a folder — and which of those files a row that is **not** archived uses. |
| `ArchiveModels { keys }` | The bulk form, for the rows whose artifact is **already missing** — the 50 cards of an unmounted disk, the rows of a folder that was cleaned by hand. Nothing to delete, one write, one result. A row whose artifact is present is refused: its files and sizes belong in the dialog of one card, where the person sees them. |
| `UnarchiveModel { key }` | Takes `[models.archive]` off the row, and keeps `[models.source]`. Allowed only when the artifact is there again — every shard of a split GGUF, the whole directory. A refusal names the part that is missing. |
| `DownloadModel { repo, file, expected_sha256 }` and then `UnarchiveModel` | "Download again": the recorded origin states the repository, the revision, the file and the SHA-256 the hub published, the download verifies against that digest, and the card becomes a model. "Choose file…" is the existing file pick: it sets the row's `file`, then unarchives. |

`ArchiveModel` in detail:

- It writes the catalog first (`[models.archive]`, and `[models.source]` when the person confirmed an
  origin), then deletes the files the row owns alone.
- The result names what went, what stayed and why, with the bytes.
- Refused: a key the catalog has no row for, the catalog's `default_model` and `fallback_model`, the
  model the daemon runs, and a row that is archived already.

What the delete never does:

- It never deletes a file another row that is not archived uses. **The card goes into the archive and
  the weights stay**, and the dialog and the job's words name the cards that use the file
  (`kept a file that X uses`). When the last user of that file is archived, the file goes with it.
- It never touches a path outside the catalog's `model_dir`, **not even through a symlink**: a symlink
  in `model_dir` is removed as the link, and what it points at stays. A `file` that climbs out of
  `model_dir` is left alone and named in the result.
- It never counts bytes it did not delete: `freed_bytes` is `0` for a shared file, for an artifact
  that was already gone, and for a path outside `model_dir`.
- It never rewrites what it did not archive. The write is the byte-preserving editor: the comments,
  the blank lines, the inline spelling of a `models` array, the file's line endings and the byte at
  its end stay as they were, and a file whose shape the editor cannot reproduce is refused with the
  file untouched. Every refusal leaves the catalog byte for byte as it was.

What an archived row stops being, and what it keeps:

- It starts nothing. `/switch`, `/start`, `/restart` and `/fallback` answer `400` with
  `"error_code": "model_archived"` (the same by key, by alias and by the file named in a body), the
  tray does not offer it, and a role of it dispatches nowhere.
- It serves nothing. The routing view the public inference port publishes carries no row of it:
  `GET /v1/models` names none of it, and a request naming one of its names is a request naming no
  model in that routing mode — the model that runs under `gateway_routing = "loaded"`, the 404
  `model_not_found` under `"route"` and `"fixed"` ([control-api.md](control-api.md#the-model-a-request-names)).
- It is listed by `GET /models` as it is: `available=false`, `availability="archived"`,
  `archived_at`, `freed_bytes`, `source` ([control-api.md](control-api.md#the-archived-card-in-the-model-rows)).
- Its speed history, its prompt cache and its tuning recipes stay untouched. The card is a reference.

`ib doctor` (and the daemon's start-time validation) skips archived rows: no inventory line for them,
no launch to build, no missing-artifact complaint, and the summary counts what it skipped with
`archived=N` — printed only when the catalog has a card. A role that names a card is a `note:` line
naming the role, never a refusal. **A missing file of a row that is *not* archived stays an error**: a
card is a row that says on its own that its data went, and an unmounted disk is not that. Settings →
Diagnostics reads the same list: each missing-file row there gets "Archive", and the count line gets
"Archive all N", which is the bulk action above on exactly those keys.

An origin for a card that was never downloaded is proposed, never invented: the archive dialog reads
the row's `hint` for a `huggingface.co/<owner>/<repo>` URL, or an `owner/repo` that names a GGUF
repository, and the person confirms it; the confirmed origin is what `[models.source]` records. With
nothing to confirm the card is archived with no origin, and the way back is "Choose file…" or the HF
search pre-filled with the card's name.

## The diagnostic package

`ProductAction::ExportDiagnostics` writes the diagnostic package: one archive, where the desktop app
points it (there is no `ib` command for it). The default package holds **structured, typed data
only**. Two parts are an explicit choice, because they hold text nobody typed into a typed field:
the logs and the request history.

| Part | What it holds |
| --- | --- |
| `manifest.json` | the parts in the archive, the notice that the redaction is a best effort, what the scrubber looks for (`redacted`) and what it does not cover (`not_covered`) |
| `metadata.json` | the version of the product that wrote the package, and this machine's OS, architecture and feature set |
| `status.json` | `GET /status` as the daemon writes it; `configuration.last_error`, when the daemon reported a configuration error, is reduced to its kind and position |
| `models.json` | the rows of `GET /models` **through the public allowlist**: the catalog key, the context, the aliases, the roles that resolve to the model, and the slot facts of its launch — no file, no path, no program, no hint, no measured history |
| `gateway.json` | `GET /gateway`: the bound address, the port, the mode of the port's guard, and whether the bind reaches past this machine. Never the token |
| `doctor.json` | the configuration check of the product's own catalog, run in the exporting process, with each model's `source=` (its reference or file) taken out. A check that did not pass is reported as `{"valid": false, "error": {"kind", "file", "line", "column"}}` and never with the checker's words |
| `hardware.json` | the hardware inventory the product keeps: cards (name, memory, driver and compute capability, each only when the card states it) — the rows `nvidia-smi` reports, and on Linux the AMD and Intel cards of the kernel's `sysfs` behind them, never the graphics built into the processor — threads, memory, the tools it located |
| `configuration.json` | a **typed view** of the configuration, never a copy of the catalog: the launch policy of the settings, backends, presets, roles and model rows, and the typed knobs of a row's profile |
| `logs/<file>` | **only when the logs were chosen** — the last 200 lines of each of the twenty newest files of the product's log directory, read from the last megabyte of each file |
| `request-history.json` | **only when the history was chosen** — `GET /requests`, the control calls the daemon answered |

`configuration.json` in detail:

- Only the keys the catalog's schema names are in it, **at every level**, and only values of the type
  the schema gives the key: a flag, a number, a word from a closed list, an identifier, a short
  label, a list of those; paths and arguments are text and are scrubbed.
- A key the schema does not name, at any depth, is not in the package and is **counted** in
  `fields_left_out`, never named — free text (`hint`, `purpose`, `display_name`), `model_ref`, `env`,
  hook URLs, host lists, directories and any key added later.
- The weights directory and a backend program appear by name.

`logs/<file>` in detail:

- `daemon-start.log`, `daemon-start.log.1` and `daemon-last-words.txt` are never among them.
- The first two hold the daemon's standard error from its first moments, where a parser's report of a
  catalog it could not read quotes the line it choked on.
- The last is the daemon's final error, which can quote the line it choked on as well.

### What is redacted, and what is not promised

The package is **redacted on a best-effort basis**. The job's message, the manifest and the app all
say so, and so does this page: the scrubber removes the names and shapes it knows, not every word a
person wrote. **Read the package before you share it.**

Every part goes through the same scrubber (`service::scrub`), whatever was chosen. (The names of
`configuration.json` are the schema's and are trusted; its values are typed first and scrubbed
after.)

A catalog or a daemon that reports a configuration error is **never quoted**: a parser's
error carries the line it could not read, which is where a key pasted without its quotes sits, so
the package says the kind of fault, the file role, the line and the column and nothing else. For
the same reason the daemon's start log (`daemon-start.log`, which keeps that standard error) and
its last words (`daemon-last-words.txt`) are not collected, whatever was chosen.

- an unquoted value runs to the next space, to the quote that closes the string the pair sits in
  or to the bracket that closes its group: `DB_PASSWORD=a#b:c;d` loses `a#b:c;d`, not `a`. An
  authentication scheme (`Bearer`, `Basic`, `Token`) stays and the credential after it goes
  (`token: Bearer …`), and a call-like value goes whole (`token: Some("…")`);
- a field or key whose name suggests a secret, matched without regard to case, width, hidden marks,
  separator or number. The plain plural of a secret word is the same name:
  - `token`, `secret`, `password`, `passphrase`, `credential`, `authorization`, `bearer`, `cookie`,
    `api key`, `access key`, `private key`, `auth`, `pass`, `pwd`, `session`, `signature`, and a bare
    `key` (so `HF_TOKEN`, `apiKey`, `DB_PASS`, `--key`, `api_keys`, `X-Api-Keys` and `--api-keys` all
    count);
  - `max_tokens`, `prompt_tokens`, `token_embd`, `model_key`, `model_keys`, `tokenizer` and `monkeys`
    are not secrets.
- JSON is read by its structure (a log record, a document, JSON text inside a string), and the value
  after a secret flag in an argument list (`--api-key`, `--auth`, `-hft`, `-u`) goes. As does the
  value after an environment name (`"HF_TOKEN", "…"`), the value of a `[name, value]` pair and of
  `{"name": "HF_TOKEN", "value": …}` (and `{"Name": …, "Value": …}`, `ParameterKey`/`ParameterValue`,
  `valueFrom`, in any case). A JSON key is text too: it is scrubbed and its home collapsed. A log
  file that is one pretty-printed JSON document is read as a document before its last lines are cut;
- a URL's user info (`user:pass@`) and every query or fragment parameter that names a secret
  (`token`, `sig`, `signature`, `key`, `code`, `t`, …) or holds a secret shape, and the path of a
  webhook URL (`hooks.slack.com/services/…`, `…/webhooks/…`, `…/webhook/…`), which is its secret.
  A JSON-escaped slash (`https:\/\/host`) in a line is unescaped first;
- the value of an `Authorization` or `Cookie` header in any quoting, spacing or separator — up to the
  end of the line or the closing quote; the scheme word (`Bearer`, `Basic`) stays;
- an `@credential:` reference, and the word after `Bearer`;
- values that are secrets **by shape, under any name**:
  - the prefixes of GitHub (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_` and the fine-grained token
    prefix), Hugging Face (`hf_`), OpenAI and Anthropic (`sk-`), Slack, GitLab, npm, PyPI and Google
    keys;
  - an AWS key id (`AKIA…`), a JSON web token (`eyJ…` with two dots);
  - a run of **32 or more** characters of `A-Z a-z 0-9 _ - + /` that holds a letter and a digit with
    fewer than one `_` or `-` per eight characters (a hex digest or a random key; a model name such
    as `Qwen3-30B-A3B-Instruct-2507-UD-Q4_K_XL` has too many separators to count);
  - a path is judged one directory name at a time.
- the current user's home directory, replaced by `~` — as `$HOME` / `%USERPROFILE%` spell it, with or
  without a trailing separator, as the canonical path, with forward slashes, with the backslashes
  doubled inside a JSON document, and in any case for a Windows drive path.

What it does not do, and the manifest says so under `not_covered`:

- A secret written in prose, under a name and in a shape the scrubber does not know, stays
  (`token X`, `using key X`, a `.netrc` line).
- A value on the line after its name (`HF_TOKEN=` and then `X`; a Kubernetes `name:`/`value:` pair),
  a scheme-less `user:pass@host`, a password with an unescaped `/` in a URL, and a short flag
  whose letter means something else in other tools (`-p X`, `-pX`, `-k X`) stay.
- The home directory of **another user** and a user name outside a home directory stay.
- Text in a log stays as the backend wrote it, minus what is above. A verbose backend can print a
  prompt. The request-history choice covers the control call history only; it does not keep prompts
  out of a log, which is why the logs are a choice of their own: **"include logs — may contain
  secrets, review before sharing"**.
- A line that holds a fullwidth, zero-width or dash-variant character is folded to plain ASCII for
  the match, and so is written out.

The export starts and stops nothing: every read of the daemon is a `GET` on the control socket, the
configuration check runs in the app's own process, and no model is loaded for it. The archive is
written atomically with mode 0600 into a folder that already exists, to a path that ends in `.zip`,
and a file that is there — before the write, or created while it runs — is never overwritten. Move
the package somewhere of your own, and delete it when you are done with it.

## Terms

- **Daemon** (also the supervisor): the long-running `ib daemon` process. It
  owns the backend processes, runs one lifecycle change at a time, and answers
  the control API on the control socket.
- **Launcher**: `start-inference-brain.sh`, a shell script that runs `ib` with
  the checkout's catalog and the current user's state, cache and log
  directories.
- **Desktop app**: the `inference-brain` binary (the crate `inference-brain-desktop`): the Tauri window, tray
  and notifications of the desktop shell, over the library's `desktop` module. It
  owns the daemon the tray app's way and shares the app lock with it; see
  [Desktop app](#desktop-app).
- **Tray app**: `ib app`, a status-icon app that starts and owns one daemon;
  see [Tray app](#tray-app).
- **Desktop GUI**: the `inference-brain` binary, the native window for guided
  setup and model controls. It keeps its working catalog in its own data
  directory (see [Runtime data](#runtime-data)).
- **Primary model**: the model the daemon keeps loaded and serving.
- **Approval sidecar**: an optional second model server, named by
  `[settings].approval_model`. The daemon owns it like a backend and `unload`
  stops it; `daemon --idle` starts without it. It is not a second primary GPU
  tenant.
- **GPU tenant**: a process that holds the GPU for its work, such as the
  primary model or a lease holder.
- **Lease holder**: a local process that borrowed the GPU through
  `POST /lease`, identified by its `holder` name and its process ID.
- **Owner**: the person who runs the machine and the daemon. Where nothing acts
  automatically, for example after an unexpected backend exit, the decision is
  the owner's. `POST /lease/revoke` is the owner's override for GPU leases.
- **Generation**: the counter that identifies one launch of a model. Snapshots
  carry it so a client can tell data of different launches apart.
- **Slot**: one parallel request lane of a backend server. A **worker pool** is
  a model row that serves several slots and carries the `swarm` role; see
  [Worker pools](configuration.md#worker-pools).
