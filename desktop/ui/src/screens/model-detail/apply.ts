// What "apply" writes. The product's `edit_model` merges the fields it is given into the model's row
// of the catalog, so the page works out the fields from the row as it stands: the typed knobs go
// into the row's `[profile]` table (the whole table, because the merge replaces a table), and the
// memory goes where the row keeps it, the plain `context` of a row that has one (the total over its
// slots) or `context_per_slot` in the profile. When the preview says the edit lifts raw arguments
// into the profile (`lift_required`), the arguments that left are taken out of the row's `args`, so
// that the raw option does not outrank the typed one the person just set.
import type { ModelRow, JsonValue, ProductSnapshot } from '../../api';
import type { ArgvDiff, KnobEdit } from '../../api/preview';
import { KNOB } from './knobs';

type Record_ = Readonly<Record<string, unknown>>;

/** The knobs whose value the catalog writes as a number, not as text. */
const NUMBERS: ReadonlySet<string> = new Set([KNOB.context, KNOB.speculativeDepth, 'slots', 'speculative.depth_min', 'placement.gpu_layers', 'placement.moe_experts_in_ram', KNOB.ropeOriginal, KNOB.residentWindow]);

function isRecord(value: unknown): value is Record_ {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function wire(field: string, value: string): JsonValue {
  const number = /^\d+$/.test(value) ? Number(value) : null;
  if (number !== null && (NUMBERS.has(field) || field === KNOB.reasoningBudget)) return number;
  return value;
}

/** The catalog row of `key` as the product snapshot has it, with the memory the summary states. */
export function catalogRowOf(product: ProductSnapshot | null, key: string): { readonly fields: Record_; readonly context: number } | null {
  const row = product?.catalog.models.find((candidate) => candidate.key === key);
  return row === undefined ? null : { fields: row.fields, context: row.context };
}

/** Tokens a catalog `context` is for one slot of a row: a policy that divides the context gives each slot its share. */
export function slotFactor(row: Pick<ModelRow, 'slot_policy' | 'effective_slots'>): number {
  return row.slot_policy === 'split_evenly' ? Math.max(1, row.effective_slots ?? 1) : 1;
}

/** Sets `value` at the dotted `field` of a copy of `profile`; a K or V type of a one-word `kv` splits it into the pair. */
function setField(profile: Record<string, unknown>, field: string, value: JsonValue): void {
  const [head, ...rest] = field.split('.');
  if (head === undefined) return;
  if (rest.length === 0) {
    profile[head] = value;
    return;
  }
  const current = profile[head];
  const table: Record<string, unknown> = isRecord(current)
    ? { ...current }
    : head === 'kv' && typeof current === 'string'
      ? { k: current, v: current }
      : {};
  profile[head] = table;
  setField(table, rest.join('.'), value);
}

/** Takes the dotted `field` out of `profile` (a table left empty goes with it); true when it was there. */
function unsetField(profile: Record<string, unknown>, field: string): boolean {
  const [head, ...rest] = field.split('.');
  if (head === undefined || !(head in profile)) return false;
  if (rest.length === 0) return Reflect.deleteProperty(profile, head);
  const current = profile[head];
  if (!isRecord(current)) return false;
  const table: Record<string, unknown> = { ...current };
  const removed = unsetField(table, rest.join('.'));
  if (Object.keys(table).length === 0) Reflect.deleteProperty(profile, head);
  else profile[head] = table;
  return removed;
}

/** The arguments of `from` without the occurrences the lift took out (`lifted` is one string per occurrence, tokens joined by a space). */
export function argsAfterLift(from: readonly string[], lifted: readonly string[]): readonly string[] {
  const kept = [...from];
  for (const entry of lifted) {
    const tokens = entry.split(' ');
    for (let start = 0; start + tokens.length <= kept.length; start += 1) {
      if (tokens.every((token, offset) => kept[start + offset] === token)) {
        kept.splice(start, tokens.length);
        break;
      }
    }
  }
  return kept;
}

export interface FieldsInput {
  readonly row: Pick<ModelRow, 'slot_policy' | 'effective_slots'>;
  readonly catalog: { readonly fields: Record_; readonly context: number };
  readonly edits: readonly KnobEdit[];
  /** The actual total on the staged command when the engine supplies it. */
  readonly catalogContext?: number | null;
  readonly lift: ArgvDiff | null;
  /** The raw arguments the person typed, when they differ from the saved ones; `null` leaves `args` as it is. */
  readonly args?: readonly string[] | null;
  /** Fields that leave the row's typed profile ("No preset"). */
  readonly unset?: readonly string[];
  /** The name and the names for apps the person changed (`identity.ts`); a `null` leaves the row's as it is. */
  readonly names?: { readonly name: string | null; readonly alias: string | null };
}

/** The `fields` of the `edit_model` action. */
export function fieldsFor({ row, catalog, edits, lift, args = null, unset = [], names, catalogContext }: FieldsInput): JsonValue {
  const existing = isRecord(catalog.fields.profile) ? catalog.fields.profile : {};
  const profile: Record<string, unknown> = { ...existing };
  const fields: Record<string, JsonValue> = {};
  // A row states its memory as `context` or as `context_per_slot`, never both.
  const keepsContext = catalog.context > 0 && !(KNOB.context in existing);
  let touched = false;
  for (const field of unset) touched = unsetField(profile, field) || touched;
  for (const edit of edits) {
    if (edit.field === KNOB.context && keepsContext) {
      fields.context = catalogContext ?? Number(edit.value) * slotFactor(row);
    } else {
      setField(profile, edit.field, wire(edit.field, edit.value));
      touched = true;
    }
  }
  if (touched) fields.profile = profile as JsonValue;
  // The arguments the person typed replace the saved ones; what a typed edit lifts out of them leaves them either way.
  if (lift !== null) fields.args = [...argsAfterLift(args ?? lift.from, lift.lifted)];
  else if (args !== null) fields.args = [...args];
  // The two names are plain strings of the row, beside the profile.
  const name = names?.name ?? null;
  const alias = names?.alias ?? null;
  if (name !== null) fields.display_name = name;
  if (alias !== null) fields.alias = alias;
  return fields;
}
