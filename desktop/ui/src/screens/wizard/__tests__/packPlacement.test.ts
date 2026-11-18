import { describe, expect, it } from 'vitest';

import type { Placement } from '../../../api/pairs';
import { NBSP, createI18n } from '../../../i18n';
import { barOf, requestOf, shownKind } from '../pairs';
import { runsOnWords } from '../pairWords';

// A pack of an engine's own format is placed by the floor it states and the library calls it `card`
// (its row carries no placement field). What it pins in system memory is told beside the card when
// it is a large share, in the words and the bar of a model whose experts stand in system memory;
// the 2.4 GiB of the first pack is the engine's own overhead and stays "on the card". The figures
// are the floors of the two shipped packs (`pairs/candidates.toml`) on the 5090 they were measured on.

const en = createI18n('en');
const de = createI18n('de');
const MACHINE = { judged_on: { kind: 'card' as const }, card_mib: 32607, cards: 1, ram_mib: 93184, free_disk_bytes: null };

const pack = (card: number, ram: number): Placement => ({ kind: 'card', context: 32768, lowered_from: null, card_mib: card, ram_mib: ram, gpu_layers: null });
const SMALL = pack(16384, 2458);
const LARGE = pack(28160, 41268);

describe('a pack placed by its floor', () => {
  it('says "graphics card" for the pack that pins 2.4 GiB, as before', () => {
    expect(shownKind(SMALL)).toBe('card');
    expect(runsOnWords(en, SMALL, MACHINE)).toBe(`Graphics card · 16${NBSP}GB of 31.8${NBSP}GB`);
    expect(runsOnWords(de, SMALL, MACHINE)).toBe(`Grafikkarte · 16${NBSP}GB von 31,8${NBSP}GB`);
    expect(barOf(SMALL, MACHINE)).toEqual({ gpuGb: 16, ramGb: 0, scaleGb: 32607 / 1024, markGb: 32607 / 1024 });
  });

  it('says card and system memory for the pack that pins 40.3 GiB, in both languages', () => {
    expect(shownKind(LARGE)).toBe('experts_in_memory');
    expect(runsOnWords(en, LARGE, MACHINE)).toBe(`27.5${NBSP}GB graphics card · 40.3${NBSP}GB system memory`);
    expect(runsOnWords(de, LARGE, MACHINE)).toBe(`27,5${NBSP}GB Grafikkarte · 40,3${NBSP}GB Arbeitsspeicher`);
    expect(barOf(LARGE, MACHINE)).toEqual({ gpuGb: 27.5, ramGb: 41268 / 1024, scaleGb: (32607 + 93184) / 1024, markGb: 32607 / 1024 });
  });

  it('turns at 4 GiB beside the card, and a model of the library with none beside it stays on the card', () => {
    expect(shownKind(pack(16384, 4095))).toBe('card');
    expect(shownKind(pack(16384, 4096))).toBe('experts_in_memory');
    expect(shownKind({ ...SMALL, ram_mib: null })).toBe('card');
    expect(shownKind({ ...LARGE, kind: 'processor' })).toBe('processor');
  });

  it('is still set up as a card placement: the one button asks the library for what the library said', () => {
    const pair = { id: 'qwen38-flash-next-basalt', placement: LARGE } as Parameters<typeof requestOf>[0];
    expect(requestOf(pair)).toEqual({ id: 'qwen38-flash-next-basalt', context: 32768, placement: 'card' });
  });
});
