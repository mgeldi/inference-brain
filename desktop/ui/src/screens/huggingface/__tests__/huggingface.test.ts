import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { DownloadResultSchema, SearchHitsSchema, type RepoHit } from '../../../api/huggingface';
import { loadScenario } from '../../../api/fixtureData';
import { CORRUPT_REPO, GATED_REPO, HubFixture, NO_LICENCE_REPO, searchHits, type HubHost } from '../../../api/fixtureHuggingFace';
import { createI18n } from '../../../i18n';
import {
  addDraft,
  blockOf,
  strataInklingFile,
  cardOfFile,
  endingOf,
  fileBlock,
  fileHere,
  fileOf,
  gpuGbOf,
  isOnThisPc,
  jobWords,
  labelParts,
  leaf,
  modelFiles,
  percentOf,
  registerDraft,
  readersOf,
  runtimeOf,
  repoFit,
  repoOf,
  runningDownload,
  setAside,
  stageOf,
  startFile,
} from '../model';
import { fitBarLabel, fitVerdict, nameOf, ownerOf, popularity, quantSize, shortDigest } from '../words';

// The Hugging Face panel as data: how a search answer reads, which quant is chosen for this PC and
// why, what stops a download before it starts, how a download job is told in stages and endings,
// and the draft a verified file becomes. The panel's pictures are the Playwright spec's.

const GIB = 1024 ** 3;

/** The value, or the failure of a test whose fixture lacks it: no assertion that a type cannot back. */
function must<T>(value: T | null | undefined, what = 'a value the case needs'): T {
  if (value === null || value === undefined) throw new Error(`missing: ${what}`);
  return value;
}

async function machine() {
  const scenario = await loadScenario('ready');
  return scenario.product;
}

async function hits(query = 'a') {
  return searchHits(await machine(), query);
}

async function repo(id: string): Promise<RepoHit> {
  const found = repoOf(await hits(''), id);
  if (found === null) throw new Error(`the fixture hub has no ${id}`);
  return found;
}

function job(change: Partial<JobSnapshot>): JobSnapshot {
  return {
    id: 'job-1',
    label: 'Download model.gguf of acme-labs/Model-GGUF',
    stage: 'downloading',
    status: 'running',
    progress: null,
    downloaded_bytes: 0,
    total_bytes: null,
    message: '',
    log_path: '',
    error: null,
    result: null,
    setup: null,
    ...change,
  };
}

describe('a Basalt pack opened directly from the Hub', () => {
  it('requires the DFlash 2 reader for both download and registration retry', async () => {
    const template = must((await machine()).runtimes[0]);
    const old = { ...template, id: 'older', backend: 'basalt', version: '0.5.6' };
    const compatible = { ...old, id: 'current', version: '0.6.0' };
    const input = {
      repo: 'ykarout/Inkling-2-Mini-Uncensored-Basalt',
      file: 'Inkling-2-Mini-Uncensored-NVFP4-MX8-DFlash2.basalt',
      support: [{ backend: 'basalt', model_formats: ['basalt_pack'] }],
      taken: new Set<string>(),
      runtimes: [old],
    };
    expect(addDraft(input)).toBeNull();
    expect(registerDraft({ ...input, path: '/models/local-copy.basalt' })).toBeNull();
    expect(addDraft({ ...input, runtimes: [old, compatible] })?.runtime_id).toBe('current');
    expect(addDraft({ ...input, repo: input.repo.toLowerCase(), runtimes: [compatible] })?.fields).toMatchObject({ kv: 'int8' });
    expect(addDraft({ ...input, repo: 'somebody/another-pack' })?.runtime_id).toBe('older');
    expect(addDraft({ ...input, file: 'another-pack.basalt' })?.runtime_id).toBe('older');
  });
});

describe('Strata native model selection', () => {
  it('knows the released Strata Mini files by checksum and offers every other Inkling file too', async () => {
    const base = await repo('acme-labs/Aster-35B-A3B-GGUF');
    const model = must(base.files[0]);
    const mini = { ...model, path: 'Inkling-2-Mini-GSQ-RCO-IQ3_S.gguf', bytes: 11425259648,
      sha256: '8a3515374c3cd9b65a1677b17e805bb1e32df8e98756e5f0d2fe1837d62aa4cb' };
    const small = { ...mini, path: 'Inkling-2-Small-Q4_K_M.gguf' };
    expect(strataInklingFile(mini)).toBe(true);
    expect(strataInklingFile({ ...mini, sha256: 'b'.repeat(64) })).toBe(false);
    expect(strataInklingFile(small)).toBe(false);
    expect(blockOf({ ...base, architecture: 'inkling2' }, small, true)).toBeNull();
  });
  it('routes native Inkling packs only to the installed Strata runtime', () => {
    const native = 'Inkling-2-Mini-SQv2-20.strata';
    const support = [{ backend: 'strata', model_formats: ['gguf_pack', 'strata_pack'] }, { backend: 'llama-cpp', model_formats: ['gguf'] }];
    const runtimes = [{ id: 'llama', backend: 'llama-cpp' }, { id: 'strata', backend: 'strata' }];
    expect(runtimeOf(native, { runtimes, support })).toBe('strata');
    expect(runtimeOf(native, { runtimes: runtimes.slice(0, 1), support })).toBe('');
  });
});

describe('a search answer reads the way the library writes it', () => {
  it('takes the documents of search.rs: snake_case roles, an optional fit, and a note for a repository that would not answer', () => {
    const parsed = SearchHitsSchema.parse({
      query: 'aster',
      repos: [
        {
          repo: 'acme-labs/Aster-35B-A3B-GGUF',
          downloads: 12,
          likes: 3,
          gated: false,
          licence: 'apache-2.0',
          files: [
            { path: 'a-Q4_K_M.gguf', quant: 'Q4_K_M', role: 'model', bytes: 100, sha256: 'a'.repeat(64) },
            { path: 'a-00001-of-00002.gguf', quant: null, role: 'shard', bytes: 50, sha256: null },
            { path: 'a-imatrix.gguf', quant: null, role: 'importance_matrix', bytes: 5, sha256: null },
            { path: 'a-odd.gguf', quant: null, role: 'something_new', bytes: 5, sha256: null },
          ],
          fit: { chosen: { path: 'a-Q4_K_M.gguf', quant: 'Q4_K_M', role: 'model', bytes: 100, sha256: 'a'.repeat(64) }, reason: 'Q4_K_M fits.' },
          note: null,
        },
        { repo: 'acme-labs/Gone-GGUF', downloads: 0, likes: 0, gated: true, licence: null, files: [], fit: null, note: 'the hub answered 404' },
      ],
      token_credential: 'huggingface-token',
      token_note: null,
    });
    expect(parsed.repos[0]?.files.map((file) => file.role)).toEqual(['model', 'shard', 'importance_matrix', 'unknown']);
    const first = must(parsed.repos[0], 'the first repository');
    expect(modelFiles(first)).toHaveLength(1);
    expect(setAside(first)).toBe(3);
    expect(parsed.repos[1]).toMatchObject({ licence: null, fit: null, note: 'the hub answered 404', files: [] });
  });

  it('reads the result of a finished download', () => {
    const result = DownloadResultSchema.parse({ repo: 'a/b', file: 'f.gguf', path: '~/models/a/b/f.gguf', bytes: 7, sha256: 'b'.repeat(64), licence: 'mit' });
    expect(result.path).toBe('~/models/a/b/f.gguf');
  });
});

describe('the_chosen_quant_states_why', () => {
  it('chooses the largest quant that fits the card with room kept free, and the library says so in words', async () => {
    const aster = await repo('acme-labs/Aster-35B-A3B-GGUF');
    // A 32 GB card keeps 2 GB free: 30 GB is usable. Q5_K_M (25.1 GB) fits, Q6_K (31.2 GB) does not.
    expect(aster.fit?.chosen?.quant).toBe('Q5_K_M');
    expect(startFile(aster, null)?.quant).toBe('Q5_K_M');
    expect(aster.fit?.reason).toContain('Q5_K_M');
    expect(aster.fit?.reason).toContain('is the largest of the 5 quantisations');
    expect(aster.fit?.reason).toContain('kept free for the key/value cache');
    expect(aster.fit?.reason).toContain('2 of them are larger');
  });

  it('chooses nothing when nothing fits, and the reason says what the smallest is and by how much it is over', async () => {
    const dune = await repo('acme-labs/Dune-Scout-17B-16E-Instruct-GGUF');
    expect(dune.fit?.chosen).toBeNull();
    expect(startFile(dune, null)).toBeNull();
    expect(dune.fit?.reason).toMatch(/^nothing of .* fits /);
    expect(dune.fit?.reason).toContain('the smallest is IQ2_S');
  });

  it('marks the versions already on this PC and does not start on one of them (WIN-255)', async () => {
    const aster = await repo('acme-labs/Aster-35B-A3B-GGUF');
    const chosen = startFile(aster, null);
    if (chosen === null) throw new Error('no chosen file');
    const cards = [{ artifact: `C:\\Users\\me\\models\\acme-labs\\Aster-35B-A3B-GGUF\\${chosen.path.toUpperCase()}`, model_ref: aster.repo }];
    expect(isOnThisPc(cards, aster.repo, chosen)).toBe(true);
    expect(isOnThisPc(cards, 'other/repo', chosen)).toBe(false);
    expect(startFile(aster, null, (file) => isOnThisPc(cards, aster.repo, file))).toBeNull();
    // The card a found file already is, by its path in either slash.
    const found = cardOfFile([{ key: 'aster', artifact: 'C:\\Models\\Aster.gguf' }], 'c:/models/aster.gguf');
    expect(found?.key).toBe('aster');
    expect(cardOfFile([{ key: 'aster', artifact: 'C:\\Models\\Aster.gguf' }], 'C:\\Models\\Other.gguf')).toBeNull();
  });

  it('starts on the file a suggestion names when the repository has it, however the path is written', async () => {
    const aster = await repo('acme-labs/Aster-35B-A3B-GGUF');
    expect(startFile(aster, 'aster-35b-a3b.gguf')?.quant).toBe('Q4_K_XL');
    expect(startFile(aster, 'ASTER-35B-A3B-Q8_0.GGUF')?.quant).toBe('Q8_0');
    expect(startFile(aster, 'not-there.gguf')?.quant).toBe('Q5_K_M');
    expect(fileOf(aster, 'mmproj-aster-F16.gguf')).toBeNull();
    expect(leaf('a/b/C.gguf')).toBe('c.gguf');
  });

  it('draws the choice against the card: on the GPU, with system memory, or nothing that fits', async () => {
    const aster = await repo('acme-labs/Aster-35B-A3B-GGUF');
    expect(repoFit(aster, 32)).toMatchObject({ kind: 'gpu', ramGb: 0, doesNotFit: false });
    expect(repoFit(aster, 32).gpuGb).toBeCloseTo(25.1, 1);
    expect(repoFit(aster, null)).toMatchObject({ kind: 'system', gpuGb: 0, doesNotFit: false });
    const dune = await repo('acme-labs/Dune-Scout-17B-16E-Instruct-GGUF');
    expect(repoFit(dune, 32)).toMatchObject({ kind: 'none', gpuGb: 32, doesNotFit: true });
    // With none chosen, the smallest quant past the card but within the card and the system memory
    // together is no "too big for this PC": a launch that keeps part of it there runs it.
    const smallest = Math.min(...dune.files.map((file) => file.bytes)) / 1024 ** 3;
    const spill = repoFit(dune, 32, smallest);
    expect(spill).toMatchObject({ kind: 'spill', gpuGb: 32, doesNotFit: false });
    expect(fitVerdict(spill, createI18n('de')).label).toBe('Datei größer als die Grafikkarte');
    expect(fitBarLabel(spill, createI18n('en'))).toContain('is larger than the graphics card');
    expect(repoFit(dune, 32, 1)).toMatchObject({ kind: 'none', doesNotFit: true });
    expect(repoFit({ ...aster, fit: null }, 32).kind).toBe('unknown');
    expect(repoFit({ ...aster, files: [] }, 32).kind).toBe('unread');
    // A voice or embedding model is not offered as one that fits.
    expect(repoFit({ ...aster, task: 'text-to-speech' }, 32)).toMatchObject({ kind: 'unsupported', file: null });
  });

  it('puts the verdict, the bar and the size into words in both languages', async () => {
    const aster = await repo('acme-labs/Aster-35B-A3B-GGUF');
    const fit = repoFit(aster, 32);
    const en = createI18n('en');
    const de = createI18n('de');
    // A file-size check against the card, worded as one: the placement is the Models screen's to say.
    expect(fitVerdict(fit, en)).toMatchObject({ tone: 'good', label: 'File fits the graphics card' });
    expect(fitVerdict(fit, en).detail).toContain('Only the file’s size against the memory of the graphics card.');
    expect(fitVerdict(fit, de).label).toBe('Datei passt auf die Grafikkarte');
    expect(fitVerdict(repoFit(aster, 20), en).label).toBe('File larger than the graphics card');
    expect(fitBarLabel(fit, en)).toBe('Q5_K_M (25.1 GB) is chosen for this PC');
    expect(fitBarLabel(fit, de)).toContain('25,1');
    expect(quantSize(must(fit.file, 'the chosen file'), en)).toBe('Q5_K_M · 25.1 GB');
    expect(popularity(aster, en)).toBe('1.2M downloads · 910 likes');
    expect(nameOf(aster)).toBe('Aster-35B-A3B-GGUF');
    expect(ownerOf(aster)).toBe('acme-labs');
    expect(shortDigest('0123456789abcdef0123')).toBe('0123456789ab');
  });

  it('reads the card from the dashboard first, then from the hardware probe', () => {
    expect(gpuGbOf(32768, 24576)).toBe(32);
    expect(gpuGbOf(null, 24576)).toBe(24);
    expect(gpuGbOf(undefined, undefined)).toBeNull();
  });
});

describe('the_licence_is_shown_before_download', () => {
  it('blocks a repository whose card records no licence, with the reason a window can say', async () => {
    const none = await repo(NO_LICENCE_REPO);
    expect(none.licence).toBeNull();
    expect(blockOf(none, none.files[0] ?? null, true)).toBe('noLicence');
    const aster = await repo('acme-labs/Aster-35B-A3B-GGUF');
    expect(aster.licence).toBe('apache-2.0');
    expect(blockOf(aster, aster.files[0] ?? null, true)).toBeNull();
  });

  it('blocks a file with no published checksum, and a PC with no engine to add the file to', async () => {
    const garnet = await repo(CORRUPT_REPO);
    const unchecked = garnet.files.find((file) => file.quant === 'Q8_0');
    expect(unchecked?.sha256).toBeNull();
    expect(fileBlock(must(unchecked, 'the unchecked file'))).toBe('noChecksum');
    expect(blockOf(garnet, unchecked ?? null, true)).toBe('noChecksum');
    const checked = garnet.files.find((file) => file.quant === 'Q4_K_M');
    expect(fileBlock(must(checked, 'the checked file'))).toBeNull();
    expect(blockOf(garnet, checked ?? null, false)).toBe('noEngine');
  });

  it('does not block a gated repository: whether a token that was given access is stored is the keyring’s to say', async () => {
    const gated = await repo(GATED_REPO);
    expect(gated.gated).toBe(true);
    expect(blockOf(gated, gated.files[0] ?? null, true)).toBeNull();
  });
});

describe('a download job in stages and endings', () => {
  it('folds the library’s stages to the four a person sees, and the percent to a whole number', () => {
    expect(stageOf(job({ stage: 'queued' }))).toBe('starting');
    expect(stageOf(job({ stage: 'preflight' }))).toBe('starting');
    expect(stageOf(job({ stage: 'downloading' }))).toBe('downloading');
    expect(stageOf(job({ stage: 'verifying' }))).toBe('verifying');
    expect(stageOf(job({ stage: 'publishing' }))).toBe('publishing');
    expect(percentOf(job({ progress: 0.426 }))).toBe(43);
    expect(percentOf(job({ progress: 1.2 }))).toBe(100);
    expect(percentOf(job({ progress: null }))).toBeNull();
  });

  it('a_failed_checksum_is_shown_in_words_and_the_file_is_gone: a job that failed while it was checked ended at the checksum', () => {
    const failed = job({ status: 'failed', stage: 'verifying', error: '`m.gguf` arrived as SHA-256 aa and the hub published bb: the file was deleted and nothing was written to the models folder' });
    expect(endingOf(failed)).toBe('checksum');
    expect(jobWords(failed)).toContain('the file was deleted');
  });

  it('tells the other ways a download ends apart', () => {
    expect(endingOf(job({ status: 'cancelled', stage: 'downloading' }))).toBe('cancelled');
    expect(endingOf(job({ status: 'cancelled', stage: 'verifying' }))).toBe('cancelled');
    expect(endingOf(job({ status: 'failed', stage: 'downloading', error: 'ended early' }))).toBe('transfer');
    expect(endingOf(job({ status: 'failed', stage: 'publishing', error: 'kept at' }))).toBe('placing');
    expect(endingOf(job({ status: 'failed', stage: 'queued', error: 'no licence' }))).toBe('refused');
    expect(jobWords(job({ status: 'failed', error: null, message: ' words ' }))).toBe('words');
  });

  it('a file already in the models folder is an end of its own that can be added as it is (WIN-172)', () => {
    const path = 'C:\\Users\\someone\\models\\ggml-org\\gpt-oss-20b-GGUF\\gpt-oss-20b-MXFP4.gguf';
    const here = job({ status: 'failed', stage: 'queued', error: `the model file ${path} already exists`, result: { error_code: 'model_file_here', path } });
    expect(endingOf(here)).toBe('here');
    expect(fileHere(here)).toBe(path);
    // Any other refusal, and a result of another code, stay what they were.
    expect(fileHere(job({ status: 'failed', stage: 'queued', error: 'no licence' }))).toBeNull();
    expect(fileHere(job({ status: 'failed', stage: 'queued', result: { error_code: 'model_file_taken', model: 'x' } }))).toBeNull();
    const de = createI18n('de');
    expect(de.t('hf.end.here.title')).toBe('Diese Datei liegt schon im Modellordner');
    expect(de.t('hf.end.here.add')).toBe('Diese Datei hinzufügen');
  });

  it('finds the download that is still running by its label, and ignores every other job', () => {
    expect(labelParts('Download m-Q4.gguf of acme-labs/M-GGUF')).toEqual({ file: 'm-Q4.gguf', repo: 'acme-labs/M-GGUF' });
    expect(labelParts('Install llama.cpp')).toBeNull();
    const running = job({ id: 'a' });
    const done = job({ id: 'b', status: 'succeeded' });
    const other = job({ id: 'c', label: 'Search Hugging Face for aster' });
    expect(runningDownload([other, done, running])?.id).toBe('a');
    expect(runningDownload([other, done])).toBeNull();
  });
});

describe('a verified file becomes a model', () => {
  it('is registered in place, under its file name, with the repository as its source', async () => {
    const product = await machine();
    const draft = registerDraft({
      path: '~/.local/share/inference-brain/models/acme-labs/Aster-35B-A3B-GGUF/aster-35b-a3b-Q5_K_M.gguf',
      repo: 'acme-labs/Aster-35B-A3B-GGUF',
      runtimes: product.runtimes,
      support: product.support,
      taken: new Set(),
    });
    expect(draft).toMatchObject({
      key: 'aster-35b-a3b-q5-k-m',
      display_name: 'aster-35b-a3b-Q5_K_M',
      model_ref: 'acme-labs/Aster-35B-A3B-GGUF',
      artifact: '~/.local/share/inference-brain/models/acme-labs/Aster-35B-A3B-GGUF/aster-35b-a3b-Q5_K_M.gguf',
    });
    expect(draft?.runtime_id).not.toBe('');
  });

  it('has no draft without an engine to read the file, and a key that is not taken', async () => {
    const product = await machine();
    const input = { path: '~/m/a/b/x.gguf', repo: 'a/b', runtimes: product.runtimes, support: product.support, taken: new Set(['x']) };
    expect(registerDraft({ ...input, runtimes: [] })).toBeNull();
    expect(registerDraft(input)?.key).toBe('x-2');
  });
});

describe('the fixture hub plays the library’s refusals and its stages', () => {
  function host() {
    const product = { hardware: { gpu: [{ name: 'GPU', memory_mib: 32768, driver: '' }], memory_bytes: 96 * GIB }, catalog: { models: [] }, jobs: [] as JobSnapshot[] };
    const timers: (() => void)[] = [];
    const jobs = new Map<string, JobSnapshot>();
    const api: HubHost = {
      product: () => product as never,
      newJob: (label, status) => {
        const made = job({ id: `j${String(jobs.size + 1)}`, label, status, stage: 'preflight' });
        jobs.set(made.id, made);
        return made;
      },
      patchJob: (id, patch) => {
        const current = jobs.get(id);
        if (current !== undefined) jobs.set(id, { ...current, ...patch });
      },
      jobStatus: (id) => jobs.get(id)?.status ?? null,
      later: (_ms, work) => {
        timers.push(work);
      },
      refusal: () => null,
      addModel: (add) => ({ key: add.key, name: add.display_name }),
      markDownloaded: () => undefined,
      tell: () => undefined,
    };
    const run = (): void => {
      for (let guard = 0; guard < 200 && timers.length > 0; guard += 1) timers.shift()?.();
    };
    return { api, jobs, run };
  }

  it('refuses a licence-less repository, a missing checksum, a wrong digest and a gated one without a token, before a byte moves', async () => {
    const { api, jobs } = host();
    const hub = new HubFixture('?hf=fast');
    const listing = await hits('');
    const take = (id: string, quant: string) => {
      const found = listing.repos.find((candidate) => candidate.repo === id);
      const file = found?.files.find((candidate) => candidate.quant === quant);
      if (file === undefined) throw new Error(`no ${quant} in ${id}`);
      return file;
    };
    const ask = (id: string, quant: string, digest?: string): JobSnapshot => {
      const file = take(id, quant);
      const made = hub.play(api, { action: 'download_model', repo: id, file: file.path, expected_sha256: digest ?? file.sha256 ?? '' });
      return must(jobs.get(made ?? ''), 'the job');
    };
    expect(ask(NO_LICENCE_REPO, 'Q8_0')).toMatchObject({ status: 'failed', stage: 'queued' });
    expect(ask(NO_LICENCE_REPO, 'Q8_0').error).toContain('records no licence');
    expect(ask(CORRUPT_REPO, 'Q8_0').error).toContain('publishes no SHA-256');
    expect(ask(CORRUPT_REPO, 'Q4_K_M', 'f'.repeat(64)).error).toContain('nothing was downloaded');
    expect(ask(GATED_REPO, 'Q4_K_M').error).toContain('is gated');
    hub.play(api, { action: 'store_credential', name: 'huggingface-token', value: 'ib_test_canary' });
    expect(ask(GATED_REPO, 'Q4_K_M').status).toBe('running');
  });

  it('plays the stages in order and ends with the verified file, or with the file deleted', async () => {
    const { api, jobs, run } = host();
    const hub = new HubFixture('?hf=fast');
    const listing = await hits('');
    const file = (id: string) => listing.repos.find((candidate) => candidate.repo === id)?.files.find((candidate) => candidate.quant === 'Q4_K_M');
    const good = file('acme-labs/borealis-27b-it-GGUF');
    const bad = file(CORRUPT_REPO);
    const seen: JobSnapshot['stage'][] = [];
    const goodId = hub.play(api, { action: 'download_model', repo: 'acme-labs/borealis-27b-it-GGUF', file: good?.path ?? '', expected_sha256: good?.sha256 ?? '' }) ?? '';
    const badId = hub.play(api, { action: 'download_model', repo: CORRUPT_REPO, file: bad?.path ?? '', expected_sha256: bad?.sha256 ?? '' }) ?? '';
    run();
    for (const stage of [jobs.get(goodId)?.stage, jobs.get(badId)?.stage]) if (stage !== undefined) seen.push(stage);
    expect(jobs.get(goodId)).toMatchObject({ status: 'succeeded', stage: 'complete' });
    const result = DownloadResultSchema.parse(jobs.get(goodId)?.result);
    expect(result.path).toContain('acme-labs/borealis-27b-it-GGUF/borealis-27b.gguf');
    expect(result.sha256).toBe(good?.sha256);
    expect(jobs.get(badId)).toMatchObject({ status: 'failed', stage: 'verifying' });
    expect(jobs.get(badId)?.error).toContain('the file was deleted and nothing was written to the models folder');
    expect(seen).toEqual(['complete', 'verifying']);
  });
});

it('uses only the matching installed engine for a native Hub file', async () => {
  const product = await machine();
  const base = must(product.runtimes[0]);
  const runtimes = ['llama-cpp', 'basalt', 'ninfer'].map((backend) => ({ ...base, id: backend, backend }));
  const input = { runtimes, support: product.support };
  expect(runtimeOf('Widget.basalt', input)).toBe('basalt');
  expect(runtimeOf('Widget.ninfer', input)).toBe('ninfer');
  expect(runtimeOf('Widget.basalt', { ...input, engine: 'llama-cpp' })).toBe('');
  expect(runtimeOf('Widget.gguf', { ...input, engine: 'basalt' })).toBe('');
});

it('gives a GGUF file nobody chose an engine for to llama.cpp, then to a core engine, then to a preview one', () => {
  const engine = (id: string) => ({ id, backend: id });
  const support = [
    { backend: 'freetoken', model_formats: ['gguf_single'] },
    { backend: 'llama-cpp', model_formats: ['gguf'] },
    { backend: 'strata', model_formats: ['gguf_pack'] },
  ];
  const [freetoken, llama, strata] = [engine('freetoken'), engine('llama-cpp'), engine('strata')];
  expect(runtimeOf('Widget.gguf', { runtimes: [freetoken, llama, strata], support })).toBe('llama-cpp');
  expect(runtimeOf('Widget.gguf', { runtimes: [freetoken, strata], support })).toBe('strata');
  expect(runtimeOf('Widget.gguf', { runtimes: [freetoken], support })).toBe('freetoken');
  expect(readersOf('Widget.gguf', [freetoken, llama, strata], support).map((runtime) => runtime.id)).toEqual(['llama-cpp', 'strata', 'freetoken']);
  // The person's own choice stands.
  expect(runtimeOf('Widget.gguf', { runtimes: [freetoken, llama, strata], support, engine: 'freetoken' })).toBe('freetoken');
});
