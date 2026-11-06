// What the Roles screen shows of the day: how many requests each role name got, and how the routed
// switches went (how many, the last one, refused by rule).
//
// The daemon counts them (T-09L). The public inference port keeps the requests of the current
// **local day** under the name a client sent as `model` — a role name, a key, an alias, a served id
// — and the routed switches of that day, and serves both on `GET /gateway/usage`; the desktop core
// reads that route (`src/desktop/usage.rs`), the shell answers the command `role_usage`, and
// `tauriApi.ts` reads the reply with this schema. The fixture answers the same shape with the
// figures of the mockup (`fixtureRoles.ts`). The port keeps its figures in the memory of the run, so
// a restart of the daemon starts the day again: the keys that count since the start are what tells a
// quiet day from a fresh daemon, and no screen draws them yet.
//
// A window whose shell has no such command — one over a daemon that does not speak the route — is
// refused, and the page says what it cannot tell. The reader is tolerant like `schemas.ts` and
// repeats its private helpers: a missing key reads as its default, a key this build does not know is
// ignored.
import { z } from 'zod';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const count = z
  .number()
  .nullish()
  .transform((value) => value ?? 0);

/** An `Option<T>`: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A map of a name to a count: absent and `null` both read as the empty map. */
const counts = z
  .record(z.string(), count)
  .nullish()
  .transform((value) => value ?? {});

/** The last routed switch: when it landed and between which models (their catalog keys) it moved. */
export const LastSwitchSchema = z.object({
  /** Milliseconds since the epoch, of the moment the switch landed. */
  at_ms: count,
  /** The model the endpoint moved away from; the daemon sends `null` while it ran no launch of its own, read as empty. */
  from: text,
  /** The mode that ran there, `null` when it ran no mode of its own. */
  from_mode: maybe(z.string()),
  /** The model it moved to. */
  to: text,
  /** The mode the switch carried, `null` for a name that asked no mode. */
  to_mode: maybe(z.string()),
  /** The name of the request that asked for the switch: a role name when a role caused it. */
  role: text,
});

export const RoleUsageSchema = z.object({
  /** Requests since midnight, by the name the request carried as its model. A name with none is absent. */
  requests: counts,
  /** The same counts since the port was built. */
  requests_total: counts,
  switches: z
    .object({
      today: count,
      /** The switches that landed since the port was built. */
      since_start: count,
      last: maybe(LastSwitchSchema),
      /** Switches a rule turned away: the dwell, the per-minute limit or a backoff. */
      refused: count,
      /** The same refusals since the port was built. */
      refused_since_start: count,
    })
    .nullish()
    .transform(
      (value) => value ?? { today: 0, since_start: 0, last: null, refused: 0, refused_since_start: 0 },
    ),
});

export type RoleUsage = z.output<typeof RoleUsageSchema>;
export type LastSwitch = z.output<typeof LastSwitchSchema>;

/** The usage read of `IbApi`: absent on an API whose daemon cannot say (an older shell, a fixture
 * scenario built without it). */
export interface RoleUsageApi {
  today(): Promise<RoleUsage>;
}
