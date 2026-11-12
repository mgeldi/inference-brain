// The raw arguments of a model: the text of the field and the list the catalog stores, the command
// the daemon says will run (pieces with the overridden ones struck and the raw ones marked), and the
// conflicts the preview names. Pure, so that a test reads every case in both directions.
import type { CommandPart } from '../../../components/domain/CommandPreview';
import type { ArgSpan, KnobState, PrecedenceRow, ProfilePreview } from '../../../api/preview';

const BLANK = /\s/;

/**
 * The arguments of a command line out of the text of the field: blanks separate them; single or
 * double quotes keep blanks inside one argument; inside double quotes a backslash escapes a quote
 * or a backslash. Outside quotes a backslash is a character like any other (a Windows path). A quote
 * that is never closed ends with the text.
 */
export function splitArgs(text: string): readonly string[] {
  const args: string[] = [];
  let current = '';
  let started = false;
  let quote: '"' | "'" | null = null;
  for (let index = 0; index < text.length; index += 1) {
    const char = text.charAt(index);
    const next = text.charAt(index + 1);
    if (quote === "'") {
      if (char === "'") quote = null;
      else current += char;
    } else if (quote === '"') {
      if (char === '\\' && (next === '"' || next === '\\')) {
        current += next;
        index += 1;
      } else if (char === '"') quote = null;
      else current += char;
    } else if (char === '"' || char === "'") {
      quote = char;
      started = true;
    } else if (BLANK.test(char)) {
      if (started) args.push(current);
      current = '';
      started = false;
    } else {
      current += char;
      started = true;
    }
  }
  if (started) args.push(current);
  return args;
}

function needsQuotes(argument: string): boolean {
  return argument === '' || /[\s"']/.test(argument);
}

/** One argument as the field writes it: quoted when it holds a blank or a quote, or is empty. */
export function quoteArg(argument: string): string {
  if (!needsQuotes(argument)) return argument;
  return `"${argument.replace(/(["\\])/g, '\\$1')}"`;
}

/** The text of `args`, on one line, so that `splitArgs` of it gives them back. */
export function joinArgs(args: readonly string[]): string {
  return args.map(quoteArg).join(' ');
}

export function sameArgs(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((argument, index) => argument === b[index]);
}

/** The raw arguments a catalog row states: its `args`, when that is a list of text. */
export function argsOfRow(fields: Readonly<Record<string, unknown>> | null): readonly string[] {
  const args = fields?.args;
  return Array.isArray(args) ? args.filter((argument): argument is string => typeof argument === 'string') : [];
}

// --- the command ------------------------------------------------------------------------------

/** The last part of a path, whichever slash it was written with. */
export function programName(program: string | null): string | null {
  if (program === null || program === '') return null;
  return program.split(/[\\/]/).filter((part) => part !== '').at(-1) ?? null;
}

/**
 * The command as the preview words it, in the pieces the preview draws: the program first (when
 * the row names one), then each piece as a plain part, a part a raw argument states (marked), or a
 * part a raw argument replaces (struck).
 */
export function commandParts(spans: readonly ArgSpan[], program: string | null, embedded?: (chars: number) => string): readonly CommandPart[] {
  const parts: CommandPart[] = [];
  const name = programName(program);
  if (name !== null) parts.push({ kind: 'program', text: name });
  for (const span of spans) {
    if (span.struck) parts.push({ kind: 'replaced', text: span.text });
    else if (span.source === 'raw') parts.push({ kind: 'override', text: span.text });
    else if (embedded !== undefined && isEmbeddedScript(span.text)) parts.push({ kind: 'plain', text: embedded(span.text.length) });
    else parts.push({ kind: 'plain', text: span.text });
  }
  return parts;
}

/** An argument this long and of several lines is a script handed to `python -c`, not a word to read (WIN-141). */
const EMBEDDED_MIN_CHARS = 200;

/** Whether `text` is a script the launch embeds (the Strata adapter, vLLM's entry point), drawn as its length. */
export function isEmbeddedScript(text: string): boolean {
  return text.length >= EMBEDDED_MIN_CHARS && text.includes('\n');
}

/** The whole command as text, for the copy button: the pieces that run, without the struck ones. */
export function commandText(spans: readonly ArgSpan[], program: string | null): string {
  const name = programName(program);
  const kept = spans.filter((span) => !span.struck).map((span) => span.text);
  return (name === null ? kept : [name, ...kept]).join(' ');
}

// --- the conflicts ----------------------------------------------------------------------------

export type Conflict =
  /** A typed setting that a raw argument holds: the raw one counts. */
  | { readonly kind: 'held'; readonly arg: string; readonly name: string }
  /** The ladder says the command states a value twice, in the library's words. */
  | { readonly kind: 'note'; readonly field: string; readonly value: string; readonly words: string };

function heldBy(knob: KnobState): string | null {
  return knob.gate.state === 'set_by_raw' ? knob.gate.arg : null;
}

/** The ladder row that a held knob already tells, so that it is listed once. */
function tells(knobs: readonly KnobState[], row: PrecedenceRow): boolean {
  return knobs.some((knob) => heldBy(knob) !== null && knob.knob === row.knob && knob.fields.includes(row.field));
}

/** What the raw arguments override or state twice, as the preview reports it; empty when nothing conflicts. */
export function conflictsOf(preview: ProfilePreview | null): readonly Conflict[] {
  if (preview === null) return [];
  const held: Conflict[] = preview.knobs.flatMap((knob) => {
    const arg = heldBy(knob);
    return arg === null ? [] : [{ kind: 'held' as const, arg, name: knob.name }];
  });
  const noted: Conflict[] = preview.precedence
    .filter((row) => row.note !== null && row.note !== '' && !tells(preview.knobs, row))
    .map((row) => ({ kind: 'note' as const, field: row.field, value: row.value, words: row.note ?? '' }));
  return [...held, ...noted];
}

/** The raw arguments that hold typed knobs, each once, in the order the knobs are declared. */
export function heldArgs(preview: ProfilePreview | null, names: readonly string[]): readonly string[] {
  if (preview === null) return [];
  const found = preview.knobs.filter((knob) => names.includes(knob.name)).flatMap((knob) => heldBy(knob) ?? []);
  return [...new Set(found)];
}
