// The rows a setting is made of: a switch and a select apply at once; a field is typed, checked at
// the field (Enter or leaving it asks for the write, Esc gives the old value back) and only then
// written. Every row keeps its own answer: a refusal appears under its text, not in a toast.
import { useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';

import { Input } from '../../components/ui/Field';
import { Select, type SelectEntry } from '../../components/ui/Select';
import { Switch } from '../../components/ui/Switch';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { checkWhole, type Limits, type NumberProblem } from './model';
import { describedBy, SetRow } from './layout';
import { useSetting, type AppliesAt, type Outcome, type SettingMessage } from './useAction';

/** The words for what is wrong with a number. */
export function numberProblemText(t: I18n['t'], problem: NumberProblem): string {
  switch (problem.kind) {
    case 'empty':
      return t('settings.error.empty');
    case 'whole':
      return t('settings.error.whole');
    case 'atLeast':
      return t('settings.error.atLeast', { min: problem.min });
    case 'range':
      return t('settings.error.range', { min: problem.min, max: problem.max });
  }
}

interface CommonRowProps {
  readonly id: string;
  /** The name of the control, which is also the label of the row. */
  readonly label: string;
  readonly keyName?: string;
  readonly description?: ReactNode;
  readonly restartNeeded?: boolean;
  /** The value applies the next time a model starts (not a restart): says so in a badge and in the saved message. */
  readonly appliesAt?: AppliesAt;
  /** Why the control cannot be used yet; with it the control is shown but off. */
  readonly reason?: ReactNode;
  /** More under the text: how things stand, which is not the answer to a change. */
  readonly note?: ReactNode;
}

interface SwitchRowProps extends CommonRowProps {
  readonly checked: boolean;
  readonly write: (next: boolean) => Promise<Outcome>;
  readonly disabled?: boolean;
}

/** A setting that is on or off and applies at once. */
export function SwitchRow({ id, label, keyName, description, restartNeeded = false, appliesAt, reason, note, checked, write, disabled = false }: SwitchRowProps) {
  const setting = useSetting(checked, write, restartNeeded, appliesAt);
  return (
    <SetRow id={id} label={label} keyName={keyName} description={description} reason={reason} after={note} message={setting.message} restartNeeded={restartNeeded} appliesAt={appliesAt} pendingApply={setting.appliesLater}>
      <Switch
        ariaLabel={label}
        aria-describedby={describedBy(id, description !== undefined, setting.message !== null)}
        checked={setting.value}
        disabled={disabled}
        onCheckedChange={(next) => {
          if (!setting.busy) void setting.set(next);
        }}
      />
    </SetRow>
  );
}

interface SelectRowProps extends CommonRowProps {
  readonly value: string;
  readonly entries: readonly SelectEntry[];
  readonly write: (next: string) => Promise<Outcome>;
  readonly placeholder?: string;
  readonly disabled?: boolean;
}

/** A setting that is one of a few and applies at once. */
export function SelectRow({ id, label, keyName, description, restartNeeded = false, appliesAt, reason, value, entries, write, placeholder, disabled = false }: SelectRowProps) {
  const setting = useSetting(value, write, restartNeeded, appliesAt);
  return (
    <SetRow id={id} label={label} keyName={keyName} description={description} reason={reason} message={setting.message} restartNeeded={restartNeeded} appliesAt={appliesAt} pendingApply={setting.appliesLater}>
      <Select
        label={label}
        entries={entries}
        value={setting.value}
        placeholder={placeholder}
        disabled={disabled}
        onValueChange={(next) => {
          if (!setting.busy) void setting.set(next);
        }}
      />
    </SetRow>
  );
}

/** What reading a typed value gives: the value, or the words that say what is wrong. */
export type Parsed<T> = { readonly ok: true; readonly value: T } | { readonly ok: false; readonly message: string };

interface DraftArgs<T> {
  readonly current: T;
  readonly format: (value: T) => string;
  readonly parse: (input: string) => Parsed<T>;
  readonly write: (value: T) => Promise<Outcome>;
  readonly restartNeeded: boolean;
  readonly appliesAt?: AppliesAt;
}

interface DraftField {
  readonly text: string;
  readonly message: SettingMessage | null;
  /** A saved change that has not taken effect: the row's badge stands from then on. */
  readonly appliesLater: boolean;
  readonly invalid: boolean;
  readonly busy: boolean;
  readonly onChange: (input: string) => void;
  readonly onBlur: () => void;
  readonly onKeyDown: (event: KeyboardEvent<HTMLInputElement>) => void;
}

/**
 * A typed value: `text` follows the setting until the person types; a wrong value is answered
 * under the field and stays where it is typed; Esc brings the saved value back.
 */
export function useDraftField<T>({ current, format, parse, write, restartNeeded, appliesAt }: DraftArgs<T>): DraftField {
  const setting = useSetting(current, write, restartNeeded, appliesAt);
  const [draft, setDraft] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const inflight = useRef(false);

  const commit = async (): Promise<void> => {
    if (draft === null || inflight.current) return;
    const parsed = parse(draft);
    if (!parsed.ok) {
      setProblem(parsed.message);
      return;
    }
    if (format(parsed.value) === format(setting.value)) {
      setDraft(null);
      return;
    }
    inflight.current = true;
    const ok = await setting.set(parsed.value);
    inflight.current = false;
    if (ok) setDraft(null);
  };

  return {
    text: draft ?? format(setting.value),
    message: problem === null ? setting.message : { tone: 'error', text: problem },
    appliesLater: setting.appliesLater,
    invalid: problem !== null || setting.message?.tone === 'error',
    busy: setting.busy,
    onChange: (input) => {
      setDraft(input);
      setProblem(null);
      setting.clearMessage();
    },
    onBlur: () => {
      void commit();
    },
    onKeyDown: (event) => {
      if (event.key === 'Enter') {
        event.preventDefault();
        void commit();
      } else if (event.key === 'Escape' && draft !== null) {
        event.preventDefault();
        setDraft(null);
        setProblem(null);
        setting.clearMessage();
      }
    },
  };
}

interface NumberRowProps extends CommonRowProps {
  readonly value: number;
  readonly limits: Limits;
  readonly write: (next: number) => Promise<Outcome>;
  /** The unit after the field (`s`, `MiB`). */
  readonly unit?: string;
  /** Digits are a literal: Geist Mono (ports) rather than tabular Inter (counts). */
  readonly mono?: boolean;
}

/** A whole number with limits, written when the field is left. */
export function NumberRow({ id, label, keyName, description, restartNeeded = false, appliesAt, reason, value, limits, write, unit, mono = false }: NumberRowProps) {
  const { t } = useI18n();
  const field = useDraftField<number>({
    current: value,
    format: String,
    parse: (input) => {
      const check = checkWhole(input, limits);
      return check.ok ? { ok: true, value: check.value } : { ok: false, message: numberProblemText(t, check.problem) };
    },
    write,
    restartNeeded,
    appliesAt,
  });
  return (
    <SetRow id={id} label={label} keyName={keyName} description={description} reason={reason} message={field.message} restartNeeded={restartNeeded} appliesAt={appliesAt} pendingApply={field.appliesLater}>
      <Input
        mono={mono}
        numeric={!mono}
        inputMode="numeric"
        autoComplete="off"
        spellCheck={false}
        aria-label={label}
        aria-invalid={field.invalid ? true : undefined}
        aria-describedby={describedBy(id, description !== undefined, field.message !== null)}
        aria-busy={field.busy ? true : undefined}
        className="w-24 text-right"
        value={field.text}
        onChange={(event) => {
          field.onChange(event.target.value);
        }}
        onBlur={field.onBlur}
        onKeyDown={field.onKeyDown}
      />
      {unit === undefined ? null : <span className="text-fg-3">{unit}</span>}
    </SetRow>
  );
}

interface TextRowProps extends CommonRowProps {
  /** `null` is a key the catalog leaves out. */
  readonly value: string | null;
  readonly parse: (input: string) => Parsed<string | null>;
  readonly write: (next: string | null) => Promise<Outcome>;
  readonly placeholder?: string;
  readonly disabled?: boolean;
}

/** A short literal (a preset name), written when the field is left; empty takes the key out. */
export function TextRow({ id, label, keyName, description, restartNeeded = false, appliesAt, reason, value, parse, write, placeholder, disabled = false }: TextRowProps) {
  const field = useDraftField<string | null>({
    current: value,
    format: (current) => current ?? '',
    parse,
    write,
    restartNeeded,
    appliesAt,
  });
  return (
    <SetRow id={id} label={label} keyName={keyName} description={description} reason={reason} message={field.message} restartNeeded={restartNeeded} appliesAt={appliesAt} pendingApply={field.appliesLater}>
      <Input
        mono
        autoComplete="off"
        spellCheck={false}
        aria-label={label}
        aria-invalid={field.invalid ? true : undefined}
        aria-describedby={describedBy(id, description !== undefined, field.message !== null)}
        aria-busy={field.busy ? true : undefined}
        placeholder={placeholder}
        disabled={disabled}
        className="w-48"
        value={field.text}
        onChange={(event) => {
          field.onChange(event.target.value);
        }}
        onBlur={field.onBlur}
        onKeyDown={field.onKeyDown}
      />
    </SetRow>
  );
}
