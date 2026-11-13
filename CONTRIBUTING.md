# Contributing to Inference Brain

Inference Brain is a local multi-backend inference manager: a daemon that
launches and supervises llama.cpp, vLLM, NInfer, FreeToken, Strata and PolyStrata
servers, with a desktop app, a terminal dashboard and a local control API. Linux
is the primary platform; the Windows build is a preview. The code is Rust, with a
Tauri and TypeScript desktop front end and a few Python adapters.

Bug reports, fixes, documentation corrections and backend adapters are welcome.
For a larger change, open an issue first so that the direction is agreed before
you write it.

Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md).

## Build and run the gate

There is no hosted CI that runs the tests. The gate is one local script, and it
is the same one the maintainer runs:

```bash
git config core.hooksPath .githooks   # once per clone: fmt and the privacy gate before each commit
scripts/check.sh                      # the gate
cargo test --locked <name>            # while iterating: one test, or every test whose path contains <name>
```

Run `scripts/check.sh` once before you open a pull request, not after every edit.
It stops at the first failing step and ends with `[check] ok`.

What you need:

- Rust through [rustup](https://rustup.rs/). `rust-toolchain.toml` pins the
  version and the first build fetches it, with rustfmt and Clippy.
- Python 3.11 or newer (the Python steps read TOML with `tomllib`), bash 4 or
  newer and GNU grep (the privacy gate).
- For the desktop step: node, pnpm and `pkg-config webkit2gtk-4.1`. A missing
  tool skips the step with a warning (`CHECK_DESKTOP=1` makes it a failure).
- Optional, each skipped with a warning when absent: `cargo-deny` (needs the
  network once, for the advisory database), the Windows cross-check
  (`rustup target add x86_64-pc-windows-gnu` and the mingw linker), `shellcheck`
  and `makepkg` for the package tests.

On Windows the gate runs from Git Bash; what it needs there (a real `python3`, the
tools on the Git Bash `PATH`) is in
[building on Windows](docs/development.md#building-on-windows). The steps, the
environment variables and the hook are described in
[docs/development.md](docs/development.md#checks). The gate uses fake backends
and synthetic fixtures. It downloads no weights and starts no inference engine.

New to the code? Read [The idea in five
minutes](docs/architecture.md#the-idea-in-five-minutes) first: what the gateway,
the supervisor and a backend adapter do, and where to start for each kind of
change. The module map is in [docs/architecture.md](docs/architecture.md).
[AGENTS.md](AGENTS.md) is the short working brief that coding agents read; it
is also a fair summary for people.

## Style

[docs/development/style.md](docs/development/style.md) holds the 17 binding
rules, the lint setup and the register of exceptions. A rule applies to every
new and changed line, and Clippy denies every lint crate-wide, so most
violations fail the gate. The ones changes break most often:

- No `unwrap`, `expect` or `panic!` outside tests (rule 1). Locks go through
  `LockExt` / `RwLockExt` (rule 2).
- Errors are `thiserror` enums; no `Result<_, String>` across modules (rule 3).
- Every spawn is owned and signals go through `platform::process` (rules 5, 6).
  State files are written atomically (rule 7).
- Parse once at the edge into `crate::protocol` types (rule 9). Functions stay
  within 60 lines, 5 parameters and 3 nesting levels (rule 10).
- Logic lives in the library; `src/main.rs` and `src/bin/` stay thin (rule 13).
- Tests use `testkit` (rule 15). Every module starts with a `//!` header
  (rule 17).

Backend differences belong in `BackendKind::capabilities()` and one adapter
module per backend under `src/backends/`, not in `if` chains at call sites.
Several files are already far past a reviewable size (see "File size" in
[AGENTS.md](AGENTS.md)); put new logic in a new module instead of growing them.

## Docs change with behaviour

Update the documentation in the same change as the behaviour:

| You change | Update |
| --- | --- |
| A control route | [docs/control-api.md](docs/control-api.md) |
| An environment variable | the tables in [docs/configuration.md](docs/configuration.md) |
| A catalog or overlay field | [docs/configuration.md](docs/configuration.md) |
| A command or option | `HELP_TEXT` in `src/cli/help.rs`, the usage text in `start-inference-brain.sh`, and the command tables in [docs/operation.md](docs/operation.md) |
| A module or a process boundary | [docs/architecture.md](docs/architecture.md) |
| The Windows build workflow, its Tauri overlay or the NSIS hook | [docs/development.md](docs/development.md#hosted-windows-build) and the Windows install section of [README.md](README.md) |
| Something a user notices | the version's section in [CHANGELOG.md](CHANGELOG.md) |

`tests/test_docs_drift.py` is part of the gate. It fails on an undocumented
environment variable, route or command, on a configuration key without a row in
`docs/configuration.md`, and on a broken relative link. It cannot tell whether
what you wrote is true, so read your own text once more.

## Tests

- Use synthetic fixtures and the fake backends under `tests/`. A test in the
  gate does not need a model, a GPU, a network or a running desktop session.
- A test that needs a real GPU, a real `/sys` or a timing budget is `#[ignore]`
  and listed under [Ignored tests](docs/development.md#ignored-tests).
- Unit tests of platform-neutral logic build on every target. Gate a module with
  `#[cfg(all(test, unix))]` only when its subject is a process, a Unix socket, a
  signal, file permissions or a bash fake backend; see
  [Unix gating](docs/development.md#unix-gating).
- Say in the pull request what the automated checks do not establish: native
  model compatibility, GPU throughput, memory capacity and desktop visual
  qualification need a real machine and are reported separately.
- A change to the desktop app comes with screenshots or a short description of
  what you saw in the running window.

## Privacy

The repository is public: keep out of it anything that is personal to you or to
your machine. `scripts/privacy-gate.sh` (a step of the gate, and part of the
pre-commit hook) scans for home paths, e-mail addresses and tokens. Do not commit
model weights, captured conversations, logs or benchmark dumps. Machine paths
belong in the ignored `inference-brain.local.toml`. Published measurements need
their hardware, backend revision, configuration and method.

## Pull requests

- One change per pull request: a fix, a feature, or a refactor, not a mix.
  Leave unrelated formatting and renames out.
- Branch from `main`, keep the history readable, and make sure the gate passes
  (`[check] ok`) before you ask for review.
- Fill in the pull request template: what and why, how you tested it, whether
  the docs changed.
- Be civil and stay on the technical point. The maintainer may edit or remove
  comments that are not, and may block accounts that keep posting them.

### Commit messages

Follow the history (`git log`). The subject is a conventional prefix, an area
in parentheses and a short description in the imperative or as a statement of
the result:

```
fix(desktop): the dist audit finds the fonts on Windows
feat(cli): ib version prints the version and reads no catalog
```

Common prefixes are `feat`, `fix`, `docs`, `test`, `refactor` and `chore`. The
body is English prose that says why: what was wrong or missing, what the change
does about it, and what you did not verify. No sign-off line and no
contributor licence agreement is required.

## Licence of contributions

Inference Brain is licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT license ([LICENSE-MIT](LICENSE-MIT)),
at your option. Unless you explicitly state otherwise, any contribution you
intentionally submit for inclusion in the work, as defined in the Apache-2.0
license, is dual licensed as above, without any additional terms or conditions:
what comes in is under the same terms as what goes out. This covers the
project's own code and documentation, not the external patches under
[patches/](patches/README.md), whose provenance and licensing are described
there. Only submit work that you wrote or that you are allowed to license this
way.

## The hosted Windows workflow

`.github/workflows/windows-build.yml` is the only hosted workflow. It builds the
Windows installer and a portable zip, and it runs no test. A green run says the
files could be built, nothing more, and it is not a substitute for
`scripts/check.sh`. See [Hosted Windows build](docs/development.md#hosted-windows-build).

## Security

Do not report a vulnerability in a public issue. Use the private channel
described in [SECURITY.md](SECURITY.md).
