// The wire shapes of the **user** catalog's role table (T-054 prerequisite): the two actions that
// write it and the two documents a write answers. The Rust half of each is named beside it —
// `RoleAssigned`, `RoleCleared` and `RoleAssignment` of `src/product/types.rs`, written by
// `src/product/service/roles.rs`. The role entry as the daemon publishes it (the `roles` of
// `GET /models`) is `RoleDto` of `src/protocol/models.rs`, read by `RoleSchema` in `schemas.ts`;
// this file adds the name, which that table carries as its key.
//
// A role is never written to the shared catalog: the write lands in the file the daemon layers over
// the catalog it loads, and the daemon takes it up on its next catalog reload — no model is stopped
// and nothing is restarted for it. `path` in an answer is that file, so a screen can say where a
// role lives.
//
// `mode_conflict` is the reason for a warning, not a refusal: two roles that ask one model in
// **different** modes are allowed, and a request that moves between them restarts the model. The
// roles of the same model are listed in name order, from both catalogs.
//
// The reader is tolerant the way `schemas.ts` is, and repeats its private helpers (`text`, `flag`,
// `maybe`, `list`) because that file keeps them private: a key that is missing, or `null` where the
// Rust type has no `Option`, reads as its default; a key this build does not know is ignored. A
// value of the wrong type is an error, and every reader of a role write goes through these schemas.
import { z } from 'zod';

import type { JobId, ProductAction } from './types';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const flag = z
  .boolean()
  .nullish()
  .transform((value) => value ?? false);

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/**
 * `RoleAssignment` of `types.rs`: one role as the write reports it — the name a client sends in a
 * request's `model`, the catalog key it dispatches to, and the mode it asks of that model (`null`
 * for a role that names its model alone).
 */
export const RoleAssignmentSchema = z.object({
  name: text,
  model: text,
  mode: maybe(text),
});

/** `RoleAssigned` of `types.rs`: what `set_role` wrote, and every other role of that model. */
export const RoleAssignedSchema = z.object({
  role: text,
  model: text,
  mode: maybe(text),
  /** The user catalog the write landed in. */
  path: text,
  other_roles: list(RoleAssignmentSchema),
  mode_conflict: flag,
});

/** `RoleCleared` of `types.rs`: the role that is gone from the user catalog at `path`. */
export const RoleClearedSchema = z.object({
  role: text,
  path: text,
});

export type RoleAssignment = z.output<typeof RoleAssignmentSchema>;
export type RoleAssigned = z.output<typeof RoleAssignedSchema>;
export type RoleCleared = z.output<typeof RoleClearedSchema>;

/**
 * The action of `set_role`: `mode` is stated even when there is none, as every `Option` field of
 * `ProductAction` is (`port`, `variant`): the window sends `null`, it never leaves the key out.
 */
export function setRoleAction(name: string, model: string, mode: string | null): ProductAction {
  return { action: 'set_role', name, model, mode };
}

/** The action of `clear_role`: one role name of the user catalog. */
export function clearRoleAction(name: string): ProductAction {
  return { action: 'clear_role', name };
}

/**
 * The role methods of `IbApi`, in the shape of the registration the Roles screen adds:
 *
 * ```ts
 * readonly roles: {
 *   set(name: string, model: string, mode: string | null): Promise<JobId>;
 *   clear(name: string): Promise<JobId>;
 * };
 * ```
 *
 * Each starts a job; its answer arrives as the `result` of the job's `product` event, read with the
 * schemas above. Both dispatch the actions in this file and nothing else: the window never writes a
 * catalog file, and never sees the shared one.
 */
export interface RolesApi {
  set(name: string, model: string, mode: string | null): Promise<JobId>;
  clear(name: string): Promise<JobId>;
}
