import { describe, expect, it } from 'vitest';

import type { FormatSupport } from '../addModel';
import { createI18n } from '../../../i18n';
import { folderGgufOf, nameOfPath, pickKindFor } from '../addModel';

// A folder that holds a GGUF is offered as that file with a GGUF engine, and an archived
// card of a folder engine is given back a folder, never a file.

const SUPPORT = [
  { backend: 'llama-cpp', model_formats: ['gguf'] },
  { backend: 'freetoken', model_formats: ['ftw_directory', 'hf_directory', 'gguf'] },
  { backend: 'vllm', model_formats: ['hf_directory'] },
  { backend: 'strata', model_formats: ['gguf_pack'] },
] as unknown as readonly FormatSupport[];

describe('a folder that holds a GGUF', () => {
  it('names the file the service found, and nothing for any other refusal', () => {
    expect(folderGgufOf({ error_code: 'model_folder_holds_gguf', file: 'D:\\ib-own\\folder\\qwen.gguf' })).toBe('D:\\ib-own\\folder\\qwen.gguf');
    expect(folderGgufOf({ error_code: 'model_file_taken', model: 'qwen' })).toBeNull();
    expect(nameOfPath('D:\\ib-own\\folder\\qwen.gguf')).toBe('qwen.gguf');
    expect(createI18n('de').t('models.addSheet.folderGguf', { file: 'qwen.gguf' })).toContain('„qwen.gguf“');
  });

  it('gives an archived card of a folder engine a folder to choose, and every other one a file', () => {
    expect(pickKindFor(SUPPORT, 'freetoken', 'models/foo.ftw')).toBe('folder');
    expect(pickKindFor(SUPPORT, 'freetoken', 'models/foo')).toBe('folder');
    expect(pickKindFor(SUPPORT, 'freetoken', 'models/foo.gguf')).toBe('file');
    expect(pickKindFor(SUPPORT, 'vllm')).toBe('folder');
    expect(pickKindFor(SUPPORT, 'llama-cpp')).toBe('file');
    expect(pickKindFor(SUPPORT, 'strata')).toBe('file');
    expect(pickKindFor(SUPPORT, 'unknown-engine')).toBe('file');
  });
});
