# Files

- [Control API contract and error mapping](control-api.md) - The local control socket's wire contract - reads served from published snapshots, mutations run on one lifecycle worker, typed DTOs and golden fixtures, the ControlError-to-HTTP status mapping, request framing limits and the event stream.
- [Daemon, control plane and published snapshot](control-plane.md) - How the daemon binds the control socket and runs its threads, how ControlPlane serializes lifecycle mutations on one worker, keeps reads lock-free through a typed PublishedSnapshot refreshed every 250 ms, observes the backend, and reloads the catalog.
