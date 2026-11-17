// Structural sharing: `shared(previous, next)` is `next`, with every array and plain object that
// holds the same values as its counterpart in `previous` replaced by that counterpart. The shell
// sends a whole new document every second (four times a second while a request runs) and the page
// parses each into a new tree, so without this every part of the dashboard is a new object on every
// tick and everything that reads one re-renders. With it, a part that did not change is the object
// the page already holds, and `===` says so in one comparison. Pure; neither input is written to.

type Record_ = Readonly<Record<string, unknown>>;

/** The fields that name a row of an array of rows: a catalog key, a job id. */
const IDENTITY_FIELDS = ['key', 'id'] as const;

function isRecord(value: unknown): value is Record_ {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return false;
  const prototype: unknown = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}

/** The text a row of `rows` is known by (all of them have one, no two the same), or `null` when the rows have no such name. */
function identityOf(rows: readonly unknown[]): ((row: unknown) => string | null) | null {
  const first = rows[0];
  if (!isRecord(first)) return null;
  for (const field of IDENTITY_FIELDS) {
    if (typeof first[field] !== 'string') continue;
    const names = new Set<string>();
    for (const row of rows) {
      const name = isRecord(row) ? row[field] : undefined;
      if (typeof name !== 'string' || names.has(name)) return null;
      names.add(name);
    }
    return (row) => {
      const name = isRecord(row) ? row[field] : undefined;
      return typeof name === 'string' ? name : null;
    };
  }
  return null;
}

function sharedRecord(previous: Record_, next: Record_): Record_ {
  const names = Object.keys(next);
  let same = names.length === Object.keys(previous).length;
  let result: Record<string, unknown> | null = null;
  for (const name of names) {
    const after = next[name];
    const known = Object.hasOwn(previous, name);
    const kept = known ? shared(previous[name], after) : after;
    if (!known || !Object.is(kept, previous[name])) same = false;
    if (!Object.is(kept, after)) {
      result ??= { ...next };
      result[name] = kept;
    }
  }
  return same ? previous : (result ?? next);
}

function sharedArray(previous: readonly unknown[], next: readonly unknown[]): readonly unknown[] {
  // Rows that carry a name are matched by it, so that a row inserted, removed or moved keeps the
  // identity of every row that did not change; anything else is matched by position.
  const nameOf = previous.length > 0 && next.length > 0 ? identityOf(previous) : null;
  const byName = nameOf === null ? null : new Map(previous.map((row) => [nameOf(row), row]));
  let same = previous.length === next.length;
  let result: unknown[] | null = null;
  for (let index = 0; index < next.length; index += 1) {
    const after = next[index];
    const name = nameOf?.(after) ?? null;
    const counterpart = byName === null ? previous[index] : name === null ? undefined : byName.get(name);
    const kept = shared(counterpart, after);
    if (!Object.is(kept, previous[index])) same = false;
    if (!Object.is(kept, after)) {
      result ??= [...next];
      result[index] = kept;
    }
  }
  return same ? previous : (result ?? next);
}

/** `next`, reusing every part of `previous` that holds the same values (`previous` itself when all of it does). */
export function shared<T>(previous: unknown, next: T): T {
  if (Object.is(previous, next)) return next;
  // A value of the same kind as `next` is what `previous` is, or `next` has nothing to share with it.
  // The kinds are narrowed on `next`, and the result is `next`'s type: a part kept from `previous` has
  // `next`'s shape, since it holds the same values.
  if (Array.isArray(next) && Array.isArray(previous)) return sharedArray(previous, next) as T;
  if (isRecord(next) && isRecord(previous)) return sharedRecord(previous, next) as T;
  return next;
}
