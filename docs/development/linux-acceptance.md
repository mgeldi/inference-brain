# Linux acceptance after the Windows round

Most of what changed on Windows is not Windows-specific: the setup, the Strata draft layers (MTP),
the memory display, the sleep of an idle model, the gateway's guard and the speed figures live in
shared code. This is the checklist for the first run on a Linux machine (CachyOS, RTX 5090 with
32 GB, CUDA 13) after that round. It is a walk-through by hand, not a gate: the gate is
[Checks](../development.md#checks). Nothing here deletes a model unless a step says so.

## 1. Get the state

```bash
git fetch
git checkout main
git pull
git config core.hooksPath .githooks        # once per clone
```

## 2. Run the gate once

```bash
scripts/check.sh
```

About 37 test files that are Unix-only (`#[cfg(all(test, unix))]` or a single `#[cfg(unix)]` test)
were touched during the Windows work. They were compiled by a cross-check, never run. A red test
among them is an expected candidate, not a surprise: report each with its full output (the
test path, the assertion, the log) and do not fix the test to match first; the product line under
test may be what is wrong. Also run the headless build once, `cargo test --locked
--no-default-features`, and the desktop gate, `scripts/check-desktop.sh`
([Unix gating](../development.md#unix-gating)).

## 3. Build, start, doctor

Either way of the docs works; try the one you have not used:

- From source: `scripts/install-app.sh` ([tray app](../operation.md#tray-app)), or the build in
  [README.md](../../README.md#build-from-source).
- The Linux package: `scripts/package-linux.sh`, then `./install.sh --user` in the unpacked
  directory ([install from the release package](../operation.md#install-from-the-release-package)).

Then, from the checkout:

```bash
cargo run --locked --bin ib -- doctor --inventory
```

Expect the catalog to validate and one inventory line per model. Note every `note:` line.

## 4. End-to-end checks

Start with an empty data root if you want the first run (`ib uninstall-data` below, after the
rest), or with what is there. For each check: what to do, what to expect.

| Check | Do | Expect |
| --- | --- | --- |
| First run and one-button setup | Start the app, take the recommendation, press the one button ([first run](../operation.md#the-first-run), [recommended setup](../operation.md#the-recommended-setup)) | Engine and model download, the progress moves, a step that fetches nothing says it is preparing and shows no frozen download, the model answers in the Test |
| Swift 1.5 IQ3_S on Strata | Set it up on Strata | The start line carries none of the seven `STRATA_*` kernel switches that were forced off before, and loads the draft layers. Setup fetches about 4.9 GB. The engine log has `strata mtp: draft layer loaded` |
| Upgrade of an existing setup | With the model set up earlier without MTP, open its card or page | The offer "Make it faster (load MTP · 4.9 GB)", progress of the fetch, then a restart of the running model; the page says MTP only when the running line has it |
| Speed | Ask for long answers (about 1000 tokens) at temperature 0, several runs; not one-word prompts | Roughly 190 to 245 tokens/s on this card (the Windows measurement: 201 to 245, against 106 to 131 before). The first run after the engine starts is 15 to 25 % slower while the expert cache warms |
| Memory display | Load a model, watch the memory bar on Home | The loaded model's share is in the model's colour with a real figure, not zero or a dash |
| Sleep when idle | llama.cpp, one slot (`-np 1`), idle timeout reached ([hibernation](../hibernation.md)) | The model saves its cache and sleeps, or sleeps cold when the save fails; the next request wakes it. Never a 409 afterwards. The hint names the model and gives no `-np 1` advice for one slot |
| Gateway on the LAN | Give the model's raw arguments `--host 0.0.0.0` ([guarding the port](../operation.md#guarding-the-public-port-the-token-the-host-and-an-explicit-lan)); get the key with `ib gateway token`; from this machine and a second device call the port by LAN address and by host name | 200 with the key, 401 without it, 403 `host_forbidden` for a `Host` that is not this machine's. `GET /gateway` says `lan_exposed` |
| Switch chain | Switch across every installed engine in turn and back (`ib switch <key>`, or the window) | Each engine reaches ready, the previous one is gone, no leftover process, no stuck lease; `ib status` agrees with the window |
| Stop during a switch | Start a switch and stop it (`ib stop`, or the window) before the new model is ready | The switch ends, the state is `stopped` or the fallback, and a new start works |
| Speed figures | Compare Home and Activity with the engine's own log or `ib stats` | They agree with the engine; an answer under 256 tokens shows a dash, not a figure |
| FreeToken text | Open the FreeToken card or page on a machine or with the card listed | The text says it needs an NVIDIA card |
| Removing the data | `ib uninstall-data` (read the folders it prints), then `ib uninstall-data --yes` | Without `--yes` it only prints the data root, the settings folder and the catalog's folder. **With `--yes` it deletes them with everything in them: models, engines, logs and settings.** Quit the app first; the gateway key in the keyring and a model file added from another folder stay |

Run the last row last, and only on a machine whose models you can fetch again
([`ib uninstall-data`](../operation.md#commands)).

## 5. What to report back

- The failing tests with their names and full output, from every command above.
- The engine logs of every check that did not behave, from the log folder (`ib logs`, or the files
  under `$XDG_STATE_HOME/inference-brain/logs`).
- The speed table, in the form the repository publishes measurements: the hardware (card, driver,
  CUDA, RAM), the backend revision, the configuration (the model, the start line, the context, the
  temperature) and the method (prompt, tokens asked, runs, warm or first). Keep it separate from
  the synthetic gate, which is not a native qualification
  ([Tests](../../AGENTS.md#tests)).
