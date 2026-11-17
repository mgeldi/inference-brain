// The wire shapes of the Hugging Face actions: what `SearchModels` answers and what
// `DownloadModel` ends with, as the job's `result`. The Rust half of each is named beside it:
// `SearchHits`, `RepoHit`, `HubFile`, `QuantFit` and `FileRole` of `src/product/service/hf/`
// (search.rs, files.rs), and the JSON `done` of `hf/publish.rs` for the download.
//
// The window never talks to the hub: it sends the two actions through `IbApi.dispatch` and reads
// the job's `result` with these schemas. The reader is tolerant the way `schemas.ts` is and repeats
// its private helpers: a key that is missing, or `null` where the Rust type has no `Option`, reads
// as its default; a key this build does not know is ignored; a file role this build does not know
// reads as `unknown` (which no download is offered for). A value of the wrong type is an error, and
// every reader of these documents goes through the schemas below.
//
// The one credential of the feature is `huggingface-token` (`TOKEN_CREDENTIAL` of hf.rs): stored
// through the `store_credential` action like every other, read only by the Rust side.
import { z } from 'zod';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const count = z
  .number()
  .nullish()
  .transform((value) => value ?? 0);
const flag = z
  .boolean()
  .nullish()
  .transform((value) => value ?? false);

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** A closed set of words: any other word is `unknown`. */
function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

/** `FileRole` of files.rs: what a GGUF file of a repository is, as far as its name says. */
export const FILE_ROLES = ['model', 'shard', 'projector', 'importance_matrix', 'helper'] as const;

/** The name of the credential the hub client reads (`TOKEN_CREDENTIAL`). */
export const HF_TOKEN_CREDENTIAL = 'huggingface-token';

/** One part of a model split over several files (`parts` of `HubFile`): a file of its own. */
export const HubPartSchema = z.object({
  path: z.string(),
  bytes: count,
  sha256: maybe(z.string()),
});

/** `HubFile` of files.rs: one file of a repository. */
export const HubFileSchema = z.object({
  /** The path inside the repository, exactly as the hub names it. */
  path: z.string(),
  /** The quantisation its name states (`Q4_K_M`), when it states one. */
  quant: maybe(z.string()),
  role: word(FILE_ROLES),
  /** Its published size in bytes; for a split model, the sum of its parts. */
  bytes: count,
  /** The SHA-256 the hub publishes for it; `null` when it publishes none (then it is not downloaded). */
  sha256: maybe(z.string()),
  /**
   * A model split over several files (`hf/splits.rs`): every part in order, the entry's own path being
   * the first part's. A download fetches every part, the first one last with the row.
   */
  parts: list(HubPartSchema),
});

/** `QuantFit` of files.rs: the file this machine's memory fits, with the words that say why. */
export const QuantFitSchema = z.object({
  chosen: maybe(HubFileSchema),
  /** The English explanation for older clients. */
  reason: text,
  budget: maybe(z.object({ gpu: maybe(z.string()), bytes: count })),
  reserve_bytes: maybe(count),
});

/** `FolderSetup` of `pairs/folder_setup.rs`: the shipped setup entry that sets up a repository's model folder. */
export const FolderSetupSchema = z.object({
  /** The entry's id (`edge0-145b-q3k`). */
  pair: text,
  /** The label the setup shows it under (`Edge0 145B Q3_K`). */
  label: text,
  /** Whether the entry's own figures place it on this PC; `null` when the PC states no memory to judge by. */
  runs: maybe(z.boolean()),
});

/** What a folder's fit verdict rests on: the shipped entry's own figures (`measured`) or the rule worked out from the listing's file sizes (`estimated`). */
export const FOLDER_FIT_BASES = ['measured', 'estimated'] as const;

/** `fit` of `ModelFolder`: whether the folder runs on this PC (`null`: the PC states no memory to judge by), and the basis of the verdict. */
export const FolderFitSchema = z.object({
  runs: maybe(z.boolean()),
  basis: word(FOLDER_FIT_BASES),
});

/** The codes of `block` of `ModelFolder`: what stops the folder before any byte is asked for. */
export const FOLDER_BLOCKS = ['no_commit', 'incomplete'] as const;

/** `block` of `ModelFolder`: the hub names no commit for the repository, or the folder lacks `file`, which the engine needs. */
export const FolderBlockSchema = z.object({
  code: word(FOLDER_BLOCKS),
  /** The first file the folder lacks (`incomplete`); empty for any other code. */
  file: text,
});

/**
 * `ModelFolder` of `hf/model_folder.rs`: the repository is one released model folder (Edge0's), not a
 * set of quants. It lists no file; `bytes` is the folder's size, `files` the count of files its
 * download takes, `setup` the shipped entry for this very repository (`null` where none sets it up).
 * The rest is what the download from the tab needs to say before it starts: `revision`, the commit of
 * the listing, which the setup is asked to download (`null`: the hub names none); `fit`, the verdict
 * before the download; `here_bytes`, the bytes of the folder's files that are whole in the models
 * folder already; `need_bytes`, what the download still has to bring down (the whole files and the
 * partials an interrupted download left staged both taken off), which the plan's disk check reads;
 * `free_bytes`, the free space of the models disk; `block`, what stops the download; `vision`, the folder
 * holds a picture reader.
 */
export const ModelFolderSchema = z.object({
  /** The engine that runs it (`edge0`). */
  engine: text,
  files: count,
  bytes: count,
  setup: maybe(FolderSetupSchema),
  revision: maybe(z.string()),
  /** Absent in an older shell's answer: the shipped entry's own `setup.runs` then stands, `measured`. */
  fit: maybe(FolderFitSchema),
  here_bytes: count,
  /** Absent in an older shell's answer: the window then takes the folder less what is whole (`remainingOf`). */
  need_bytes: maybe(z.number()),
  free_bytes: maybe(z.number()),
  block: maybe(FolderBlockSchema),
  /**
   * The folder holds a picture reader (an `mmproj` file among its files), so the model reads images once
   * the engine has its reader program. Absent in an older shell's answer: the folder then says nothing of it.
   */
  vision: flag,
});

/** `RepoHit` of search.rs: one repository of a search. */
export const RepoHitSchema = z.object({
  /** `owner/name`. */
  repo: z.string(),
  downloads: count,
  likes: count,
  /** Serving its files asks for an account that was given access. */
  gated: flag,
  /** The licence its card records, in the author's word; `null` when none is recorded. */
  licence: maybe(z.string()),
  /** Its GGUF files, smallest first. Empty when the repository would not answer (`note`). */
  files: list(HubFileSchema),
  fit: maybe(QuantFitSchema),
  /** The repository is a released model folder: it lists no file and no quant (`ModelFolderSchema`). */
  model_folder: maybe(ModelFolderSchema),
  /** What the hub said when the repository would not answer. */
  note: maybe(z.string()),
  /** The hub's task when it is not text (`text-to-speech`): no engine here chats with it. */
  task: maybe(z.string()),
  /** The architecture the hub read from its GGUF header (`qwen4exp`); `null` when it states none. */
  architecture: maybe(z.string()),
});

/** `SearchHits` of search.rs: a whole search answer. */
export const SearchHitsSchema = z.object({
  query: text,
  repos: list(RepoHitSchema),
  token_credential: text,
  /** What to say about the token when the keyring could not be read. */
  token_note: maybe(z.string()),
});

/** The row a download added to the catalog (`added` of `hf/register.rs`): the key it took and the name it shows. */
export const AddedRowSchema = z.object({ key: z.string(), name: text });

/**
 * The result of a finished `DownloadModel` job: the verified file and where it is. A download that was
 * asked to add the row ends with `added` (the row it wrote) or with `add_error` (why it could not: the
 * file is in the models folder all the same); one that was not asked states neither.
 */
export const DownloadResultSchema = z.object({
  repo: z.string(),
  file: z.string(),
  /** Where the file is, in the product's models folder. */
  path: z.string(),
  bytes: count,
  /** The digest the hub published, which the file was verified against. */
  sha256: z.string(),
  licence: text,
  added: maybe(AddedRowSchema),
  add_error: maybe(z.string()),
  /** The code of the refusal behind `add_error` where it has one (`strata_cannot_pack`); absent otherwise. */
  add_error_code: z.string().optional(),
  /**
   * What became of the picture reader beside the row the download added: `on` (fetched with it), `off`
   * (it does not fit easily) or `failed` (`vision_error` says why). Absent when nothing was decided:
   * the model reads no images, or no row was added.
   */
  vision: z
    .enum(['on', 'off', 'failed'])
    .nullish()
    .catch(null)
    .transform((value) => value ?? null),
  vision_error: maybe(z.string()),
});

export type HubFile = z.output<typeof HubFileSchema>;
export type QuantFit = z.output<typeof QuantFitSchema>;
export type RepoHit = z.output<typeof RepoHitSchema>;
export type ModelFolder = z.output<typeof ModelFolderSchema>;
export type FolderFit = z.output<typeof FolderFitSchema>;
export type FolderBlock = z.output<typeof FolderBlockSchema>;
export type SearchHits = z.output<typeof SearchHitsSchema>;
export type DownloadResult = z.output<typeof DownloadResultSchema>;
export type AddedRow = z.output<typeof AddedRowSchema>;
