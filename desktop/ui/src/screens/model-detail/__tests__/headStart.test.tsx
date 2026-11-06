import { renderToStaticMarkup } from 'react-dom/server';
import type { ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';

import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { HeadActions } from '../DetailHead';
import { headStartOf, saveThenStart, type HeadStartInput } from '../headStart';

// F5: the model page's head gets the start action the start page and the Models list have. Which
// words it says, and whether it can be pressed at all, is `headStart.ts`; `HeadActions` draws that
// and nothing else, so both are read here — the decision as data, the words as static markup.

const noop = (): void => undefined;
/** Nothing runs, the page is clean, the bar would save if it were asked. */
const CLEAN: HeadStartInput = { thisRuns: false, otherRuns: false, dirty: false, pending: false, canApply: true };

describe('headStartOf', () => {
  it('offers nothing while this model runs: the state line already says it runs', () => {
    expect(headStartOf({ ...CLEAN, thisRuns: true })).toEqual({ kind: 'none' });
    expect(headStartOf({ ...CLEAN, thisRuns: true, dirty: true })).toEqual({ kind: 'none' });
    expect(headStartOf({ ...CLEAN, thisRuns: true, otherRuns: true })).toEqual({ kind: 'none' });
  });

  it('says “Start” when nothing runs', () => {
    expect(headStartOf(CLEAN)).toEqual({ kind: 'start', label: 'modelDetail.head.start', enabled: true, variant: 'primary' });
  });

  it('says “Switch to this model” when another model runs', () => {
    expect(headStartOf({ ...CLEAN, otherRuns: true })).toEqual({ kind: 'switch', label: 'modelDetail.head.switchTo', enabled: true, variant: 'primary' });
  });

  it('says “Save and start” when the page is staged, whatever runs beside it', () => {
    const save = { kind: 'save-and-start', label: 'modelDetail.head.saveAndStart', enabled: true, variant: 'secondary' } as const;
    expect(headStartOf({ ...CLEAN, dirty: true })).toEqual(save);
    expect(headStartOf({ ...CLEAN, dirty: true, otherRuns: true })).toEqual(save);
  });

  it('is busy with the start page’s word while a start, a switch, or the save that comes first, is in flight', () => {
    expect(headStartOf({ ...CLEAN, pending: true })).toEqual({ kind: 'busy', label: 'home.head.starting', variant: 'primary' });
    expect(headStartOf({ ...CLEAN, otherRuns: true, pending: true })).toEqual({ kind: 'busy', label: 'home.head.starting', variant: 'primary' });
    // The save of a staged page comes first, and the bar keeps the page's one primary button.
    expect(headStartOf({ ...CLEAN, dirty: true, pending: true })).toEqual({ kind: 'busy', label: 'home.head.starting', variant: 'secondary' });
  });

  it('cannot save what the bar cannot save: an open entry holds “Save and start” back', () => {
    expect(headStartOf({ ...CLEAN, dirty: true, canApply: false })).toEqual({
      kind: 'save-and-start',
      label: 'modelDetail.head.saveAndStart',
      enabled: false,
      variant: 'secondary',
    });
  });
});

describe('saveThenStart', () => {
  it('starts the model when the save went through', async () => {
    const start = vi.fn((): Promise<void> => Promise.resolve());
    await expect(saveThenStart(() => Promise.resolve(true), start)).resolves.toBe(true);
    expect(start).toHaveBeenCalledTimes(1);
  });

  it('does not start the model when the save failed', async () => {
    const start = vi.fn((): Promise<void> => Promise.resolve());
    await expect(saveThenStart(() => Promise.resolve(false), start)).resolves.toBe(false);
    expect(start).not.toHaveBeenCalled();
  });
});

describe('the words of the head’s start, in English and in German', () => {
  const en = createI18n('en');
  const de = createI18n('de');

  it('are all there, and say what they do', () => {
    expect(en.t('modelDetail.head.start')).toBe('Start');
    expect(en.t('modelDetail.head.switchTo')).toBe('Switch to this model');
    expect(en.t('modelDetail.head.saveAndStart')).toBe('Save and start');
    expect(de.t('modelDetail.head.start')).toBe('Starten');
    expect(de.t('modelDetail.head.switchTo')).toBe('Zu diesem Modell wechseln');
    expect(de.t('modelDetail.head.saveAndStart')).toBe('Speichern und starten');
  });

  it('takes the in-flight word of the start page', () => {
    expect(en.t('home.head.starting')).toBe('Starting');
    expect(de.t('home.head.starting')).toBe('Startet');
  });
});

// --- drawing -------------------------------------------------------------------------------------

function draw(node: ReactNode, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(<I18nProvider language={language}>{node}</I18nProvider>);
}

function actions(input: HeadStartInput, running: boolean, unloadBusy = false): ReactNode {
  return (
    <HeadActions
      start={headStartOf(input)}
      running={running}
      pending={input.pending}
      unloadBusy={unloadBusy}
      onUnload={noop}
      onStart={noop}
      onSaveAndStart={noop}
    />
  );
}

/** The opening tag of every button the head draws. */
function tags(html: string): readonly string[] {
  return html.match(/<button[^>]*>/g) ?? [];
}

describe('the head’s actions draw the decision', () => {
  it('the start beside the title, in both languages, pressable', () => {
    expect(draw(<>{actions(CLEAN, false)}</>)).toContain('>Start<');
    expect(draw(<>{actions(CLEAN, false)}</>)).not.toContain('disabled=""');
    expect(draw(<>{actions({ ...CLEAN, otherRuns: true }, false)}</>)).toContain('>Switch to this model<');
    expect(draw(<>{actions({ ...CLEAN, dirty: true }, false)}</>)).toContain('>Save and start<');
    expect(draw(<>{actions(CLEAN, false)}</>, 'de')).toContain('>Starten<');
    expect(draw(<>{actions({ ...CLEAN, otherRuns: true }, false)}</>, 'de')).toContain('>Zu diesem Modell wechseln<');
    expect(draw(<>{actions({ ...CLEAN, dirty: true }, false)}</>, 'de')).toContain('>Speichern und starten<');
  });

  it('nothing at all for a model that runs and has nothing staged', () => {
    expect(draw(<>{actions({ ...CLEAN, thisRuns: true }, false)}</>)).toBe('');
  });

  it('busy and disabled with the start page’s word while the start is in flight', () => {
    const html = draw(<>{actions({ ...CLEAN, pending: true }, false)}</>);
    expect(html).toContain('>Starting<');
    expect(html).toContain('aria-busy="true"');
    expect(tags(html)).toHaveLength(1);
    expect(tags(html)[0]).toContain('disabled=""');
    expect(draw(<>{actions({ ...CLEAN, pending: true }, false)}</>, 'de')).toContain('>Startet<');
  });

  it('holds “Save and start” back when the bar cannot save, and says the words all the same', () => {
    const html = draw(<>{actions({ ...CLEAN, dirty: true, canApply: false }, false)}</>);
    expect(html).toContain('>Save and start<');
    expect(tags(html)).toHaveLength(1);
    expect(tags(html)[0]).toContain('disabled=""');
  });

  it('disables the Unload button while a start is in flight, as the start page’s head does', () => {
    const html = draw(<>{actions({ ...CLEAN, thisRuns: true, pending: true }, true)}</>);
    expect(html).toContain('>Unload<');
    expect(tags(html)).toHaveLength(1);
    expect(tags(html)[0]).toContain('disabled=""');
    const german = draw(<>{actions({ ...CLEAN, thisRuns: true, pending: true }, true)}</>, 'de');
    expect(german).toContain('>Entladen<');
  });

  it('leaves the Unload button alone when nothing is in flight, and busy while the unload itself runs', () => {
    const calm = draw(<>{actions({ ...CLEAN, thisRuns: true }, true)}</>);
    expect(tags(calm)).toHaveLength(1);
    expect(tags(calm)[0]).not.toContain('disabled=""');
    const busy = draw(<>{actions({ ...CLEAN, thisRuns: true }, true, true)}</>);
    expect(tags(busy)).toHaveLength(1);
    expect(tags(busy)[0]).toContain('disabled=""');
    expect(busy).toContain('aria-busy="true"');
  });

  it('draws both buttons for a model that runs with staged edits: Unload, and nothing to start', () => {
    const html = draw(<>{actions({ ...CLEAN, thisRuns: true, dirty: true }, true)}</>);
    expect(tags(html)).toHaveLength(1);
    expect(html).toContain('>Unload<');
  });
});
