import { renderToStaticMarkup } from 'react-dom/server';
import { beforeEach, describe, expect, it } from 'vitest';

import type { Dashboard, ModelRow, ProductSnapshot } from '../../../api';
import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { editModelEffect, renamedDashboard } from '../../../api/fixtureModelDetail';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { fieldsFor } from '../apply';
import { barOf, type BarInput } from '../bar';
import { changesOf } from '../changes';
import { IdentityCard } from '../expert/IdentityCard';
import { aliasNames, aliasProblemOf, bookOf, identityOf, savedIdentity, type IdentityState, type NameBook } from '../identity';
import { changeKinds, isStaged, NOTHING_STAGED } from '../staging';
import { visionOf } from '../vision';
import { changeText } from '../words';
import type { ModelDetail } from '../useModelDetail';

// The name of a model and the names an app sends for it (UI4): what counts as a change, which names
// the catalog refuses and how the page words it, what is written, what the bar says of it, and what
// the fixture's save does with it.

const KEY = 'aster-35b-a3b';
const en = createI18n('en');
const de = createI18n('de');

let ready: Scenario;
let dashboard: Dashboard;
let product: ProductSnapshot;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.dashboard === null) throw new Error('no dashboard');
  dashboard = ready.dashboard;
  product = ready.product;
});

function rowOf(key: string): ModelRow {
  const found = dashboard.models.models.find((candidate) => candidate.key === key);
  if (found === undefined) throw new Error(`no row ${key}`);
  return found;
}

const BOOK: NameBook = {
  rows: [
    { key: 'one', name: 'One', aliases: ['one', 'uno'], served: null },
    { key: 'two', name: 'Two', aliases: ['two'], served: 'shared-id' },
    { key: 'three', name: 'Three', aliases: ['three'], served: null },
  ],
  roles: ['coder', 'worker'],
};

describe('aliasNames', () => {
  it('reads the field the way the catalog does: split at commas, trimmed, the empty ones dropped', () => {
    expect(aliasNames('a, b ,,c')).toEqual(['a', 'b', 'c']);
    expect(aliasNames(' ,  ')).toEqual([]);
    expect(aliasNames('')).toEqual([]);
    expect(aliasNames('one name')).toEqual(['one name']);
  });
});

describe('aliasProblemOf', () => {
  const self = { key: 'one', served: null };

  it('has nothing against a name of its own, in any form', () => {
    for (const draft of ['one', 'uno', 'one, uno', 'brand-new', 'a, b, c', 'ONE']) expect(aliasProblemOf(draft, self, BOOK), draft).toBeNull();
  });

  it('refuses a draft with no name at all', () => {
    expect(aliasProblemOf('', self, BOOK)).toEqual({ kind: 'empty' });
    expect(aliasProblemOf(' , ', self, BOOK)).toEqual({ kind: 'empty' });
  });

  it('refuses a key or an alias of another row, naming the row', () => {
    expect(aliasProblemOf('two', self, BOOK)).toEqual({ kind: 'taken', name: 'two', owner: 'Two' });
    expect(aliasProblemOf('fine, three', self, BOOK)).toEqual({ kind: 'taken', name: 'three', owner: 'Three' });
    expect(aliasProblemOf('uno', { key: 'three', served: null }, BOOK)).toEqual({ kind: 'taken', name: 'uno', owner: 'One' });
  });

  it('refuses the name of a role', () => {
    expect(aliasProblemOf('coder', self, BOOK)).toEqual({ kind: 'role', name: 'coder' });
    expect(aliasProblemOf('fine, worker', self, BOOK)).toEqual({ kind: 'role', name: 'worker' });
  });

  it('refuses the id another row reports under, unless this row carries the same id', () => {
    expect(aliasProblemOf('shared-id', self, BOOK)).toEqual({ kind: 'taken', name: 'shared-id', owner: 'Two' });
    expect(aliasProblemOf('shared-id', { key: 'one', served: 'shared-id' }, BOOK)).toBeNull();
  });
});

describe('savedIdentity', () => {
  it('reads the names from the catalog row, and from the window’s list where the row leaves them out', () => {
    const row = { display_name: 'Listed', alias: 'listed' };
    expect(savedIdentity('k', { fields: { display_name: 'Written', alias: 'written, w' } }, row)).toEqual({ name: 'Written', alias: 'written, w' });
    expect(savedIdentity('k', { fields: {} }, row)).toEqual({ name: 'Listed', alias: 'listed' });
    expect(savedIdentity('k', null, row)).toEqual({ name: 'Listed', alias: 'listed' });
  });

  it('calls a row with no name by its key', () => {
    expect(savedIdentity('k', { fields: { display_name: '  ' } }, { display_name: '', alias: 'k' }).name).toBe('k');
  });
});

describe('identityOf', () => {
  const saved = { name: 'Aster', alias: 'aster, ast' };
  const self = { key: 'one', served: null };
  const state = (nameText: string | null, aliasText: string | null): IdentityState => identityOf({ nameText, aliasText, saved, self, book: BOOK });

  it('has no change while nothing is typed, and shows what is saved', () => {
    expect(state(null, null)).toMatchObject({ nameText: 'Aster', aliasText: 'aster, ast', name: null, alias: null, aliasProblem: null });
  });

  it('counts only what differs from the catalog', () => {
    expect(state('Aster', 'aster, ast').name).toBeNull();
    expect(state('  Aster  ', null).name).toBeNull();
    expect(state('Aster 2', null)).toMatchObject({ name: 'Aster 2', nameShown: 'Aster 2' });
    // The same names written otherwise are the same names.
    expect(state(null, 'ast,aster').alias).not.toBeNull();
    expect(state(null, ' aster ,ast, ').alias).toBeNull();
  });

  it('writes the names trimmed and joined by commas', () => {
    expect(state(null, ' aster , ast , other ').alias).toBe('aster,ast,other');
    expect(state('  Spaced  ', null).name).toBe('Spaced');
  });

  it('shows the key for a name that is left empty, and writes it empty', () => {
    expect(state('', null)).toMatchObject({ name: '', nameShown: 'one' });
    expect(identityOf({ nameText: '', aliasText: null, saved: { name: 'one', alias: 'one' }, self, book: BOOK }).name).toBeNull();
  });

  it('writes no invalid names, and says why', () => {
    expect(state(null, 'two')).toMatchObject({ alias: null, aliasProblem: { kind: 'taken', name: 'two', owner: 'Two' } });
    expect(state(null, '')).toMatchObject({ alias: null, aliasProblem: { kind: 'empty' }, aliasText: '' });
    expect(state('New', 'coder')).toMatchObject({ name: 'New', alias: null, aliasProblem: { kind: 'role', name: 'coder' } });
  });
});

describe('the book of the window', () => {
  it('lists every row with its names and the id it reports under, and the roles', () => {
    const served: ProductSnapshot = {
      ...product,
      catalog: { ...product.catalog, models: product.catalog.models.map((model) => (model.key === 'borealis-27b' ? { ...model, fields: { ...model.fields, served_model_id: 'family' } } : model)) },
    };
    const book = bookOf(dashboard, served);
    expect(book.rows.map((row) => row.key)).toEqual(dashboard.models.models.map((row) => row.key));
    expect(book.rows.find((row) => row.key === 'borealis-27b')).toMatchObject({ served: 'family', aliases: ['borealis-27b'] });
    expect(book.rows.find((row) => row.key === KEY)?.served).toBeNull();
    expect(book.roles).toEqual(expect.arrayContaining(['coder', 'worker']));
    expect(bookOf(null, null)).toEqual({ rows: [], roles: [] });
  });

  it('refuses, for a row of the fixture, the key and the alias of another and the name of a role', () => {
    const book = bookOf(dashboard, product);
    const self = { key: KEY, served: null };
    expect(aliasProblemOf('borealis-27b', self, book)).toMatchObject({ kind: 'taken', owner: 'Borealis 27B' });
    expect(aliasProblemOf('coder', self, book)).toMatchObject({ kind: 'role' });
    expect(aliasProblemOf('aster-chat', self, book)).toBeNull();
  });
});

describe('what is written', () => {
  it('puts the two names beside the profile, and nothing else of the row', () => {
    const row = rowOf(KEY);
    const catalog = { fields: {}, context: 0 };
    expect(fieldsFor({ row, catalog, edits: [], lift: null, names: { name: 'Renamed', alias: null } })).toEqual({ display_name: 'Renamed' });
    expect(fieldsFor({ row, catalog, edits: [], lift: null, names: { name: null, alias: 'a,b' } })).toEqual({ alias: 'a,b' });
    expect(fieldsFor({ row, catalog, edits: [], lift: null, names: { name: '', alias: 'a' } })).toEqual({ display_name: '', alias: 'a' });
    expect(fieldsFor({ row, catalog, edits: [], lift: null, names: { name: null, alias: null } })).toEqual({});
    expect(fieldsFor({ row, catalog, edits: [], lift: null })).toEqual({});
  });

  it('goes with the typed edits of the same save', () => {
    const row = rowOf(KEY);
    const fields = fieldsFor({ row, catalog: { fields: {}, context: 0 }, edits: [{ field: 'kv.k', value: 'q8_0' }], lift: null, names: { name: 'N', alias: null } });
    expect(fields).toMatchObject({ display_name: 'N', profile: { kv: { k: 'q8_0' } } });
  });
});

describe('the changes of the bar', () => {
  const names = (name: string | null, alias: string | null) => ({ name, alias });

  it('are listed after the others, name first', () => {
    expect(changeKinds([], NOTHING_STAGED, names('N', 'a'))).toEqual(['name', 'alias']);
    expect(changeKinds([], { ...NOTHING_STAGED, args: ['--x'] }, names(null, 'a'))).toEqual(['raw', 'alias']);
    expect(changeKinds([], NOTHING_STAGED, names(null, null))).toEqual([]);
    expect(changeKinds([{ field: 'context_per_slot', value: '1' }], NOTHING_STAGED, names('N', null))).toEqual(['context', 'name']);
  });

  it('say the new name, in both languages', () => {
    const base = { from: null, to: '', preset: null, thinking: null, vision: null };
    expect(changeText(en, { ...base, kind: 'name', value: 'Renamed' })).toBe('Name → Renamed');
    expect(changeText(en, { ...base, kind: 'alias', value: 'a,b' })).toBe('Name for apps → a,b');
    expect(changeText(de, { ...base, kind: 'alias', value: 'a,b' })).toBe('Name für Apps → a,b');
  });

  it('are worked out from the drafted names', () => {
    const identity = identityOf({ nameText: 'Renamed', aliasText: 'x,y', saved: { name: 'Aster', alias: 'aster' }, self: { key: KEY, served: null }, book: BOOK });
    const words = changesOf(en, { edits: [], staged: { ...NOTHING_STAGED, nameText: 'Renamed', aliasText: 'x,y' }, baseline: null, identity, vision: visionOf(null, null, null) });
    expect(words.map((word) => changeText(en, word))).toEqual(['Name → Renamed', 'Name for apps → x,y']);
  });

  it('count as staged while a name is being typed', () => {
    expect(isStaged({ ...NOTHING_STAGED, nameText: 'x' })).toBe(true);
    expect(isStaged({ ...NOTHING_STAGED, aliasText: 'x' })).toBe(true);
  });
});

describe('the bar for an entry that cannot be saved yet and for a name alone', () => {
  const base: BarInput = {
    running: true,
    changes: [{ kind: 'name', from: null, to: '', preset: null, thinking: null, vision: null, value: 'Renamed' }],
    nofit: false,
    phase: { kind: 'idle' },
    restart: { kind: 'known', ms: 8000 },
    savesConversation: true,
    engine: 'llama.cpp',
  };

  it('says a name alone needs no restart, and saves instead of applying', () => {
    const bar = barOf(en, { ...base, restarts: false });
    expect(bar.canApply).toBe(true);
    expect(bar.lead).toBe('Name → Renamed');
    expect(bar.rest).toBe('shown at once, no restart needed');
    expect(bar.applyLabel).toBe('save');
    expect(barOf(de, { ...base, restarts: false }).rest).toBe('wird sofort angezeigt, kein Neustart nötig');
  });

  it('keeps the restart of a running model for everything else', () => {
    expect(barOf(en, { ...base, restarts: true })).toMatchObject({ applyLabel: 'apply', rest: 'restart about 8\u00a0s · memory is saved first' });
    expect(barOf(en, base).applyLabel).toBe('apply');
  });

  it('holds the apply back while an entry is not finished, and still lists the rest', () => {
    const bar = barOf(en, { ...base, held: true });
    expect(bar.canApply).toBe(false);
    expect(bar.tone).toBe('pending');
    expect(bar.lead).toBe('Name → Renamed');
    expect(bar.rest).toBe('an entry above is not finished');
    expect(barOf(de, { ...base, held: true }).rest).toBe('eine Eingabe oben ist nicht fertig');
    expect(barOf(en, { ...base, changes: [], held: true })).toMatchObject({ lead: '', canApply: false });
  });

  it('shows the words of the daemon’s refusal, and allows another try only when nothing is held', () => {
    const phase = { kind: 'save-failed' as const, words: 'model name collision `x`' };
    expect(barOf(en, { ...base, phase }).rest).toBe('The settings were not saved: model name collision `x`');
    expect(barOf(en, { ...base, phase }).canApply).toBe(true);
    expect(barOf(en, { ...base, phase, held: true }).canApply).toBe(false);
  });
});

// --- the fixture's save ----------------------------------------------------------------------------

type Edit = Parameters<typeof editModelEffect>[1];

function edit(key: string, fields: Edit['fields']): Edit {
  return { action: 'edit_model', key, fields };
}

describe('the fixture answers a save of the names, and reflects it', () => {
  it('keeps a new name and new names for apps in the row', () => {
    const done = editModelEffect(product, edit(KEY, { display_name: 'Renamed', alias: 'aster-chat,aster' }));
    expect(done.error).toBeNull();
    const saved = done.product.catalog.models.find((model) => model.key === KEY);
    expect(saved).toMatchObject({ display_name: 'Renamed', fields: { display_name: 'Renamed', alias: 'aster-chat,aster' } });
    // The others are as they were.
    expect(done.product.catalog.models.filter((model) => model.key !== KEY)).toEqual(product.catalog.models.filter((model) => model.key !== KEY));
  });

  it('shows a blank name as the key, as the catalog’s summary does', () => {
    const saved = editModelEffect(product, edit(KEY, { display_name: '' })).product.catalog.models.find((model) => model.key === KEY);
    expect(saved?.display_name).toBe(KEY);
  });

  it('refuses a name for apps that another row claims, in the validator’s words, and writes nothing', () => {
    const done = editModelEffect(product, edit('borealis-27b', { alias: 'aster-35b-a3b' }));
    expect(done.error).toBe(
      'model name collision `aster-35b-a3b` between `aster-35b-a3b` and `borealis-27b`; a key, an alias and a role name name one model, and a served model id of one row is the name a family shares (R-M3-59)',
    );
    expect(done.product).toBe(product);
    // The row that comes first in the catalog is the first of the two.
    expect(editModelEffect(product, edit(KEY, { alias: 'borealis-27b' })).error).toContain('between `aster-35b-a3b` and `borealis-27b`');
    expect(editModelEffect(product, edit('halo-e4b', { alias: 'ok, borealis-27b' })).error).toContain('between `borealis-27b` and `halo-e4b`');
  });

  it('lets a row name itself, and takes a name for apps nobody has', () => {
    expect(editModelEffect(product, edit(KEY, { alias: KEY })).error).toBeNull();
    expect(editModelEffect(product, edit(KEY, { alias: 'a, b, c' })).error).toBeNull();
  });

  it('puts the new names into the list of the window', () => {
    const next = renamedDashboard(dashboard, edit(KEY, { display_name: 'Renamed', alias: 'x' }));
    expect(next.models.models.find((row) => row.key === KEY)).toMatchObject({ display_name: 'Renamed', alias: 'x' });
    expect(next.models.models.filter((row) => row.key !== KEY)).toEqual(dashboard.models.models.filter((row) => row.key !== KEY));
    expect(renamedDashboard(dashboard, edit(KEY, { context: 1 }))).toBe(dashboard);
    expect(renamedDashboard(dashboard, edit(KEY, { display_name: ' ' })).models.models.find((row) => row.key === KEY)?.display_name).toBe(KEY);
  });
});

// --- drawing -------------------------------------------------------------------------------------

function detailOf(nameText: string | null, aliasText: string | null): ModelDetail {
  const row = rowOf(KEY);
  const saved = savedIdentity(KEY, null, row);
  const identity = identityOf({ nameText, aliasText, saved, self: { key: KEY, served: null }, book: bookOf(dashboard, product) });
  return { row, identity, apply: { busy: false }, setName: () => undefined, setAlias: () => undefined } as unknown as ModelDetail;
}

function draw(detail: ModelDetail, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <IdentityCard detail={detail} />
    </I18nProvider>,
  );
}

describe('the two rows of the Expert view', () => {
  it('show the saved names under the labels “Name” and “Name for apps”, in both languages', () => {
    const english = draw(detailOf(null, null));
    expect(english).toContain('>Name<');
    expect(english).toContain('>Name for apps<');
    expect(english).toContain('value="Aster 35B-A3B"');
    expect(english).toContain('value="aster-35b-a3b"');
    expect(english).toContain('Shown in the window. Left empty, the key aster-35b-a3b is shown.');
    expect(english).toContain('The model id an app sends.');
    expect(english).not.toContain('aria-invalid="true"');
    const german = draw(detailOf(null, null), 'de');
    expect(german).toContain('>Name<');
    expect(german).toContain('>Name für Apps<');
    expect(german).toContain('Leer: der Schlüssel aster-35b-a3b.');
  });

  it('show what is typed', () => {
    const html = draw(detailOf('Renamed', 'x,y'));
    expect(html).toContain('value="Renamed"');
    expect(html).toContain('value="x,y"');
  });

  it('say what is wrong with a name for apps, in both languages, and mark the field', () => {
    const cases: readonly [string, string, string][] = [
      ['borealis-27b', '“borealis-27b” already belongs to Borealis 27B. A name reaches one model only.', '„borealis-27b“ gehört schon zu Borealis 27B. Ein Name führt nur zu einem Modell.'],
      ['coder', '“coder” is the name of a role. Choose another.', '„coder“ ist der Name einer Rolle. Einen anderen wählen.'],
      ['', 'No name for apps. Enter at least one, or apps cannot ask for this model.', 'Kein Name für Apps. Mindestens einen eintragen, sonst können Apps dieses Modell nicht anfragen.'],
    ];
    for (const [alias, english, german] of cases) {
      const html = draw(detailOf(null, alias));
      expect(html, alias).toContain(english);
      expect(html, alias).toContain('aria-invalid="true"');
      expect(draw(detailOf(null, alias), 'de'), alias).toContain(german);
    }
  });
});
