# Security policy

## Supported versions

Inference Brain is pre-1.0. Security fixes go to the latest release and to the
`main` branch; older releases are not patched. If you run a build from source,
update to the current `main` before you report, so that you know the problem is
still there.

## Reporting a vulnerability

Please do not open a public issue, pull request or discussion for a security
problem. Use GitHub's private vulnerability reporting instead: on the
repository page choose **Security**, then **Report a vulnerability**
(<https://github.com/mgeldi/inference-brain/security/advisories/new>). Only the
maintainer sees the report until a fix is out.

A useful report has:

- the version (`ib version`), how you installed it (release package, source
  build, Windows installer) and the operating system;
- what an attacker needs to start with (a local account, network access to the
  inference port, a web page open in the user's browser, a malicious model file
  or catalog) and what they gain;
- the smallest steps or request that show it, and what you expected instead;
- whether you have a fix or a mitigation in mind.

Remove personal paths, tokens and prompts from anything you attach. Do not
include a real gateway token; a placeholder is enough.

This is a small project maintained in spare time. Expect a first answer on a
best-effort basis; there is no guaranteed response time. When a report is
confirmed, the fix is prepared in private, released, and credited in the
advisory unless you prefer to stay unnamed. Please give a reasonable time to fix
the problem before you disclose it elsewhere.

## What is in scope

The parts of the product that guard something. The documents linked here are
the authority; this is only the list of places to look first.

- **The local control socket.** The daemon's control API listens on a Unix
  socket, not on a TCP port. On Linux the socket is mode 0600 inside a
  directory of mode 0700 that belongs to the user, in `XDG_RUNTIME_DIR` when
  that directory is owned by the user and not writable by others, else in
  `/tmp/inference-brain-<uid>`. On Windows the path is derived from the user's
  account. Any way for another local user, or for a web page, to reach it or to
  use a path that is not private is in scope. See
  [Runtime data](docs/operation.md#runtime-data) and the
  [control API](docs/control-api.md).
- **State files.** Files that hold paths, tokens or prompts are written
  atomically and privately (mode 0600, directories 0700). A wider mode, a write
  through a link or a torn file is in scope.
- **The gateway token.** The public inference port demands a bearer token by
  default. The token is stored in the OS keyring (the Secret Service through
  `secret-tool` on Linux, the Credential Manager on Windows) under the
  credential `gateway-token`; it is printed only by `ib gateway token` and must
  never reach a log, an event, an API answer or a document. A leak of the
  value, a keyring failure that is treated as a first start, a request served
  without the token while `gateway_auth` is `token`, and a way around the
  `Host` and `Origin` rules (DNS rebinding) are in scope. See
  [Guarding the public port](docs/operation.md#guarding-the-public-port-the-token-the-host-and-an-explicit-lan).
  Setting `gateway_auth = "off"` or binding the port beyond the loopback is
  an explicit choice of the operator and is documented as such.
- **The desktop shell.** A release build must be made with the
  `custom-protocol` feature, so that the window loads its front end from the
  app itself; without it the binary would load a development server on a
  loopback port, and the build refuses to compile. The window shows only the
  app's own pages and opens web links in the system browser. A way to make it
  load remote content or to run script from outside is in scope.
- **GPU leases and process control.** A lease is taken under a holder PID. The
  daemon signals only processes it started, and checks the identity of a
  process (its start time) before it acts on a PID it read from a request, a
  file or a socket; a recycled PID owns nothing. A way to make the daemon signal
  or attribute memory to a process that is not the holder's or its own is in
  scope.
- **Downloads and installers.** Backend downloads need an explicit action and
  are checked against the SHA-256 the plan pins. The release package and the
  Windows installer come with `SHA256SUMS`. The Windows installer is not
  code-signed yet; the SmartScreen warning is known and not a vulnerability.

## What is out of scope

- Vulnerabilities in the backends Inference Brain launches (llama.cpp, vLLM,
  NInfer, FreeToken, Strata, PolyStrata) and in the models they run. Report
  those to the project concerned. A way for Inference Brain to make such a
  backend less safe than its own documentation says (for example by passing it
  a non-loopback address that the operator did not ask for) is in scope.
- The external patches under [patches/](patches/README.md) as patches to other
  projects; how Inference Brain uses them is in scope.
- Attacks that need an attacker who already is the user, or who already has
  root, or physical access to an unlocked machine.
- Exposing the inference port to a network on purpose, or putting a reverse
  proxy in front of it, and the consequences the documentation describes (a
  local proxy makes every client loopback).
- Output of a model: wrong, harmful or private text that a model produced.
- Findings that need a modified build or a hand-edited state file that the
  daemon does not write itself.
