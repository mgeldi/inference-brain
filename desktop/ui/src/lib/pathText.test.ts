import { describe, expect, it } from 'vitest';

import { middleTruncate, shownPath } from './pathText';

describe('a path as the window shows it (WIN-257)', () => {
  it('is in its system’s form, with the home folder abbreviated', () => {
    // The Engines page read `C:\Users\<name>\…\vllm\0.29.0\python/python.exe`.
    expect(shownPath('C:\\Users\\someone\\AppData\\Local\\InferenceBrain\\runtimes\\vllm\\0.29.0\\python/python.exe')).toBe(
      '%USERPROFILE%\\AppData\\Local\\InferenceBrain\\runtimes\\vllm\\0.29.0\\python\\python.exe',
    );
    expect(shownPath('C:\\ProgramData\\IB-1\\control.sock')).toBe('C:\\ProgramData\\IB-1\\control.sock');
    expect(shownPath('/home/someone/.local/share/inference-brain/runtimes/llama-server')).toBe('~/.local/share/inference-brain/runtimes/llama-server');
    expect(shownPath('/opt/engines/llama-server')).toBe('/opt/engines/llama-server');
  });

  it('cuts a long path in the middle', () => {
    expect(middleTruncate('a'.repeat(50), 5)).toBe(`aaaaa…aaaaa`);
  });
});
