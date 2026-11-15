# Inference Brain for x86_64 Linux

The tray app, its desktop window and the `ib` command, built for x86_64 Linux and packaged so that
nothing is compiled at install: the files are copied into place and the launcher entries are
written with the paths they now live at.

Unpack the tarball, then install for your own account:

```bash
tar xzf inference-brain-<version>-x86_64-linux.tar.gz
cd inference-brain-<version>-x86_64-linux
./install.sh --user
```

`--user` is the default. It writes `ib` and `inference-brain` to `~/.local/bin` (add it to your
`PATH`), the two launcher entries and the icons under `$XDG_DATA_HOME`, and `app.toml` under
`$XDG_CONFIG_HOME` **only when you have none** — an existing settings file is kept. Start the window
first (`~/.local/bin/inference-brain`, or "Inference Brain" in the launcher): its setup makes the
catalog. The tray app (`~/.local/bin/ib app`) starts once there is one.

For every user of this machine, into a prefix you can write to (this script never escalates):

```bash
./install.sh --prefix /usr/local
```

Every file an install wrote is recorded in a manifest, and the removal follows that manifest and
nothing else. Your catalog, your settings, your data, your model weights and your engines stay.
To delete the data too, run `ib uninstall-data` first (it lists the folders; `--yes` deletes them):

```bash
./uninstall.sh --user
```

## Check the download

Beside the tarball is `SHA256SUMS`, written by the same build:

```bash
sha256sum -c SHA256SUMS
```

## The libraries the binaries need

`ib` needs the C library and `libgcc_s` only. The window (`inference-brain`) is a GTK 3 program
with a WebKitGTK webview, and its tray icon asks the desktop's StatusNotifier host over D-Bus. A
desktop that runs GNOME, KDE, XFCE, Cinnamon or a panel with a tray provides most of these already.

| The binary needs | Arch | Debian and Ubuntu |
| --- | --- | --- |
| `libc`, `libm`, `libgcc_s`, `libstdc++` | `glibc` `gcc-libs` | `libc6` `libgcc-s1` `libstdc++6` |
| `libgtk-3`, `libgdk-3`, `libgdk_pixbuf-2.0`, `libcairo`, `libglib-2.0` | `gtk3` `gdk-pixbuf2` `cairo` `glib2` `pango` | `libgtk-3-0t64` `libgdk-pixbuf-2.0-0` `libcairo2` `libglib2.0-0t64` `libpango-1.0-0` |
| `libwebkit2gtk-4.1`, `libjavascriptcoregtk-4.1`, `libsoup-3.0` | `webkit2gtk-4.1` `libsoup3` | `libwebkit2gtk-4.1-0` `libsoup-3.0-0` |
| `libdbus-1` (the tray, the scopes, the notifications) | `dbus` `dbus-broker` | `libdbus-1-3` `dbus-user-session` |
| the tray's StatusNotifier host, loaded at run time | `libayatana-appindicator` | `libayatana-appindicator3-1` |
| `libsecret` (the credential store, through `secret-tool`) | `libsecret` | `libsecret-tools` |
| a terminal for the dashboard, `xdg-open` for files | `xterm` `xdg-utils` | `xterm` `xdg-utils` |

The engines are not in this package and are not downloaded by it: llama.cpp, vLLM, FreeToken and
the rest are installed by the recipes of the app, by your package manager, or adopted from a folder
you already have. See the project's `docs/backend-installers.md`.

## The first run

The window opens a setup screen with an empty catalog; choose a backend recipe or adopt an existing
installation, then register model files. From the command line, name a catalog and check it without
loading a model:

```bash
~/.local/bin/ib --config /path/to/inference-brain.models.toml doctor
```

`docs/operation.md` of the project explains the catalog order, the daemon, the GPU leases and the
token in front of the public port.

## Licence

Apache-2.0 and MIT, dual, as shipped in `LICENSE-APACHE` and `LICENSE-MIT`. The licences and
copyright notices of the third-party code the programs include are in `THIRD-PARTY-NOTICES.txt`.
