// PL1: the words of a typed profile's refusal, by the code the preview's gate carries. A German page
// shows no English sentence the window owns, and the English value stays the library's own words.
// The gate here is the one the fixture answers for a real scenario document, so the pin ties the
// catalog to the wire, not to a literal in this file.
import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import type { KnobGate } from '../../../api/preview';
import { createI18n } from '../../../i18n';
import { LIFT_KEYS, isLiftCode, liftSentence, liftWords } from '../liftWords';
import { X, rowGate } from '../expert/profile';

const en = createI18n('en');
const de = createI18n('de');

/** The gate the preview answers for the row's offload rules: a real locked knob of the wire document. */
async function offloadGate(): Promise<KnobGate> {
  const scenario = await loadScenario('ready');
  const knob = (scenario.preview?.knobs ?? []).find((candidate) => candidate.name === 'placement.offload_rules');
  if (knob === undefined) throw new Error('the scenario preview names the rule list');
  return knob.gate;
}

describe('the lift refusal in the window’s language', () => {
  it('words the code the gate carries, in German and in English', async () => {
    const gate = await offloadGate();

    expect(gate.state).toBe('locked');
    if (gate.state !== 'locked') return;
    expect(gate.code).toBe('order_not_representable');
    expect(gate.field).toBe('tensor_overrides');
    // The English value is the library's sentence, word for word (copy.md).
    expect(liftWords(en, gate)).toBe(gate.reason);
    // The German page answers in German and names the field.
    const german = liftWords(de, gate) ?? '';
    expect(german).not.toBe(gate.reason);
    expect(german).toContain('`tensor_overrides`');
    expect(german).toContain('lässt sich nicht in der Reihenfolge schreiben');
    expect(german).toContain('`args` bearbeiten');
    expect(german).not.toContain('cannot be written');
  });

  it('carries the code through the row’s gate', async () => {
    const scenario = await loadScenario('ready');
    const gate = rowGate(scenario.preview, [X.offloadRules]);

    expect(gate.kind).toBe('locked');
    if (gate.kind !== 'locked') return;
    expect(gate.code).toBe('order_not_representable');
    expect(liftWords(de, gate)).toContain('Reihenfolge');
  });

  it('has German words for every code it maps, and names what its template names', () => {
    const keys = Object.keys(LIFT_KEYS);

    expect(keys.length).toBeGreaterThan(4);
    for (const code of keys) {
      const key = LIFT_KEYS[code as keyof typeof LIFT_KEYS];
      const english = en.dynamic(key, { field: 'FIELD', option: 'OPTION' });
      const german = de.dynamic(key, { field: 'FIELD', option: 'OPTION' });

      expect(german.trim(), code).not.toBe('');
      expect(german, code).not.toBe(english);
      expect(german.includes('{'), code).toBe(false);
      if (english.includes('FIELD')) expect(german, code).toContain('FIELD');
      if (english.includes('OPTION')) expect(german, code).toContain('OPTION');
    }
  });

  it('shows a code it has no words for as the library’s sentence, behind a lead', () => {
    const refusal = { reason: 'the row states no slot count, so the server picks it', code: 'unknown_to_this_build' };

    expect(isLiftCode(refusal.code)).toBe(false);
    expect(liftWords(en, refusal)).toBeNull();
    expect(liftWords(de, refusal)).toBeNull();
    expect(liftSentence(en, refusal)).toBe(`The engine says: ${refusal.reason}`);
    expect(liftSentence(de, refusal)).toBe(`Meldung der Engine: ${refusal.reason}`);
  });

  it('leads a gate of an older shell, which carries no code at all', () => {
    const older = { reason: 'the engine decides' };

    expect(liftWords(en, older)).toBeNull();
    expect(liftSentence(de, older)).toBe('Meldung der Engine: the engine decides');
  });

  it('reads the code the scenario document answers, through the schema the window reads', async () => {
    // The same document the shell's answer is: `api/scenarios/ready.json`, parsed by
    // `ProfilePreviewSchema` (the contract test `desktop::fixture_contract_tests` pins its keys).
    const scenario = await loadScenario('ready');
    const rules = (scenario.preview?.knobs ?? []).find((knob) => knob.name === 'placement.offload_rules');

    expect(rules?.gate.state).toBe('locked');
    if (rules?.gate.state !== 'locked') return;
    expect(rules.gate.code).toBe('order_not_representable');
    expect(rules.gate.field).toBe('tensor_overrides');
    expect(rules.gate.option ?? null).toBeNull();
    expect(liftWords(de, rules.gate)).toContain('Reihenfolge');
    expect(liftWords(en, rules.gate)).toBe(rules.gate.reason);
  });
});
