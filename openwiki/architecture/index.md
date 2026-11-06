# Files

- [Module map and layering rule](module-layering.md) - How the inference-brain library crate orders its modules into ten layers (L0 to L9), the single dependency rule, the seams that invert dependencies (GatewayHost, platform::host), and the Python test that enforces it.
- [System overview and process model](overview.md) - What inference-brain builds, which process owns which (tray app or GUI owns the daemon, the daemon owns the model server and the approval sidecar), the control socket versus the public inference port, build features, and the invariants that hold across the system.
