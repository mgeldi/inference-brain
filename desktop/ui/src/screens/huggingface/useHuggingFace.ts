// The state of one Hugging Face panel and the jobs it follows. A search and a download are product
// actions (`search_models`, `download_model`): the call returns a job id, the job's progress and
// its end arrive as `product` events, and the page keeps no copy of either: it reads the job from
// the store by its id. What the panel itself holds is the person's own state: the query, which
// repository is open, which file is chosen, and which download is in view.
//
// A search never runs on typing: `search` is called by the button or by Enter, and by a suggestion
// that asks for its own repository (the person pressed the button on it). The download is asked to add
// the row itself (`add` of `download_model`): the library writes it when the file is in place,
// so the model is there to load even when no panel is open at that moment, and the panel only reads
// how that went (`added`, or `add_error` and its words). A row that was not written leaves the file in
// the models folder, and the panel says so and offers "Add it again" (`register_model`), which is the
// person's own action; the panel never writes the catalog on its own.
//
// A repository that is a model folder (Edge0's) is not a download of one file: its button asks the shell
// for the setup of the folder (`setup_model_folder`), which is the one-button setup's chain (engine,
// download, start) with an offer made from the hub's listing. The job is a driver whose `setup` the panel
// shows as the setup's own progress card; the row it added is read from `setup.model_key`, once.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type { JobId, JobSnapshot, RuntimeRegistration } from '../../api';
import { DownloadResultSchema, SearchHitsSchema, type DownloadResult, type RepoHit, type SearchHits } from '../../api/huggingface';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { errorCodeOf, holderOf } from '../models/addModel';
import { useRunAction, wordsOfRejection } from '../models/jobs';
import { claimNextPart, readDownload, releaseClaim, rememberDownload } from '../models/downloadRecord';
import { folderSetupOf, setupUnderway } from '../../app/setupUnderway';
import { folderOfferOf, runningFolderSetup } from './folder';
import { addDraft, blockOf, downloadsOf, fileHere, fileOf, isModelFolder, isOnThisPc, isRunning, labelParts, modelFiles, readersOf, registerDraft, runtimeOf, repoOf, runningDownload, startFile, tooLarge, type PartDownload } from './model';
import { basaltPackRelease } from './basaltPackRelease';
import { artifactReview, reviewedRelease, releaseRuntimes, type ReleaseChoice } from './releaseModels';
import { useHubToken, type HubToken } from './useHubToken';

/** What the person sees of a search. */
export type SearchState =
  | { readonly phase: 'idle' }
  | { readonly phase: 'invalid' }
  /** `jobId` is `null` until the shell has answered with the job. */
  | { readonly phase: 'searching'; readonly jobId: JobId | null; readonly query: string }
  | { readonly phase: 'done'; readonly hits: SearchHits }
  | { readonly phase: 'cancelled'; readonly query: string }
  | { readonly phase: 'failed'; readonly query: string; readonly words: string };

/** What happened after the file was verified: the catalog gets a row for it. */
export type AddState =
  | { readonly phase: 'waiting' }
  | { readonly phase: 'adding' }
  | { readonly phase: 'added'; readonly key: string; readonly name: string }
  /** The file is already the model of the card `key`: the library refused a second card for it. */
  | { readonly phase: 'taken'; readonly key: string; readonly name: string }
  /** `final`: the refusal is the file's own (the pack tool refused it, the engine runs no such model): adding it again cannot help. */
  | { readonly phase: 'failed'; readonly words: string; readonly final?: boolean };

/** Refusals of the file itself, which a second add meets the same way. */
const FINAL_ADD_CODES: ReadonlySet<string> = new Set(['strata_cannot_pack', 'strata_cannot_run']);

/** Whether a refusal with `code` is the file's own, so that the panel offers no retry. */
export function finalAdd(code: string | null | undefined): boolean {
  return typeof code === 'string' && FINAL_ADD_CODES.has(code);
}

/** The download in view. `file` and `quant` are what it was asked for (empty for one picked up again). */
export interface Run {
  readonly jobId: JobId;
  readonly repo: string;
  readonly file: string;
  readonly quant: string | null;
  readonly add: AddState;
  /** Cancel was pressed; the job ends at its next read. */
  readonly cancelling: boolean;
  /**
   * The parts of a split model still to fetch after the job in view, the first part (with the row)
   * last; empty for one file. Each starts when the one before it is in place.
   */
  readonly queue?: readonly PartDownload[];
  /**
   * The run is the setup of a model folder (`setup_model_folder`): its job is a driver whose `setup`
   * is the progress, not a download of one file (`file` and `quant` are empty); `engine` is the one
   * that runs the folder, which the rows of the card name.
   */
  readonly folder?: { readonly engine: string };
}

/** A suggestion that names its own repository and file (the wizard's recipes). */
export interface Target {
  readonly release?: ReleaseChoice;
  readonly repo: string;
  readonly file: string;
}

export interface HuggingFace {
  readonly query: string;
  readonly setQuery: (query: string) => void;
  /** The repository the person came back from: its row takes the focus when the results are drawn again. */
  readonly returnTo: string | null;
  readonly search: SearchState;
  /** The field is busy: a search runs, or the cancel of one has not been answered. The Cancel button
   *  stands for the whole of that time, and no submit runs in it. */
  readonly busySearch: boolean;
  /** Searches for the query as typed; the button and Enter call this and nothing else does. */
  readonly runSearch: () => void;
  readonly cancelSearch: () => void;
  /** Looks one repository up and opens it on `file` (none: the library's choice). The query and the
   *  results of the last search stay, and `closeRepo` leads back to them. */
  readonly seek: (target: Target) => void;
  /** The repository `seek` asked for, while it is looked up or open. */
  readonly lookup: Target | null;
  /** Forgets the search and what is open; a download goes on. */
  readonly reset: () => void;
  /** The repository that is open, and the file chosen in it. */
  readonly open: RepoHit | null;
  readonly chosen: string | null;
  readonly openRepo: (repo: RepoHit) => void;
  readonly closeRepo: () => void;
  readonly choose: (path: string) => void;
  /** The person's word for a chosen file larger than the card and the system memory together. */
  readonly largeConfirmed: boolean;
  readonly confirmLarge: (confirmed: boolean) => void;
  /** An engine is installed to register a file with. */
  readonly hasEngine: boolean;
  readonly review?: 'matched' | 'changed' | null;
  readonly missingRelease?: string | null;
  readonly basaltVersion?: string | null;
  /** The selected release's engine or the wizard's engine. Without either, use a compatible installed runtime. */
  readonly engine: string | null;
  /** The engines that read the chosen file, where the person can choose between several; else none. */
  readonly enginePick?: EnginePick | null;
  readonly run: Run | null;
  /** A download is under way (or just asked for): what must not be walked away from unseen. */
  readonly active: boolean;
  /** The job of `run`, as the store holds it. */
  readonly job: JobSnapshot | null;
  readonly result: DownloadResult | null;
  readonly start: () => void;
  /** The shell refused to start the download: its words, shown where the download would have been. */
  readonly startWords: string | null;
  readonly cancelRun: () => void;
  readonly leaveRun: () => void;
  /** Adds the verified file again: to the engine it was for, or to the one named. */
  readonly retryAdd: (backend?: string) => void;
  /** The installed engines that read the verified file, the preferred one first. */
  readonly addTo?: readonly string[];
  /** Adds the file a refused download found already in the models folder, as it is (`fileHere`). */
  readonly addExisting: (path: string) => void;
  readonly token: HubToken;
}

/** The choice of the engine a found file is added to. */
export interface EnginePick {
  readonly readers: readonly RuntimeRegistration[];
  /** The id of the runtime the file goes to as things stand. */
  readonly value: string;
  readonly pick: (runtimeId: string) => void;
}

const SETTLED: readonly JobSnapshot['status'][] = ['succeeded', 'failed', 'cancelled'];

function useJob(id: JobId | null): JobSnapshot | null {
  return useAppState((state) => (id === null ? null : (state.product?.jobs.find((job) => job.id === id) ?? null)));
}

interface Options {
  readonly catalogTarget?: Target | null;
  readonly followExisting?: boolean;
  /** A verified file was added to the catalog as `key`. */
  readonly onAdded?: (added: { readonly key: string; readonly name: string }) => void;
  /**
   * Whether the panel this hook serves is on screen. The hook can outlive its panel (the Models
   * sheet keeps it while the sheet is closed), and a download that ends with a file and no row while
   * the panel is not on screen is told by the window as a notification instead. Default: it is.
   */
  readonly visible?: boolean;
  /** The engine a downloaded file is added to (the wizard's engine step); none: the first that reads it. */
  readonly engine?: string | null;
}

export function useHuggingFace({ onAdded, visible = true, engine: wizardEngine = null, catalogTarget = null, followExisting = true }: Options = {}): HuggingFace {
  const api = useApi();
  const store = useStore();
  const runAction = useRunAction();
  const product = useAppState((state) => state.product);
  const jobs = useAppState((state) => state.product?.jobs);
  const [query, setQuery] = useState('');
  const [requestedRelease, setRelease] = useState<ReleaseChoice | null>(null);
  const [search, setSearch] = useState<SearchState>({ phase: 'idle' });
  /**
   * A cancel of the search that is in flight, held until its job is settled. The panel keeps its
   * Cancel button over the field the whole time: the submit button and the cancel button share one
   * place, so a submit button that took the cancel's place between the press and the release would
   * start again the search the person has just stopped.
   */
  const [cancelling, setCancelling] = useState(false);
  const [openId, setOpenId] = useState<string | null>(null);
  const [returnTo, setReturnTo] = useState<string | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  /** The runtime the person chose for the files of the open repository. */
  const [pickedRuntime, setPickedRuntime] = useState<string | null>(null);
  const [run, setRun] = useState<Run | null>(null);
  const [startWords, setStartWords] = useState<string | null>(null);
  /** The person ticked "Download it anyway" for the chosen file that is larger than this PC holds. */
  const [largeConfirmed, setLargeConfirmed] = useState(false);
  const [lookup, setLookup] = useState<Target | null>(null);
  /** The search a lookup replaced, to go back to. */
  const before = useRef<SearchState>({ phase: 'idle' });
  /** Counts what was sent: an answer to anything but the last is not shown. */
  const sends = useRef(0);
  const added = useRef(new Set<JobId>());
  const mounted = useRef(true);
  const alive = useCallback((): boolean => mounted.current, []);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const token = useHubToken();

  // While the panel is on screen and follows a download it tells how it ended in place, so the store
  // (which tells a download that ended with a file and no row to a person who has no panel in view)
  // leaves it to us.
  const followed = visible ? (run?.jobId ?? null) : null;
  useEffect(() => {
    if (followed === null) return;
    store.dispatch({ kind: 'watch-job', id: followed });
    return () => {
      store.dispatch({ kind: 'unwatch-job', id: followed });
    };
  }, [store, followed]);

  const searching = search.phase === 'searching' ? search.jobId : null;
  const searchJob = useJob(searching);
  const job = useJob(run?.jobId ?? null);

  const hits = search.phase === 'done' ? search.hits : null;
  const open = useMemo(() => (hits === null || openId === null ? null : repoOf(hits, openId)), [hits, openId]);
  const fixedEngine = wizardEngine ?? requestedRelease?.backend ?? null;
  const readers = useMemo(() => (fixedEngine !== null || chosen === null ? [] : readersOf(chosen, product?.runtimes ?? [], product?.support ?? [])),
    [fixedEngine, chosen, product?.runtimes, product?.support]);
  const engine = fixedEngine ?? readers.find((runtime) => runtime.id === pickedRuntime)?.backend ?? null;
  const pack = useMemo(() => basaltPackRelease(open?.repo, chosen, engine, product?.hardware.os),
    [open?.repo, chosen, engine, product?.hardware.os]);
  const knownCommunityBuild = useMemo(() => reviewedRelease(open?.repo, chosen, engine, product?.runtimes ?? [], product?.hardware.os),
    [product?.hardware.os, product?.runtimes, engine, open?.repo, chosen]);
  const release = knownCommunityBuild ?? pack ?? requestedRelease;
  const review = artifactReview(release, open?.repo, open && chosen ? fileOf(open, chosen) : null);
  const basaltVersion = pack?.compatibleSince ?? pack?.version ?? null;
  const runtimes = useMemo(() => release === null ? product?.runtimes ?? [] : releaseRuntimes(product?.runtimes ?? [], release), [product?.runtimes, release]);
  const runtimeId = chosen === null ? '' : runtimeOf(chosen, { runtimes, support: product?.support ?? [], engine });
  const hasEngine = chosen === null ? runtimes.length > 0 : runtimeId !== '';
  const taken = useMemo(() => new Set(product?.catalog.models.map((model) => model.key) ?? []), [product]);

  const cards = product?.catalog.models;
  const openRepo = useCallback((repo: RepoHit, file: string | null = null, exact = false): void => {
    setOpenId(repo.repo);
    setReturnTo(null);
    setPickedRuntime(null);
    setChosen(exact ? modelFiles(repo).find((item) => item.path === file)?.path ?? null
      : startFile(repo, file, (candidate) => isOnThisPc(cards ?? [], repo.repo, candidate))?.path ?? null);
    setStartWords(null);
    setLargeConfirmed(false);
  }, [cards]);

  // A search ends: its hits (and, for a suggestion, the repository it asked for), or its words.
  useEffect(() => {
    if (search.phase !== 'searching') return;
    if (searchJob === null) {
      // The store stopped naming the job (a daemon that forgot it): the cancel has nothing left to
      // wait for, and the field must not stay shut.
      setCancelling(false);
      return;
    }
    if (!SETTLED.includes(searchJob.status)) return;
    if (searchJob.status === 'cancelled') {
      setSearch({ phase: 'cancelled', query: search.query });
    } else {
      const parsed = searchJob.status === 'succeeded' ? SearchHitsSchema.safeParse(searchJob.result) : null;
      if (parsed?.success !== true) {
        setSearch({ phase: 'failed', query: search.query, words: searchJob.status === 'failed' ? (searchJob.error ?? searchJob.message).trim() : '' });
      } else {
        setSearch({ phase: 'done', hits: parsed.data });
        const repo = lookup === null ? null : repoOf(parsed.data, lookup.repo);
        if (lookup !== null && repo !== null) openRepo(repo, lookup.file, lookup.release !== undefined || catalogTarget !== null);
      }
    }
    if (!cancelling) return;
    // The press and the release of the cancel's own click straddle the job's answer: the submit
    // button that takes the Cancel's place must not stand in its spot for the release. It arrives a
    // frame later, and one click is never both a cancel and a new search.
    const frame = requestAnimationFrame(() => {
      setCancelling(false);
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [searchJob, search, openRepo, cancelling, catalogTarget, lookup]);

  const send = useCallback(
    async (term: string): Promise<void> => {
      sends.current += 1;
      const sent = sends.current;
      const current = (): boolean => alive() && sends.current === sent;
      setOpenId(null);
      setChosen(null);
      setSearch({ phase: 'searching', jobId: null, query: term });
      try {
        const jobId = await api.dispatch({ action: 'search_models', query: term });
        if (current()) setSearch({ phase: 'searching', jobId, query: term });
        else void api.cancelJob(jobId).catch(() => undefined);
      } catch (rejection) {
        if (current()) setSearch({ phase: 'failed', query: term, words: wordsOfRejection(rejection) });
      }
    },
    [api, alive],
  );

  const runSearch = useCallback((): void => {
    const term = query.trim();
    if (term === '') {
      setSearch({ phase: 'invalid' });
      return;
    }
    if (search.phase === 'searching' || cancelling) return;
    setLookup(null);
    setRelease(null);
    void send(term);
  }, [query, search.phase, cancelling, send]);

  // A split model is under way between its parts too: the part in place hands over to the next.
  const between = run !== null && job !== null && (run.queue?.length ?? 0) > 0 && (job.status === 'succeeded' || fileHere(job) !== null);
  const active = run !== null && (job === null || isRunning(job) || between);
  /** Stops asking for what is no longer wanted. */
  const drop = useCallback((): void => {
    if (search.phase !== 'searching') return;
    sends.current += 1;
    setCancelling(false);
    if (search.jobId !== null) void api.cancelJob(search.jobId).catch(() => undefined);
  }, [api, search]);
  const seek = useCallback(
    (target: Target): void => {
      drop();
      // A download that has ended has been read: the new search shows, not the end of the old one.
      if (!active) setRun(null);
      if (lookup === null) before.current = search.phase === 'done' ? search : { phase: 'idle' };
      setLookup(target);
      setRelease(target.release ?? null);
      // A listing that is at hand answers without asking the hub again.
      const listed = hits === null ? null : repoOf(hits, target.repo);
      if (listed !== null && listed.note === null) openRepo(listed, target.file, target.release !== undefined || catalogTarget !== null);
      else void send(target.repo);
    },
    [drop, send, active, lookup, search, hits, openRepo, catalogTarget],
  );
  const reset = useCallback((): void => {
    drop();
    before.current = { phase: 'idle' };
    setLookup(null);
    setRelease(null);
    setQuery('');
    setSearch({ phase: 'idle' });
    setOpenId(null);
    setReturnTo(null);
  }, [drop]);

  const cancelSearch = useCallback((): void => {
    if (search.phase !== 'searching') return;
    if (search.jobId === null) {
      drop();
      setSearch({ phase: 'cancelled', query: search.query });
      return;
    }
    // The button stays the cancel until the job says it ended: see the state's comment.
    setCancelling(true);
    void api
      .cancelJob(search.jobId)
      .catch(() => {
        setCancelling(false);
      });
  }, [api, search, drop]);

  // A download is in view: the one this panel started, or one still running that it finds again.
  useEffect(() => {
    if (run !== null || jobs === undefined || !followExisting) return;
    const found = runningDownload(jobs);
    const parts = found === null ? null : labelParts(found.label);
    if (found === null || parts === null) return;
    setRun({ jobId: found.id, repo: parts.repo, file: parts.file, quant: null, add: { phase: 'waiting' }, cancelling: false });
  }, [run, jobs, followExisting]);

  // The setup of a model folder is under way (the panel was closed and opened again, another window started
  // it, or it is still in its plan step, which has no progress yet): the panel follows its job as the one it
  // started, found by the label the daemon lists it under, the way a download of one file is.
  useEffect(() => {
    if (run !== null || jobs === undefined || !followExisting) return;
    const job = runningFolderSetup(jobs);
    const named = job === null ? null : folderSetupOf(job.label);
    if (job === null || named === null) return;
    setRun({ jobId: job.id, repo: named.repo, file: '', quant: null, add: { phase: 'waiting' }, cancelling: false, folder: { engine: named.engine } });
  }, [run, jobs, followExisting]);

  /** The press that asks for the setup of a folder is in flight: a second one waits for the first one's answer. */
  const asking = useRef(false);

  /** The setup of the open model folder: what the page showed (its commit), asked of the shell once. */
  const startFolder = useCallback((): void => {
    if (open === null || !isModelFolder(open) || api.pairs === undefined || asking.current) return;
    const offer = folderOfferOf(open, open.model_folder, {
      runtimes: product?.runtimes ?? [],
      support: product?.support ?? [],
      busy: setupUnderway(jobs ?? []) !== null,
      canSetUp: true,
    });
    // The page does not offer what is blocked, and a folder that does not fit starts only on the person's word.
    if (offer.block !== null || offer.revision === null || (offer.needsConsent && !largeConfirmed)) return;
    const { repo, model_folder: folder } = open;
    const { revision } = offer;
    const { pairs } = api;
    setStartWords(null);
    asking.current = true;
    void (async () => {
      try {
        const jobId = await pairs.setUpFolder({ repo, revision });
        if (alive()) setRun({ jobId, repo, file: '', quant: null, add: { phase: 'waiting' }, cancelling: false, folder: { engine: folder.engine } });
      } catch (rejection) {
        // The shell refused to start it: nothing was asked of the hub.
        if (alive()) setStartWords(wordsOfRejection(rejection));
      } finally {
        asking.current = false;
      }
    })();
  }, [api, alive, open, product, jobs, largeConfirmed]);

  const start = useCallback((): void => {
    if (open !== null && isModelFolder(open)) {
      startFolder();
      return;
    }
    if (open === null || chosen === null) return;
    if (catalogTarget !== null && (open.repo.toLowerCase() !== catalogTarget.repo.toLowerCase() || chosen !== catalogTarget.file)) return;
    const file = fileOf(open, chosen);
    if (file === null) return;
    // A file larger than the card and the system memory together starts only on the person's word.
    if (tooLarge(open, file) && !largeConfirmed) return;
    const { repo } = open;
    // The row the download adds when the file is in place: this panel said it would, and says so again.
    if (blockOf(open, file, hasEngine) !== null) return;
    const add = addDraft({ repo, file: file.path, runtimes, support: product?.support ?? [], taken, engine });
    if (add === null) return;
    // One file, or every part of a split model with the first one (and the row) last.
    const downloads = downloadsOf(file, add);
    const [head, ...queue] = downloads ?? [];
    if (head === undefined) return;
    setStartWords(null);
    void (async () => {
      try {
        const jobId = await api.dispatch({ action: 'download_model', repo, file: head.file, expected_sha256: head.sha256, ...(head.add === null ? {} : { add: head.add }) });
        // Remembered, so that Models can offer to continue it if the app ends before it does.
        rememberDownload({ job: jobId, repo, file: head.file, sha256: head.sha256, add: head.add, queue });
        if (alive()) setRun({ jobId, repo, file: file.path, quant: file.quant, add: { phase: 'waiting' }, cancelling: false, queue });
      } catch (rejection) {
        // The shell refused to start it: nothing was asked of the hub.
        if (alive()) setStartWords(wordsOfRejection(rejection));
      }
    })();
  }, [api, alive, open, chosen, product, runtimes, taken, largeConfirmed, hasEngine, engine, startFolder, catalogTarget]);

  // A part of a split model is in place (or was already): the next part starts, and the run follows
  // it. A part that failed or was cancelled ends the run as any download ends.
  const advanced = useRef(new Set<JobId>());
  useEffect(() => {
    const queue = run?.queue ?? [];
    const [next, ...rest] = queue;
    if (run === null || job === null || next === undefined || isRunning(job) || advanced.current.has(run.jobId)) return;
    if (job.status !== 'succeeded' && fileHere(job) === null) return;
    advanced.current.add(run.jobId);
    // Once per part in the window: the window's continuation may have taken it already (the record
    // then names the part it started, which the effect below follows).
    const claimed = claimNextPart(run.jobId);
    if (claimed === null) return;
    void (async () => {
      try {
        const jobId = await api.dispatch({ action: 'download_model', repo: run.repo, file: next.file, expected_sha256: next.sha256, ...(next.add === null ? {} : { add: next.add }) });
        rememberDownload({ ...claimed.download, job: jobId });
        if (alive()) setRun((current) => (current === null ? current : { ...current, jobId, queue: rest }));
      } catch (rejection) {
        releaseClaim(claimed);
        if (alive()) setStartWords(wordsOfRejection(rejection));
      }
    })();
  }, [api, alive, run, job]);

  // The next part was started by the window's continuation (`useDownloadContinuation`) while this
  // panel was away or before it acted: the run follows the part the record names.
  useEffect(() => {
    if (run === null || jobs === undefined) return;
    const record = readDownload();
    if (record?.repo !== run.repo || record.job === run.jobId || !jobs.some((candidate) => candidate.id === record.job)) return;
    if (!(run.queue ?? []).some((part) => part.file === record.file)) return;
    setRun((current) => (current === null ? current : { ...current, jobId: record.job, queue: record.queue ?? [] }));
  }, [run, jobs]);

  const cancelRun = useCallback((): void => {
    if (run === null) return;
    setRun({ ...run, cancelling: true });
    void api.cancelJob(run.jobId).catch(() => undefined);
  }, [api, run]);

  const leaveRun = useCallback((): void => {
    setRun(null);
  }, []);

  const result = useMemo(() => {
    const parsed = job?.status === 'succeeded' ? DownloadResultSchema.safeParse(job.result) : null;
    return parsed?.success === true ? parsed.data : null;
  }, [job]);

  const say = useCallback(
    (add: AddState): void => {
      if (alive()) setRun((current) => (current === null ? current : { ...current, add }));
    },
    [alive],
  );

  // The person adds a file the library did not (or could not) add: the draft of `register_model`.
  const register = useCallback(
    async (finished: Pick<DownloadResult, 'path' | 'repo' | 'file'>, backend: string | null = null): Promise<void> => {
      const draft = registerDraft({ path: finished.path, file: finished.file, repo: finished.repo, runtimes: backend === null ? runtimes : product?.runtimes ?? [], support: product?.support ?? [], taken, engine: backend ?? engine });
      if (draft === null) {
        say({ phase: 'failed', words: '' });
        return;
      }
      say({ phase: 'adding' });
      const reviewed = reviewedRelease(finished.repo, finished.file, draft.backend, runtimes)?.reviewedShards;
      const outcome = await runAction(catalogTarget !== null || reviewed
        ? { action: 'register_backend_model', draft, ...(reviewed ? { reviewed_shards: reviewed } : {}) }
        : { action: 'register_model', draft });
      if (!outcome.ok) {
        const holder = holderOf(outcome.result);
        const name = product?.catalog.models.find((model) => model.key === holder)?.display_name ?? holder;
        say(holder === null || name === null ? { phase: 'failed', words: outcome.words, final: finalAdd(errorCodeOf(outcome.result)) } : { phase: 'taken', key: holder, name });
        return;
      }
      say({ phase: 'added', key: draft.key, name: draft.display_name });
      onAdded?.({ key: draft.key, name: draft.display_name });
    },
    [product, runtimes, taken, runAction, say, onAdded, engine, catalogTarget],
  );

  // A verified file ends the job with the row the library added, or with the words why it did not (a
  // job that states neither was not asked to add one): the panel reads that, once per job (the effect
  // runs twice in development).
  useEffect(() => {
    // A part of a split model before the last brings no row: the last part does.
    if (run === null || result === null || run.add.phase !== 'waiting' || added.current.has(run.jobId) || (run.queue?.length ?? 0) > 0) return;
    added.current.add(run.jobId);
    if (result.added === null) {
      say({ phase: 'failed', words: result.add_error ?? '', final: finalAdd(result.add_error_code) });
      return;
    }
    say({ phase: 'added', key: result.added.key, name: result.added.name });
    onAdded?.(result.added);
  }, [run, result, say, onAdded]);

  // The setup of a folder ends with the row its chain added (`model_key`): the panel names it as the
  // catalog does, once per job. A chain that ended without a row (it did not say which) leaves the view to the card.
  useEffect(() => {
    if (run?.folder === undefined || job?.status !== 'succeeded' || run.add.phase !== 'waiting' || added.current.has(run.jobId)) return;
    const key = job.setup?.model_key ?? null;
    if (key === null) return;
    added.current.add(run.jobId);
    const name = product?.catalog.models.find((model) => model.key === key)?.display_name ?? job.setup?.label ?? key;
    say({ phase: 'added', key, name });
    onAdded?.({ key, name });
  }, [run, job, product, say, onAdded]);

  const retryAdd = useCallback((backend?: string): void => {
    if (run !== null && result !== null) void register(result, backend);
  }, [run, result, register]);
  const addTo = useMemo(() => (result === null ? [] : [...new Set(readersOf(result.file, product?.runtimes ?? [], product?.support ?? []).map((runtime) => runtime.backend))]),
    [result, product]);

  const addExisting = useCallback(
    (path: string): void => {
      if (run !== null) void register({ path, repo: run.repo, file: run.file });
    },
    [run, register],
  );

  return {
    query,
    setQuery: (next) => {
      setQuery(next);
      // The message about an empty search is about what was sent; typing answers it.
      setSearch((current) => (current.phase === 'invalid' ? { phase: 'idle' } : current));
    },
    returnTo,
    search,
    busySearch: search.phase === 'searching' || cancelling,
    runSearch,
    cancelSearch,
    seek,
    lookup,
    reset,
    open,
    chosen,
    openRepo: (repo) => {
      setRelease(null);
      openRepo(repo);
    },
    closeRepo: () => {
      setRelease(null);
      setReturnTo(openId);
      setOpenId(null);
      if (lookup === null) return;
      drop();
      setLookup(null);
      setSearch(before.current);
    },
    choose: (path) => {
      setChosen(path);
      setStartWords(null);
      setLargeConfirmed(false);
    },
    largeConfirmed,
    confirmLarge: setLargeConfirmed,
    hasEngine,
    review,
    missingRelease: hasEngine ? null : basaltVersion === null ? release?.group ?? null : 'Basalt ' + basaltVersion,
    basaltVersion,
    engine,
    enginePick: readers.length > 1 ? { readers, value: runtimeId, pick: setPickedRuntime } : null,
    run,
    active,
    job,
    result,
    start,
    startWords,
    cancelRun,
    leaveRun,
    retryAdd,
    addTo,
    addExisting,
    token,
  };
}
