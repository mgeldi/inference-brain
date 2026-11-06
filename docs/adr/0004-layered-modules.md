# 0004. Layered modules

Status: Accepted

## Context

One crate has no compiler-enforced module boundaries: any module may use any
other. Left alone, edges accumulate until modules depend on each other in both
directions, and a low-level helper ends up imported from a high-level module only
because it was convenient. The code then cannot be read, tested or split in
parts.

## Decision

Every module of the library sits in exactly one of ten layers, L0 to L9, listed in
the `LAYERS` table of `tests/test_architecture.py`:

> An edge may only go to the same or a lower layer, and the graph has no cycle.

An edge is a `crate::<module>` path in non-test code, counted from the module that
contains it. `tests/test_architecture.py` runs in the gate and fails on:

1. a dependency cycle between modules;
2. an edge to a higher layer, or a module that is in no layer or in two;
3. a `crate::<name>` path that is not a module (a reach-up into the crate root).

Its `BASELINE` of tolerated violations is empty, and a test keeps it empty. Code
under `#[cfg(test)]` is not counted, so tests may reach anywhere.

When a lower layer needs something from a higher one, the dependency is
inverted instead: the type moves down, the value is passed in, or the lower layer
declares a trait that the higher one implements (`GatewayHost`, the `platform::host`
seams). A module moves up a layer only with a one-line justification beside its
name in `LAYERS`; an upward edge alone is no reason.

## Consequences

- The dependency structure is a table in one file, and a new violation fails the
  gate instead of surviving review.
- Tests can use any module without affecting the production graph.
- The check reads source text. It does not see `super::` paths or glob imports,
  so a reviewer watches for those.
- The layers are the intended architecture, not the least the current edges need.
  Some modules sit higher than their edges require, so that new code has room.
- A split into crates stays cheap, because the layers are already acyclic
  ([decision 0001](0001-library-first-single-crate.md)).

The layers and their modules are in [Module map](../architecture.md#module-map).
