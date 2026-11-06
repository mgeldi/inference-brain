// The editor under the table: the name apps send, the model and the mode of one role, the warning
// when another role shares the model and not the mode, and the two buttons. A new role starts empty;
// an existing one starts as the daemon publishes it and keeps its name (a rename would be two
// writes, and the first could succeed without the second). Nothing is written until Save, and the
// words of a refusal are shown where the person is looking.
import { useState } from 'react';

import type { ModelRow } from '../../api';
import { ModelPicker } from '../../components/domain/ModelPicker';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Field, FieldMessage, Input } from '../../components/ui/Field';
import { Select, type SelectEntry } from '../../components/ui/Select';
import { useI18n } from '../../i18n/react';
import { usePickerModels } from '../models/usePicker';
import { ConflictNote } from './ConflictNote';
import { EDITOR_ID } from './layout';
import {
  conflictsOf,
  hasProblem,
  modesOf,
  problemsOf,
  sameDraft,
  SUGGESTED_NAMES,
  withModel,
  type Draft,
  type RoleEntry,
} from './model';
import type { WriteOutcome } from './useRoleActions';
import { modeLabel } from './words';

/** What stands for "no mode" in a menu, whose items cannot have an empty value. */
const NO_MODE = '-';

interface RoleEditorProps {
  readonly isNew: boolean;
  /** The role as the daemon publishes it, or the empty draft of a new one. */
  readonly saved: Draft;
  readonly roles: readonly RoleEntry[];
  readonly rows: readonly ModelRow[];
  /** The dwell of the routed switch, in seconds. */
  readonly dwellSeconds: number;
  /** How long the running launch took to get ready, in seconds, when the daemon says. */
  readonly startSeconds: number | null;
  /** The daemon does not answer: nothing can be written. */
  readonly disabled: boolean;
  readonly onSave: (draft: Draft) => Promise<WriteOutcome>;
  /** The draft went through: the screen moves to the role it made. */
  readonly onSaved: (draft: Draft) => void;
}

export function RoleEditor({ isNew, saved, roles, rows, dwellSeconds, startSeconds, disabled, onSave, onSaved }: RoleEditorProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const picker = usePickerModels('assign');
  const [draft, setDraft] = useState<Draft | null>(null);
  const [touched, setTouched] = useState(false);
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const current = draft ?? saved;
  const dirty = draft !== null && !sameDraft(draft, saved);
  const row = rows.find((candidate) => candidate.key === current.model);
  const modes = modesOf(row, current.mode);
  const problems = problemsOf(current, { isNew, existing: roles, rows });
  const conflicts = conflictsOf(roles, current);
  const modelName = row === undefined ? current.model : row.display_name === '' ? row.key : row.display_name;
  const edit = (next: Draft): void => {
    setDraft(next);
    setRefusal(null);
  };
  const quiet = !touched && current.name === '';
  const nameMessage =
    problems.name === null || (problems.name === 'empty' && quiet) ? null : t(`roles.editor.problem.${problems.name}`);
  const modelMessage =
    problems.model === 'unknown'
      ? t('roles.editor.problem.unknownModel', { model: current.model })
      : problems.model === 'none' && touched
        ? t('roles.editor.problem.noModel')
        : null;
  const save = (): void => {
    setTouched(true);
    if (hasProblem(problems) || busy) return;
    setBusy(true);
    setRefusal(null);
    void onSave(current).then((outcome) => {
      setBusy(false);
      if (!outcome.ok) {
        setRefusal(outcome.words ?? t('roles.editor.saveFailed'));
        return;
      }
      setDraft(null);
      onSaved(current);
    });
  };
  const modeEntries: SelectEntry[] = [
    { value: NO_MODE, label: modeLabel(null, i18n) },
    ...modes.map((word) => ({ value: word, label: modeLabel(word, i18n), meta: <span className="font-mono">{word}</span> })),
  ];
  return (
    <Card id={EDITOR_ID} aria-labelledby={`${EDITOR_ID}-title`} className="@container">
      <CardHeader
        level={2}
        title={
          <span id={`${EDITOR_ID}-title`}>
            {isNew ? (
              t('roles.editor.titleNew')
            ) : (
              <>
                {t('roles.editor.titleEdit')} <code className="font-mono text-code font-medium">{saved.name}</code>
              </>
            )}
          </span>
        }
        meta={dirty ? <span role="status">{t('roles.editor.changed')}</span> : undefined}
      />
      <CardBody className="grid gap-4">
        <div className="grid grid-cols-1 gap-x-5 gap-y-4 @min-[520px]:grid-cols-2 @min-[720px]:grid-cols-3">
          <div className="grid min-w-0 content-start gap-2">
            <Field label={t('roles.editor.name')} hint={t('roles.editor.nameHint')} message={nameMessage ?? undefined} tone={nameMessage === null ? 'neutral' : 'error'}>
              {(control) => (
                <Input
                  {...control}
                  mono
                  value={current.name}
                  readOnly={!isNew}
                  disabled={disabled}
                  placeholder={isNew ? t('roles.editor.namePlaceholder') : undefined}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => {
                    edit({ ...current, name: event.target.value });
                  }}
                  onBlur={() => {
                    setTouched(true);
                  }}
                />
              )}
            </Field>
            {isNew ? (
              <div role="group" aria-label={t('roles.editor.suggestions')} className="flex flex-wrap gap-1.5">
                {SUGGESTED_NAMES.filter((name) => !roles.some((role) => role.name === name)).map((name) => (
                  <Button
                    key={name}
                    variant="ghost"
                    size="sm"
                    className="font-mono text-code"
                    disabled={disabled}
                    onClick={() => {
                      edit({ ...current, name });
                    }}
                  >
                    {name}
                  </Button>
                ))}
              </div>
            ) : (
              <FieldMessage>{t('roles.editor.nameFixed')}</FieldMessage>
            )}
          </div>
          <Field label={t('roles.editor.model')} hint={t('roles.editor.modelHint')} message={modelMessage ?? undefined} tone={modelMessage === null ? 'neutral' : 'error'} className="content-start">
            {(control) => (
              <ModelPicker
                id={control.id}
                label={t('roles.editor.model')}
                className="w-full"
                disabled={disabled}
                placeholder={t('roles.editor.modelPlaceholder')}
                options={picker.options}
                words={picker.words}
                value={current.model}
                onValueChange={(key) => {
                  edit(withModel(current, key, rows));
                }}
              />
            )}
          </Field>
          <Field
            label={t('roles.editor.mode')}
            hint={t('roles.editor.modeHint')}
            message={modes.length === 0 && current.model !== '' && row !== undefined ? t('roles.editor.modeNone') : undefined}
            className="content-start"
          >
            {(control) => (
              <Select
                id={control.id}
                label={t('roles.editor.mode')}
                className="w-full"
                disabled={disabled || modes.length === 0}
                value={current.mode ?? NO_MODE}
                entries={modeEntries}
                onValueChange={(word) => {
                  edit({ ...current, mode: word === NO_MODE ? null : word });
                }}
              />
            )}
          </Field>
        </div>
        {conflicts.length === 0 ? null : <ConflictNote modelName={modelName} others={conflicts} dwellSeconds={dwellSeconds} startSeconds={startSeconds} />}
        {refusal === null ? null : (
          <p role="alert" className="m-0">
            <FieldMessage tone="error">
              {t('roles.editor.saveFailed')} {refusal}
            </FieldMessage>
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2">
          {conflicts[0] === undefined ? null : (
            <Button
              variant="ghost"
              size="sm"
              disabled={disabled}
              onClick={() => {
                const other = conflicts[0];
                if (other !== undefined) edit({ ...current, mode: other.mode });
              }}
            >
              {t('roles.editor.sameMode', { role: conflicts[0].name })}
            </Button>
          )}
          <span className="grow" />
          <Button
            variant="ghost"
            disabled={!dirty || busy}
            onClick={() => {
              setDraft(null);
              setRefusal(null);
              setTouched(false);
            }}
          >
            {t('roles.editor.discard')}
          </Button>
          <Button variant="secondary" busy={busy} disabled={disabled || busy || !dirty || hasProblem(problems)} onClick={save}>
            {busy ? t('roles.editor.saving') : t('roles.editor.save')}
          </Button>
        </div>
      </CardBody>
    </Card>
  );
}
