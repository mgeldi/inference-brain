import { renderToStaticMarkup } from 'react-dom/server';
import { beforeEach, describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../../api';
import { loadScenario, type Scenario } from '../../../../api/fixtureData';
import { createI18n } from '../../../../i18n';
import { I18nProvider } from '../../../../i18n/react';
import type { IdentityState } from '../../identity';
import type { ModelDetail } from '../../useModelDetail';
import { IdentityCard } from '../IdentityCard';

// F15: the one line under the two name fields, true because of the code it describes. What the code
// does was read on disk before the line was written:
//
// - `edit_model` (src/product/catalog.rs) writes the given fields onto the row it found by `key`, and
//   skips `key`, `backend_kind` and `backend_runtime` — kept by name in
//   `src/product/catalog_tests.rs::edit_model_cannot_change_identity_fields`;
// - the speed history's profile id (`from_launch` in src/model_profile.rs) hashes the model's **key**,
//   the weights and the projector (their size and mtime), the runtime program, the performance
//   arguments and the environment;
// - the prompt-cache identity (`cache_identity` in src/launcher/identity.rs) hashes the backend, the
//   runtime, the artifacts, the launch arguments and the environment;
// - `--alias`, `-a`, `--model-id` and `--served-model-name` stand in `IGNORED_VALUES` (src/identity.rs),
//   so a name for apps is in neither digest;
// - a saved conversation is keyed by the launch's model key and that fingerprint
//   (src/conversation_cache.rs);
// - the name an app sends is resolved by the key and the aliases, never by `display_name`
//   (src/config/mod.rs `resolve_model`); a name that two rows would claim is refused
//   (`validate_model_identities`).
//
// So saving changes the two names and nothing the model's history hangs on. The one sentence that has
// to be said is the one for apps: a changed name for apps is the name apps must send from then on.

const KEY = 'aster-35b-a3b';
const noop = (): void => undefined;
const SAVED = 'modelExpert.identity.saved';
const EN = 'Saving renames this model in place: key, settings, speed history and saved conversations stay. Apps must send the new name for apps.';
const DE = 'Das Speichern benennt dieses Modell um: Schlüssel, Einstellungen, Tempo-Verlauf und gespeicherte Gespräche bleiben. Apps senden danach den neuen Namen für Apps.';

let ready: Scenario;

beforeEach(async () => {
  ready = await loadScenario('ready');
});

function rowOf(key: string): ModelRow {
  const found = ready.dashboard?.models.models.find((candidate) => candidate.key === key);
  if (found === undefined) throw new Error(`no row ${key}`);
  return found;
}

/** The page's model, with the two name fields as they stand: the card draws from this and owns nothing. */
function detailOf(identity: Partial<IdentityState> = {}): ModelDetail {
  const row = rowOf(KEY);
  return {
    row,
    name: row.display_name,
    apply: { busy: false },
    identity: { nameText: row.display_name, aliasText: row.alias, nameShown: row.display_name, name: null, alias: null, aliasProblem: null, ...identity },
    setName: noop,
    setAlias: noop,
  } as unknown as ModelDetail;
}

function draw(detail: ModelDetail, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(<I18nProvider language={language}>{<IdentityCard detail={detail} />}</I18nProvider>);
}

describe('the line under the two name fields', () => {
  it('says what saving does, in English', () => {
    const html = draw(detailOf());
    expect(html).toContain('>Name<');
    expect(html).toContain('>Name for apps<');
    expect(html).toContain(EN);
    expect(html.split('Saving renames this model').length - 1).toBe(1);
  });

  it('says the same in German, addressing nobody', () => {
    const html = draw(detailOf(), 'de');
    expect(html).toContain('>Name<');
    expect(html).toContain(DE);
    expect(html).not.toMatch(/(?<!\p{L})(du|dein|deine|euer|Sie|Ihr|Ihre)(?!\p{L})/u);
  });

  it('stands under the fields, beside a name the catalog would refuse', () => {
    const html = draw(detailOf({ aliasText: 'borealis', aliasProblem: { kind: 'taken', name: 'borealis', owner: 'Borealis 27B' } }));
    expect(html).toContain('“borealis” already belongs to Borealis 27B');
    expect(html).toContain(EN);
  });

  it('is in both catalogs, and its placeholders agree', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    expect(en.t(SAVED)).toBe(EN);
    expect(de.t(SAVED)).toBe(DE);
    expect([...en.unfilled(SAVED)].sort()).toEqual([...de.unfilled(SAVED)].sort());
  });
});
