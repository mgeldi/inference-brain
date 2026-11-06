import { beforeEach, describe, expect, it, vi } from 'vitest';

import { LocatedRuntimeSchema } from '../locate';
import locateWire from '../wire/locate.json';

// The real window answers the adopt dialog's look in a folder with one command of the shell.
// `wire/locate.json` is what the Rust types write for it (src/product/locate_runtime_wire_tests.rs
// compares it with the types and regenerates it), and these tests read it with the schema the Tauri
// API uses. A reader that fills in a default would hide a key the Rust side renamed, so each test
// requires that what was read is what was written.

interface Wire {
  readonly answers: readonly { readonly path: string }[];
}

function wire(): Wire {
  return locateWire;
}

describe('what the shell writes for the look in a folder', () => {
  it('every answer reads back as written, with its candidates, its versions and the words it expected', () => {
    const written = wire().answers;
    expect(written.length).toBeGreaterThanOrEqual(4);
    for (const answer of written) expect(LocatedRuntimeSchema.parse(answer)).toEqual(answer);
  });

  it('keeps the cases the dialog tells apart: a version read, a version not read, none found, more than shown, a file', () => {
    const answers = wire().answers.map((answer) => LocatedRuntimeSchema.parse(answer));
    const candidates = answers.flatMap((answer) => answer.candidates);
    expect(candidates.some((one) => one.version !== null)).toBe(true);
    expect(candidates.some((one) => one.version === null)).toBe(true);
    expect(answers.some((answer) => answer.picked === 'folder' && answer.candidates.length === 0)).toBe(true);
    expect(answers.some((answer) => answer.more)).toBe(true);
    expect(answers.some((answer) => answer.picked === 'file')).toBe(true);
    expect(answers.every((answer) => answer.picked !== 'unknown' && answer.expected.length > 0)).toBe(true);
    expect(answers.some((answer) => answer.cut)).toBe(true);
    expect(answers.some((answer) => answer.blocked)).toBe(true);
    expect(answers.some((answer) => answer.version_held === 'model')).toBe(true);
    expect(answers.some((answer) => answer.version_held === 'waiting')).toBe(true);
    expect(answers.some((answer) => answer.blocked && answer.outside_environment)).toBe(true);
    expect(answers.some((answer) => answer.expects === 'environment')).toBe(true);
    expect(answers.some((answer) => answer.expects === 'program')).toBe(true);
  });

  it('reads a word it does not know as unknown, and a missing key as its default', () => {
    expect(LocatedRuntimeSchema.parse({ path: '/x', picked: 'archive', expects: 'bundle' })).toEqual({
      path: '/x',
      picked: 'unknown',
      expects: 'program',
      expected: [],
      candidates: [],
      more: false,
      cut: false,
      blocked: false,
      outside_environment: false,
      version_held: null,
    });
  });
});

// The Tauri API over a shell that answers the file above.
const asked: { command: string; args: unknown }[] = [];
vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (command: string, args?: unknown) => {
    asked.push({ command, args });
    if (command === 'locate_runtime') {
      const path = (args as { path?: string } | undefined)?.path;
      const found = wire().answers.find((answer) => answer.path === path);
      return found === undefined
        ? Promise.reject(Object.assign(new Error(`cannot look at ${String(path)}`), { kind: 'daemon' }))
        : Promise.resolve(found);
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

describe('the Tauri API answers the look the fixture answers', () => {
  it('has the slice the adopt dialog looks for', async () => {
    expect((await shell()).locate).toBeDefined();
  });

  it('asks with the engine and the path and reads the answer', async () => {
    const api = await shell();
    const path = wire().answers[0]?.path ?? '';
    const located = await api.locate?.runtime('llama-cpp', path);
    expect(located).toEqual(wire().answers[0]);
    expect(asked).toEqual([{ command: 'locate_runtime', args: { backend: 'llama-cpp', path } }]);
  });

  it('says the words of the shell when the folder cannot be looked at', async () => {
    const api = await shell();
    await expect(api.locate?.runtime('llama-cpp', '/nowhere')).rejects.toMatchObject({ message: 'cannot look at /nowhere' });
  });
});
