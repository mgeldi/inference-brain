# Install, update and uninstall on Windows

The Windows installer is an unsigned preview for Windows 11 on a 64-bit PC (x86-64); it has not
been tried on Windows 10. It
installs for your own user account and asks for no administrator rights.

## Install

1. **Get the files.** You were sent them, or you take them from the project's
   [Releases](https://github.com/mgeldi/inference-brain/releases) page. There are three:
   `inference-brain-<version>-x86_64-windows-setup.exe` (the installer),
   `inference-brain-<version>-x86_64-windows-portable.zip` (the same programs without an
   installer) and `SHA256SUMS.txt` (checksums).
2. **Check the files (recommended).** Open PowerShell in the folder with the files and run
   `Get-FileHash -Algorithm SHA256 .\*.exe, .\*.zip`. Each hash must be the one in
   `SHA256SUMS.txt`. If one differs, do not run it.
3. **Run the installer.** Because the preview is not code-signed, Windows SmartScreen shows
   "Windows protected your PC". Choose "More info", then "Run anyway". On a German Windows the
   buttons read „Weitere Informationen" and „Trotzdem ausführen".
4. If the WebView2 runtime is missing, the installer downloads it. The installer speaks German on
   a German Windows and English otherwise.
5. **Start "Inference Brain"** from the Start menu. The window opens on the setup
   ([the first start](first-start.md)), and an icon appears in the notification area at the bottom
   right of the taskbar.

**The window and the icon.** Closing the window only hides it: Inference Brain keeps running in
the notification area, and your apps can still use it. Click the icon, or "Open window" in its
menu, to bring the window back. "Quit" in the icon's menu stops everything, the running model
included. The icon's menu can also start and stop the model, switch models, open the logs and
turn "Start at login" on or off.

**Start at login** is on after the setup: Inference Brain then starts with Windows and waits in
the notification area. The model loads at the first request. Turn it off in Settings, General,
"Start at login", or in the icon's menu.

## Where Inference Brain puts things

| What | Where |
| --- | --- |
| The programs (`inference-brain.exe`, `ib.exe`, `uninstall.exe`, licence files) | `%LOCALAPPDATA%\Inference Brain\` |
| Models, engines, downloads and logs | `%LOCALAPPDATA%\InferenceBrain\` (models in `models\`, logs in `logs\`) |
| Your settings and the model list the app keeps | `%LOCALAPPDATA%\inference-brain\` |
| A model list you write yourself (optional) | `%APPDATA%\inference-brain\catalog.toml` |
| The key for apps | Windows Credential Manager, entries named `InferenceBrain/...` |

Type a path such as `%LOCALAPPDATA%\InferenceBrain` into the address bar of File Explorer to open
it. Model files you added from another folder stay where they are; Inference Brain does not copy
them. The models folder can be changed in Settings, General, "Models folder".

## Update

The app checks once a day whether there is a new version. When there is one, a notification says so and
"Version … is available" stands at the foot of the sidebar:

1. Press **"Update"** there. "What is new" opens the page of the version.
2. Press **"Update now"**. The app downloads the installer and compares its SHA-256 checksum with the one
   the release lists. If they differ, nothing is installed.
3. The app closes, the installer runs without questions, and the app starts again.

A loaded model is unloaded and running requests end. If you close the dialog while it downloads, the
download goes on, and "Install now" in the same dialog installs it later. While an install or a model
download runs in the app, the update waits: start it again when that is done.

"Check for updates" in Settings, General looks at once. "Look for updates automatically" turns the daily
look off. It asks GitHub for the newest version and sends nothing about you or your models.

By hand it works too: quit Inference Brain from the notification-area icon ("Quit") and run the installer
of the new version, as above (SmartScreen asks again). The portable zip is updated by hand only.

The installer replaces the programs. Your models, engines, settings, logs and the key stay where
they are.

Engines are updated separately, inside the app: the Engines screen shows "Update" when a newer
tested version is available ([Engines](engines.md)).

## Uninstall

1. Quit Inference Brain from the notification-area icon ("Quit").
2. Open Windows Settings, Apps, Installed apps, find "Inference Brain" and choose Uninstall. Or
   run `uninstall.exe` in `%LOCALAPPDATA%\Inference Brain\`.
3. The uninstaller has one box: **"Also delete models, engines and settings"**. It is off by
   default.

| You leave the box off | You tick the box |
| --- | --- |
| The programs, the shortcuts and the "Start at login" entry are removed. Your models, engines, logs, settings and model list stay, so a later install finds them again. | The same, and also the folders `%LOCALAPPDATA%\InferenceBrain`, `%LOCALAPPDATA%\inference-brain` and `%APPDATA%\inference-brain`, the app's control folder in `%ProgramData%` (`IB-` and a code of your account) and the window's own web data. |

Even with the box ticked, two things stay:

- **Model files you added from another folder.** Delete them yourself if you no longer want them.
- **The key for apps** in the Windows Credential Manager. To remove it, open Credential Manager,
  Windows Credentials, and remove the entries that start with `InferenceBrain/`.

A silent uninstall (`uninstall.exe /S`) never deletes your data.

## Start fresh

A new install uses what an earlier one left in the folders above, the ports you set included; the
installer says so when it finds them. To start from nothing, either:

- **Uninstall with the box ticked** ("Also delete models, engines and settings"), then install
  again.
- **Delete the data and keep the install.** Quit Inference Brain from the notification-area icon,
  then run `& "$env:LOCALAPPDATA\Inference Brain\ib.exe" uninstall-data` in PowerShell (use the
  folder you installed to, if you chose another). It only lists the folders. Add `--yes` to delete
  them with everything in them: models, engines, logs and settings.

The key for apps and the model files you added from another folder stay either way. The next start
opens the setup again.

## The portable zip

The zip holds the same two programs without an installer. Unpack it, start
`inference-brain.exe`. To remove it, turn "Start at login" off in Settings first, then delete the
folder. Your models and settings live in the same folders as above.

## Linux

The code supports Linux, but this version's Linux package has not been checked again yet. The
steps are in [install from the release package](../../operation.md#install-from-the-release-package).
A copy installed with `install.sh --user` updates itself from the window as above. A tray app that runs
on its own (`ib app`) keeps the old version until you restart it. Every other install is told of
the new version and is updated the way it was installed.

Next: [the first start](first-start.md).
