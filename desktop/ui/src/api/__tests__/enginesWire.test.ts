import { beforeEach, describe, expect, it, vi } from 'vitest';

import { BUILD_VERIFICATIONS, EngineFactsSchema } from '../engines';
import { PINNED } from '../fixtureEngines';
import enginesWire from '../wire/engines.json';

// The real window answers the Engines screen with three commands of the shell. `wire/engines.json`
// is what the Rust types write for `engine_facts` (src/product/engine_facts/wire_tests.rs compares it
// with the types and regenerates it), and these tests read it with the schema the Tauri API uses. The
// reader is tolerant and fills defaults, which would hide a key the Rust side renamed, so each test
// requires that everything that was written was read: a key the schema drops, or a word it turns into
// `unknown`, fails here.

const CASES = Object.keys(enginesWire) as (keyof typeof enginesWire)[];

function written(name: keyof typeof enginesWire) {
  return enginesWire[name];
}

describe('what the shell writes for the engine facts', () => {
  it('every document reads back with all that was written, and no word turns into "unknown"', () => {
    for (const name of CASES) {
      const document = written(name);
      const read = EngineFactsSchema.parse(document);
      expect(read, name).toMatchObject(document);
      for (const build of read.builds) expect(build.verification, `${name}/${build.runtime_id}`).not.toBe('unknown');
      expect(new Set(read.builds.map((build) => build.verification))).toSatisfy((words: Set<string>) =>
        [...words].every((word) => (BUILD_VERIFICATIONS as readonly string[]).includes(word)),
      );
    }
  });

  it('says how far each build is known and when a program is gone', () => {
    const read = EngineFactsSchema.parse(written('linux_offers_on'));
    const build = (id: string) => {
      const found = read.builds.find((candidate) => candidate.runtime_id === id);
      if (found === undefined) throw new Error(`no build ${id}`);
      return found;
    };
    expect(build('llama-cpp').verification).toBe('tested');
    expect(build('llama-cpp').pinned_version).toBe('b13465');
    expect(build('llama-cpp-old').verification).toBe('untested');
    expect(build('llama-cpp-adopted').verification).toBe('unverified');
    expect(build('llama-cpp').health).toEqual({ state: 'ok', code: '', subject: '', detail: '' });
    expect(build('llama-cpp-lost').health).toMatchObject({ state: 'broken', code: 'program_missing' });
    expect(build('llama-cpp-lost').health).toMatchObject({ subject: expect.stringContaining('llama-server') as unknown });
    // A fact the product does not read is absent, and the screen draws it as absent.
    expect(build('llama-cpp').runs_on).toEqual([]);
    expect(build('llama-cpp').installed_ms).toBeNull();
    expect(build('llama-cpp').variant).toBeNull();
  });

  it('lists an offer only while the switch is on, and says whether the product has anything to offer from', () => {
    const on = EngineFactsSchema.parse(written('linux_offers_on'));
    const off = EngineFactsSchema.parse(written('linux_offers_off'));
    const none = EngineFactsSchema.parse(written('linux_no_feed'));
    expect(on).toMatchObject({ offers_enabled: true, offers_available: true });
    expect(on.builds.find((build) => build.runtime_id === 'llama-cpp')?.newer).toMatchObject({ version: 'b11600', plan: { id: 'llama-cpp', version: 'b11600' } });
    expect(off.builds.every((build) => build.newer === null)).toBe(true);
    expect(off).toMatchObject({ offers_enabled: false, offers_available: true });
    expect(none).toMatchObject({ offers_enabled: true, offers_available: false });
    expect(none.builds.every((build) => build.newer === null)).toBe(true);
  });

  it('has the guided route for vLLM on Windows only, with the steps it could see', () => {
    const route = (name: keyof typeof enginesWire) =>
      EngineFactsSchema.parse(written(name)).backends.find((backend) => backend.backend === 'vllm');
    expect(route('linux_offers_on')?.guided).toBeNull();
    const ready = route('windows_ready');
    expect(ready?.runs_on).toEqual(['CUDA 13.2']);
    // The native install has its own pin; the WSL2 route installs the Linux build and names its version.
    expect(ready?.pinned_version).toBe('0.34.0');
    expect(ready?.guided?.command).toBe('pip install vllm==0.35.0');
    expect(ready?.guided?.version).toBe('0.35.0');
    expect(ready?.guided?.steps.map((step) => [step.id, step.done])).toEqual([
      ['wsl', true],
      ['gpu', true],
      ['install', false],
      ['check', false],
    ]);
    expect(ready?.guided?.steps[0]?.found).toBe('WSL 2 with Ubuntu-24.04');
    expect(route('windows_nothing')?.guided?.steps.map((step) => step.done)).toEqual([false, false, false, false]);
    expect(route('windows_wsl_failed')?.guided?.steps.map((step) => step.done)).toEqual([false, false, false, false]);
  });

  it('states the pin of each engine the recipes know and none for the others', () => {
    const pins = (name: keyof typeof enginesWire) =>
      Object.fromEntries(EngineFactsSchema.parse(written(name)).backends.map((backend) => [backend.backend, backend.pinned_version]));
    expect(pins('linux_offers_on')).toEqual({
      'llama-cpp': 'b13465',
      vllm: '0.35.0',
      ninfer: '06013e6',
      freetoken: '0.2.5',
      strata: '0.1.84',
      polystrata: '0.2.20-poly.16',
      edge0: '0.3.2',
      basalt: '0.10.0',
    });
    expect(pins('windows_ready').freetoken).toBe('0.2.5+g8a920adc1');
    expect(pins('windows_ready').strata).toBe('0.1.84');
  });

  // M6 of the ob1a review: the fixture world once showed a pin the product does not have (b6871, 0.11.2),
  // because it was written by hand. The window now reads the pin from the facts, and the fixture's pin of
  // the two builds a recipe installs is required to be the one the recipes pin; a new release changes the
  // Rust side and the wire here, and the test names the fixture to change with it.
  it('pins in the fixture world are the pins of the recipes, for the builds the recipes install', () => {
    const pins = Object.fromEntries(
      EngineFactsSchema.parse(written('linux_offers_on')).backends.map((backend) => [backend.backend, backend.pinned_version]),
    );
    expect(pins['llama-cpp'], 'fixture llama-cpp pin drifted from the recipe').toBe(PINNED['llama-cpp']);
    expect(pins.vllm, 'fixture vllm pin drifted from the recipe').toBe(PINNED.vllm);
  });
});

// The Tauri API over a shell that answers the file above.
const asked: { command: string; args: unknown }[] = [];
vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (command: string, args?: unknown) => {
    asked.push({ command, args });
    if (command === 'engine_facts' || command === 'engine_release_check') return Promise.resolve(enginesWire.linux_offers_on);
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

describe('the Tauri API answers the engine reads', () => {
  it('reads the facts with one command', async () => {
    const api = await shell();
    const facts = await api.engines?.facts();
    expect(facts?.builds.map((build) => build.runtime_id)).toEqual(enginesWire.linux_offers_on.builds.map((build) => build.runtime_id));
    expect(asked).toEqual([{ command: 'engine_facts', args: undefined }]);
  });

  it('asks for a check of the release feeds with one command and reads the facts it answers with', async () => {
    const api = await shell();
    const facts = await api.engines?.checkNow();
    expect(facts?.builds.map((build) => build.runtime_id)).toEqual(enginesWire.linux_offers_on.builds.map((build) => build.runtime_id));
    expect(facts?.feed).toEqual(enginesWire.linux_offers_on.feed);
    expect(asked).toEqual([{ command: 'engine_release_check', args: undefined }]);
  });

  it('turns the offers on and off with the flag as the command takes it', async () => {
    const api = await shell();
    await api.engines?.setOffers(true);
    await api.engines?.setOffers(false);
    expect(asked).toEqual([
      { command: 'engine_offers_set', args: { enabled: true } },
      { command: 'engine_offers_set', args: { enabled: false } },
    ]);
  });
});
