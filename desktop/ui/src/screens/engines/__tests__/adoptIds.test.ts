import { describe, expect, it } from 'vitest';

import { runtimeIdOf, slugFolderOf, slugOf } from '../AdoptDialog';

// The id an adoption gets: one that no other runtime holds, so that a second adoption never replaces the
// first (the service refuses it as well, `ProductError::RuntimeIdTaken`).

const none: ReadonlyMap<string, string> = new Map();

describe('the id of an adoption', () => {
  it('is the engine and its version', () => {
    expect(runtimeIdOf('llama-cpp', 'b7001', 'llama', '/opt/a/llama-server', none)).toBe('llama-cpp-b7001');
  });

  it('is the engine and the folder when no version was found, and `unknown` when the folder says nothing', () => {
    expect(runtimeIdOf('ninfer', '', 'gsq-build', '/opt/a/ninfer-serve', none)).toBe('ninfer-gsq-build');
    expect(runtimeIdOf('ninfer', '', 'ninfer-gsq', '/opt/a/ninfer-serve', none)).toBe('ninfer-gsq');
    expect(runtimeIdOf('ninfer', '', '', '/opt/a/ninfer-serve', none)).toBe('ninfer-unknown');
  });

  it('never takes an id another program holds', () => {
    const taken = new Map([
      ['ninfer-unknown', '/opt/first/ninfer-serve'],
      ['ninfer-unknown-2', '/opt/second/ninfer-serve'],
    ]);
    expect(runtimeIdOf('ninfer', '', '', '/opt/third/ninfer-serve', taken)).toBe('ninfer-unknown-3');
    // A block of the catalog is taken too, whatever it is called.
    expect(runtimeIdOf('ninfer', '', 'ninfer-gsq', '/opt/x/ninfer-serve', new Map([['ninfer-gsq', '/opt/owner/ninfer-serve']]))).toBe('ninfer-gsq-2');
  });

  it('keeps an id held for the very same program: that is the same adoption again', () => {
    const taken = new Map([['ninfer-unknown', '/opt/first/ninfer-serve']]);
    expect(runtimeIdOf('ninfer', '', '', '/opt/first/ninfer-serve', taken)).toBe('ninfer-unknown');
  });

  it('puts the folder after the version when two folders hold one version', () => {
    const taken = new Map([['strata-0.1.44', '/opt/one/.venv/bin/python']]);
    expect(runtimeIdOf('strata', '0.1.44', 'second', '/opt/two/.venv/bin/python', taken)).toBe('strata-0.1.44-second');
  });

  it('reads the slug from the folder, in the characters an id may have', () => {
    expect(slugOf('/opt/engines/ninfer-gsq', 'ninfer')).toBe('ninfer-gsq');
    expect(slugOf('C:\\engines\\My Build (new)\\', 'ninfer')).toBe('My-Build-new');
    expect(slugOf('/opt/engines/strata', 'strata')).toBe('');
    expect(slugOf(null, 'strata')).toBe('');
  });

  it('slugs the folder that says something: a dotted environment folder gives way to its parent', () => {
    const id = (program: string, runtimeDir: string | null, folder: string | null = null): string =>
      runtimeIdOf('vllm', '', slugOf(slugFolderOf(folder, program, runtimeDir), 'vllm'), program, none);
    // A picked `box/.venv/bin/vllm` (the library registers the environment `box/.venv`) is `vllm-box`, not `vllm-venv`.
    expect(slugFolderOf(null, '/opt/engines/box/.venv/bin/vllm', '/opt/engines/box/.venv')).toBe('/opt/engines/box');
    expect(id('/opt/engines/box/.venv/bin/vllm', '/opt/engines/box/.venv')).toBe('vllm-box');
    // A bare or conda environment is named by its own folder, not by one above it.
    expect(id('/opt/ft-env/bin/python', '/opt/ft-env')).toBe('vllm-ft-env');
    expect(id('/opt/conda/envs/ft/bin/python', '/opt/conda/envs/ft')).toBe('vllm-ft');
    // A checkout (Strata) is its own folder.
    expect(id('/opt/engines/strata-x/.venv/bin/python', '/opt/engines/strata-x')).toBe('vllm-strata-x');
    // A picked folder wins over the derived one, and a dotted one gives way to its parent as well.
    expect(slugFolderOf('/opt/picked', '/opt/engines/box/.venv/bin/vllm', '/opt/engines/box/.venv')).toBe('/opt/picked');
    expect(slugFolderOf('/opt/picked/.venv/', '/opt/picked/.venv/bin/vllm', null)).toBe('/opt/picked');
    // A native program slugs the folder it is in; a typed path with no folder slugs nothing.
    expect(slugFolderOf(null, '/usr/local/bin/llama-server', '/usr/local/bin')).toBe('/usr/local/bin');
    expect(slugFolderOf(null, 'llama-server', null)).toBeNull();
  });
});
