import { describe, expect, it } from 'vitest';

import { crashCauseOf } from '../crashCause';

// The dialog's one plain-language line comes from here: the lines the backend wrote, read for a
// cause this build knows. A cause is a phrase inside one line, read without regard to case: a
// phrase cut in two by a line break says nothing, and the words turned around say nothing. Where
// several lines speak, the first of them in the file's own order decides.

const MTP_LINES = [
  '0.002.293 I load_backend: loaded CPU, 0 plugins',
  '0.243.050 I ggml_fill_tensor: term 0 missing for layer 0',
  '0.243.050 E ggml_fill_tensor: model does not contain MTP layers (n_layer = 48)',
  '0.243.061 E load_backend: ggml_fill_tensor failed with status 1',
  '0.243.062 E load_backend: failed to load model',
  '0.243.062 I main: exiting',
];

describe('the cause of a crash is read from the lines the backend wrote', () => {
  it('names the look-ahead (MTP) case, the Bonsai case of the fixtures', () => {
    expect(crashCauseOf(MTP_LINES)).toBe('mtp');
  });

  it('names out of memory, and a cudaMalloc that failed', () => {
    expect(crashCauseOf(['0.913.101 E cudaMalloc failed: out of memory', '0.913.102 I main: exiting'])).toBe('oom');
    expect(crashCauseOf(['0.913.101 E alloc: out of memory: tried to allocate 6442450944 bytes'])).toBe('oom');
    expect(crashCauseOf(['0.913.101 E ggml_backend_cuda_buffer_type_alloc_buffer: cudaMalloc failed'])).toBe('oom');
  });

  it('names out of memory for a Basalt start whose memory does not fit the card', () => {
    expect(crashCauseOf(['[server] error: m did not load: --max-context 32768 needs 4301 MiB, 1057 MiB available; lower --max-context'])).toBe(
      'oom',
    );
  });

  it('names an architecture this build cannot read, and an unknown type', () => {
    expect(crashCauseOf(['0.114.945 E unknown model architecture'])).toBe('architecture');
    expect(crashCauseOf(['0.114.945 E load_model: unknown model architecture: qwen3-moe'])).toBe('architecture');
    expect(crashCauseOf(['0.114.945 E get_hparams_from_file: unknown type for tensor output.weight'])).toBe('architecture');
  });

  it('reads the words without regard to case', () => {
    expect(crashCauseOf(['0.243.050 E GGML_FILL_TENSOR: MODEL DOES NOT CONTAIN MTP LAYERS'])).toBe('mtp');
    expect(crashCauseOf(['0.913.101 e OUT OF MEMORY'])).toBe('oom');
    expect(crashCauseOf(['0.913.101 e CUDAMALLOC FAILED'])).toBe('oom');
    expect(crashCauseOf(['0.114.945 E Unknown Model Architecture'])).toBe('architecture');
    expect(crashCauseOf(['0.114.945 E UNKNOWN TYPE'])).toBe('architecture');
  });

  it('says nothing for a line it knows no cause in', () => {
    expect(crashCauseOf([])).toBeNull();
    expect(crashCauseOf(['0.243.062 I main: exiting'])).toBeNull();
    expect(crashCauseOf(['0.002.293 I load_backend: loaded CPU, 0 plugins', '0.243.061 E load_backend: failed to load model'])).toBeNull();
    expect(crashCauseOf(['0.114.945 W model has no chat template', '0.115.001 I server: listening'])).toBeNull();
  });

  it('does not match a phrase cut across two lines, nor the words turned around', () => {
    // The same words, split by a line break: no single line says the phrase, so nothing is claimed.
    expect(crashCauseOf(['0.243.050 E ggml_fill_tensor: model does not contain', 'MTP layers (n_layer = 48)'])).toBeNull();
    expect(crashCauseOf(['0.243.050 E ggml_fill_tensor: model does not contain', 'layers (n_layer = 48)'])).toBeNull();
    expect(crashCauseOf(['0.243.050 E ggml_fill_tensor: model does not contain', 'of memory'])).toBeNull();
    expect(crashCauseOf(['0.114.945 E load_model: unknown', 'model architecture: qwen3-moe'])).toBeNull();
    // The words of a phrase, turned around, are not the phrase.
    expect(crashCauseOf(['0.243.050 E MTP layers does not contain'])).toBeNull();
    expect(crashCauseOf(['0.913.101 E memory out of'])).toBeNull();
    expect(crashCauseOf(['0.114.945 E architecture model unknown'])).toBeNull();
  });

  it('lets the first line that speaks decide, in the file’s own order', () => {
    expect(crashCauseOf(['0.913.101 E cudaMalloc failed: out of memory', ...MTP_LINES])).toBe('oom');
    expect(crashCauseOf([...MTP_LINES, '0.913.101 E cudaMalloc failed: out of memory'])).toBe('mtp');
    expect(crashCauseOf(['0.114.945 E unknown model architecture', '0.913.101 E out of memory'])).toBe('architecture');
  });
});
