import { beforeEach, describe, expect, it, vi } from 'vitest';

import { RecipeFitSchema, RecipeSchema } from '../recipes';
import { FoundInstallSchema } from '../setup';
import setupWire from '../wire/setup.json';

// T-09Q: the real window answers the wizard's scan and the tuning recipes with three commands of the
// shell. `wire/setup.json` is what the Rust types write for them (src/desktop/setup_wire_tests.rs
// compares it with the types and regenerates it), and these tests read it with the schemas the
// Tauri API uses. A reader that fills in a default would hide a key the Rust side renamed, so each
// test requires that what was read is what was written: a key the schema drops, or a word it
// turns into a default, fails here.

interface Fit {
  readonly id: string;
  readonly card_mib: number | null;
  readonly fit: unknown;
}

interface Wire {
  readonly installs: readonly unknown[];
  readonly recipes: readonly { readonly id: string }[];
  readonly fits: readonly Fit[];
}

function wire(): Wire {
  return setupWire;
}

describe('what the shell writes for the setup reads', () => {
  it('every finding of the scan reads back as written, with its kind and its engine hint', () => {
    const written = wire().installs;
    expect(written.length).toBeGreaterThanOrEqual(4);
    for (const found of written) expect(FoundInstallSchema.parse(found)).toEqual(found);
    const kinds = written.map((found) => (found as { kind: string }).kind);
    expect(new Set(kinds).size).toBe(4);
    expect(kinds).not.toContain('unknown');
  });

  it('every recipe reads back as written, with its size, its German summary and its machine as numbers', () => {
    const written = wire().recipes;
    expect(written.length).toBeGreaterThanOrEqual(3);
    for (const recipe of written) expect(RecipeSchema.parse(recipe)).toEqual(recipe);
    const shipped = RecipeSchema.parse(written[0]);
    expect(shipped.size_bytes).toBeGreaterThan(0);
    expect(shipped.summary_de).not.toBe('');
    expect(shipped.provenance).toMatchObject({ gpu_count: 1, vram_mib: 32768, ram_mib: 65536 });
    // The recipe that states none of it is unknown, not estimated.
    const bare = RecipeSchema.parse(written[written.length - 1]);
    expect(bare.size_bytes).toBeNull();
    expect(bare.summary_de).toBe('');
    expect(bare.provenance.gpu_count).toBeNull();
    expect(bare.provenance.ram_mib).toBeNull();
  });

  it('every fit reads back as written: lowered on a smaller card, as measured on a larger one, not fitted on none', () => {
    const written = wire().fits;
    for (const entry of written) expect(RecipeFitSchema.parse(entry.fit)).toEqual(entry.fit);
    const fitted = (entry: Fit): boolean => RecipeFitSchema.parse(entry.fit).fitted;
    expect(written.some((entry) => RecipeFitSchema.parse(entry.fit).lowered.length > 0)).toBe(true);
    // A machine that states no card is not fitted, and neither is a recipe that states no measured card.
    expect(written.filter((entry) => entry.card_mib === null).some(fitted)).toBe(false);
    expect(written.filter((entry) => entry.id === 'bare-example').some(fitted)).toBe(false);
    expect(written.filter((entry) => entry.card_mib !== null && entry.id !== 'bare-example').every(fitted)).toBe(true);
  });
});

// The Tauri API over a shell that answers the file above.
const asked: { command: string; args: unknown }[] = [];
vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (command: string, args?: unknown) => {
    asked.push({ command, args });
    const all = wire();
    if (command === 'scan_installs') return Promise.resolve(all.installs);
    if (command === 'recipes_list') return Promise.resolve(all.recipes);
    if (command === 'recipes_fit') {
      const id = (args as { id?: string } | undefined)?.id;
      const found = all.fits.find((entry) => entry.id === id && entry.card_mib === 16384);
      return found === undefined
        ? Promise.reject(Object.assign(new Error(`this machine has no tuning recipe \`${String(id)}\``), { kind: 'daemon' }))
        : Promise.resolve(found.fit);
    }
    return Promise.resolve(null);
  },
}));

beforeEach(() => {
  asked.length = 0;
});

async function shell() {
  const { createTauriApi } = await import('../tauriApi');
  return createTauriApi();
}

describe('the Tauri API answers the reads the fixture answers', () => {
  it('has the two slices the wizard and the Models suggestions look for', async () => {
    const api = await shell();
    expect(api.setup).toBeDefined();
    expect(api.recipes).toBeDefined();
  });

  it('scans with one command and reads the findings', async () => {
    const api = await shell();
    const found = await api.setup?.scan();
    expect(found).toEqual(wire().installs);
    expect(asked).toEqual([{ command: 'scan_installs', args: undefined }]);
  });

  it('lists the recipes with one command and fits one by its id', async () => {
    const api = await shell();
    const listed = await api.recipes?.list();
    expect(listed?.map((recipe) => recipe.id)).toEqual(wire().recipes.map((recipe) => recipe.id));
    const id = wire().recipes[0]?.id ?? '';
    const fit = await api.recipes?.fit(id);
    expect(fit?.lowered.length).toBeGreaterThan(0);
    expect(asked.map((call) => call.command)).toEqual(['recipes_list', 'recipes_fit']);
    expect(asked[1]?.args).toEqual({ id });
  });

  it('says the shell’s own words when the machine has no such recipe', async () => {
    const api = await shell();
    await expect(api.recipes?.fit('nobody')).rejects.toMatchObject({ message: 'this machine has no tuning recipe `nobody`' });
  });
});
