// Sleep and memory: whether the conversation is saved around a switch (a catalog setting), the
// sleep-when-idle policy with its limits (the daemon's own hibernation policy, written through the
// typed `set_hibernation` action that sends only the field that changed), and the folder. Every
// control shows what the daemon reports and is "unknown" only while there is no daemon to report it;
// a refusal in the daemon's words appears at its row.
import { useEffect, useRef, useState } from 'react';

import { useAppState, useApi } from '../../../app/AppContext';
import { MemoryRail } from '../../../components/domain/MemoryRail';
import { Button } from '../../../components/ui/Button';
import { Stepper } from '../../../components/ui/Field';
import { Select } from '../../../components/ui/Select';
import { Switch } from '../../../components/ui/Switch';
import type { Status } from '../../../api';
import { useI18n } from '../../../i18n/react';
import { SLASH_SEPARATOR, SPACE } from '../../../lib/symbols';
import { describedBy, SetRow, SetSection } from '../layout';
import { SwitchRow } from '../rows';
import { DEFAULTS, GIB, IDLE_MINUTES, KEYS, MOST_SAVED, diskChoices, flag, setHibernation, text, withCurrent } from '../model';
import { noteModelOf, sleepNote, type NoteModel, type SleepNote } from '../sleepNote';
import { useRunAction, useSetting, type Setting } from '../useAction';

export const SLEEP_ID = 'cache';
const MILLISECONDS_PER_MINUTE = 60_000;
/** The stepper writes this long after its last press: several presses are one write, not a write each. */
export const STEP_WRITE_MS = 450;

type Policy = NonNullable<Status['hibernation']['policy']>;
type Translate = ReturnType<typeof useI18n>['t'];

/**
 * The words of a note about the running model's sleep. A cold sleep names the way to keep a
 * conversation (one slot) only to a launch that runs several: one that already runs one slot and
 * still sleeps cold is told so, not to do what it does.
 */
function noteText(note: SleepNote, model: NoteModel, t: Translate): string {
  switch (note.kind) {
    case 'cold':
      return t(model.oneSlot ? 'settings.sleep.idleColdOneSlot' : 'settings.sleep.idleCold', { model: model.name });
    case 'kept':
      return t('settings.sleep.idleKept', { model: model.name });
    case 'blocked':
      return t('settings.sleep.idleBlocked', { model: model.name, reason: note.reason });
  }
}

/** Sleep when idle: the switch, and how long "idle" is. Each writes its own field and nothing else. */
function IdleRow({ policy }: { readonly policy: Policy }) {
  const { t, format } = useI18n();
  const run = useRunAction();
  const enabled = useSetting(policy.enabled, (next) => run(setHibernation({ enabled: next })));
  const minutes = useSetting(policy.idle_minutes, (next) => run(setHibernation({ idle_minutes: next })));
  const entries = withCurrent(IDLE_MINUTES, policy.idle_minutes).map((value) => ({
    value: String(value),
    label: t('settings.sleep.idleAfter', { time: format.duration(value * MILLISECONDS_PER_MINUTE) }),
  }));
  const hibernation = useAppState((state) => state.dashboard?.status.hibernation ?? null);
  const rows = useAppState((state) => state.dashboard?.models.models);
  const note = hibernation === null ? null : sleepNote(hibernation);
  const noteMessage = note === null ? null : { tone: 'neutral' as const, text: noteText(note, noteModelOf(note.model, rows), t) };
  // One answer per row: a refusal of either control wins over a note, and a note of the save
  // over what the running model does.
  const message =
    [enabled.message, minutes.message].find((entry) => entry?.tone === 'error') ?? enabled.message ?? minutes.message ?? noteMessage;
  return (
    <SetRow id="sleep-idle" label={t('settings.sleep.idle')} description={t('settings.sleep.idleHint')} message={message}>
      <Select
        label={t('settings.sleep.idleTime')}
        value={String(minutes.value)}
        entries={entries}
        className="min-w-[8.5rem]"
        onValueChange={(next) => {
          if (!minutes.busy) void minutes.set(Number(next));
        }}
      />
      <Switch
        ariaLabel={t('settings.sleep.idle')}
        aria-describedby={describedBy('sleep-idle', true, message !== null)}
        checked={enabled.value}
        onCheckedChange={(next) => {
          if (!enabled.busy) void enabled.set(next);
        }}
      />
    </SetRow>
  );
}

/**
 * A stepper over one setting: a press shows its number at once and the write follows `STEP_WRITE_MS`
 * after the last press, so a run of presses is one write; a refusal puts the daemon's number back.
 */
function useStepper(setting: Setting<number>): { readonly value: number; readonly press: (next: number) => void } {
  const [draft, setDraft] = useState<number | null>(null);
  const timer = useRef(0);
  const latest = useRef(setting);
  useEffect(() => {
    latest.current = setting;
  });
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );
  const settle = (next: number): void => {
    const current = latest.current;
    if (current.busy) {
      // The last write is still out: wait for it, then write the number the person ended on.
      timer.current = window.setTimeout(() => {
        settle(next);
      }, STEP_WRITE_MS);
      return;
    }
    void (next === current.value ? Promise.resolve(true) : current.set(next)).then(() => {
      setDraft(null);
    });
  };
  const press = (next: number): void => {
    setDraft(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      settle(next);
    }, STEP_WRITE_MS);
  };
  return { value: draft ?? setting.value, press };
}

/** The most conversations kept and the disk space they may take; the rail shows what they take now. */
function SavedRow({ policy }: { readonly policy: Policy }) {
  const { t, format } = useI18n();
  const run = useRunAction();
  const usage = useAppState((state) => state.dashboard?.status.hibernation.cache_usage ?? null);
  const count = useSetting(policy.max_contexts, (next) => run(setHibernation({ max_contexts: next })));
  const stepped = useStepper(count);
  const limit = useSetting(policy.max_cache_bytes, (next) => run(setHibernation({ max_cache_bytes: next })));
  const used = usage?.bytes ?? 0;
  const entries = diskChoices(policy.max_cache_bytes).map((bytes) => ({
    value: String(bytes),
    // A preset is a round number of GB; a limit the person set another way keeps its own figure.
    label: bytes % GIB === 0 ? `${format.number(bytes / GIB)}${SPACE}${t('unit.gigabyte')}` : format.bytes(bytes),
  }));
  const message = [count.message, limit.message].find((entry) => entry?.tone === 'error') ?? count.message ?? limit.message;
  return (
    <SetRow id="sleep-saved" label={t('settings.sleep.saved')} description={t('settings.sleep.savedHint')} message={message} stack>
      <div className="grid w-full gap-4">
        <div className="grid grid-cols-[auto_minmax(0,auto)] items-center justify-start gap-x-6 gap-y-3">
          <span className="text-fg-2">{t('settings.sleep.count')}</span>
          {/* The stepper keeps its own width: a bare grid item would be stretched to the select's. */}
          <div>
            <Stepper
              value={stepped.value}
              min={1}
              max={Math.max(MOST_SAVED, stepped.value)}
              labels={{ decrease: t('settings.sleep.fewer'), increase: t('settings.sleep.more'), value: t('settings.sleep.countLabel') }}
              onValueChange={stepped.press}
            />
          </div>
          <span className="text-fg-2">{t('settings.sleep.disk')}</span>
          <Select
            label={t('settings.sleep.disk')}
            value={String(limit.value)}
            entries={entries}
            className="min-w-[8.5rem]"
            onValueChange={(next) => {
              if (!limit.busy) void limit.set(Number(next));
            }}
          />
        </div>
        {limit.value > 0 ? (
          <MemoryRail
            className="w-full"
            pool={t('settings.sleep.used')}
            used={format.bytes(used)}
            capacityText={`${SLASH_SEPARATOR}${SPACE}${format.bytes(limit.value)}`}
            capacity={limit.value}
            legend={false}
            summary={t('settings.sleep.rail', { used: format.bytes(used), limit: format.bytes(limit.value) })}
            segments={[{ kind: 'cache', amount: used, label: t('settings.sleep.saved'), valueText: format.bytes(used) }]}
          />
        ) : null}
      </div>
    </SetRow>
  );
}

function Unknown({ id, label, hint }: { readonly id: string; readonly label: string; readonly hint: string }) {
  const { t } = useI18n();
  return (
    <SetRow id={id} label={label} description={hint}>
      <span className="text-fg-3">{t('settings.common.unknown')}</span>
    </SetRow>
  );
}

function Folder() {
  const { t } = useI18n();
  const api = useApi();
  const run = useRunAction();
  const folder = useAppState((state) => text(state.product?.catalog.settings ?? {}, KEYS.promptCacheDir));
  const setting = useSetting<string | null>(folder, (next) => run({ action: 'save_settings', settings: { [KEYS.promptCacheDir]: next } }));
  const choose = (): void => {
    api.shell.pickFolder(t('settings.sleep.folderTitle')).then(
      (picked) => {
        if (picked !== null && picked !== setting.value) void setting.set(picked);
      },
      () => undefined,
    );
  };
  return (
    <SetRow id="sleep-folder" label={t('settings.sleep.folder')} description={t('settings.sleep.folderHint')} message={setting.message}>
      <code className="min-w-0 truncate font-mono text-code text-fg-2" title={setting.value ?? undefined}>
        {setting.value ?? t('settings.sleep.folderDefault')}
      </code>
      <Button variant="ghost" size="sm" disabled={setting.busy} onClick={choose}>
        {t('settings.sleep.folderChange')}
      </Button>
    </SetRow>
  );
}

export function Sleep() {
  const { t } = useI18n();
  const run = useRunAction();
  const promptCache = useAppState((state) => flag(state.product?.catalog.settings ?? {}, KEYS.promptCache) ?? DEFAULTS.promptCache);
  const expert = useAppState((state) => state.prefs?.mode === 'expert');
  const policy = useAppState((state) => state.dashboard?.status.hibernation.policy ?? null);
  return (
    <SetSection id={SLEEP_ID} title={t('settings.sleep.title')} meta={t('settings.sleep.meta')}>
      <SwitchRow
        id="sleep-save"
        label={t('settings.sleep.save')}
        keyName={expert ? KEYS.promptCache : undefined}
        description={t('settings.sleep.saveHint')}
        checked={promptCache}
        write={(next) => run({ action: 'save_settings', settings: { [KEYS.promptCache]: next } })}
      />
      {policy === null ? (
        <>
          <Unknown id="sleep-idle" label={t('settings.sleep.idle')} hint={t('settings.sleep.idleHint')} />
          <Unknown id="sleep-saved" label={t('settings.sleep.saved')} hint={t('settings.sleep.savedHint')} />
        </>
      ) : (
        <>
          <IdleRow policy={policy} />
          <SavedRow policy={policy} />
        </>
      )}
      <Folder />
    </SetSection>
  );
}
