// Adopting an engine that is already on the PC: which engine, where it is, which version it reads as.
// The person picks the engine's FOLDER and the library finds the server program in it and reads its
// version (`api.locate`, `useLocate.ts`, `AdoptFolder.tsx`); Version and Name arrive filled in and can
// be changed. The name starts as the engine's own name. A version nobody could find is no obstacle: the
// field says so and may stay empty, and the engine is adopted with a version that is unknown. Choosing
// the program file itself stays possible, for a program the folder does not hold.
// A shell that cannot look in a folder (an older one) gets the program file's path to type or pick.
// The registration that goes to `adopt_runtime` is only a record: the product service checks that the
// file is there, leaves it where it is and never deletes it, and the dialog says so before it asks.
import { File, FolderOpen } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';

import type { RuntimeRegistration } from '../../api';
import type { RuntimeCandidate } from '../../api/locate';
import { useApi, useAppState } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { Field, FieldMessage, Input } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { Select, type SelectEntry } from '../../components/ui/Select';
import { useI18n } from '../../i18n/react';
import { AdoptFolder, asksForFolder } from './AdoptFolder';
import type { Outcome } from './jobs';
import { FAMILIES, type FamilyId } from './model';
import { useLocator } from './useLocate';
import { backendName } from './words';

/** The engines that can be adopted: every backend of every family the product knows here. */
export interface AdoptTarget {
  readonly backend: string;
  readonly family: FamilyId;
}

interface AdoptDialogProps {
  readonly targets: readonly AdoptTarget[];
  /** The engine the dialog starts on. */
  readonly backend: string | null;
  /** The program file the dialog starts with (the setup offers the one it found); the person can change it. */
  readonly initialProgram?: string;
  /** What this release pins for the engine, shown in the empty version field; `null` when the facts name none. */
  readonly pinnedVersion: (backend: string) => string | null;
  readonly onAdopt: (registration: RuntimeRegistration) => Promise<Outcome>;
  readonly onClose: () => void;
  readonly onCloseAutoFocus: (event: Event) => void;
}

const SAFE = /^[A-Za-z0-9._-]+$/;

/** What a folder is called, in the characters an id may have; empty when it says nothing the engine's name does not. */
export function slugOf(folder: string | null, backend: string): string {
  const last = (folder ?? '').split(/[\\/]/).filter((part) => part !== '').pop() ?? '';
  const slug = last.replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^[-.]+|[-.]+$/g, '');
  return slug.toLowerCase() === backend ? '' : slug;
}

/**
 * The folder the id's slug is read from: the picked folder, else the runtime directory the library
 * derived for the program, else the program's own folder. A folder whose own name starts with a dot
 * (a `.venv`) says nothing about the engine, so its parent is read instead: a picked `x/.venv/bin/vllm`
 * (runtime directory `x/.venv`) slugs `x`, and a bare environment `/opt/ft-env` slugs `ft-env`.
 */
export function slugFolderOf(folder: string | null, program: string, runtimeDir: string | null): string | null {
  const from = folder ?? runtimeDir ?? folderOf(program);
  return from === null ? null : outOfHidden(from);
}

/**
 * The id a registration gets, one that no other runtime holds: the engine and the version, or, for a version
 * nobody found, the engine and what the folder is called (`ninfer-gsq`); a counter when that is taken too.
 * `taken` are the ids of the registered and the configured runtimes with their programs: an id held for this
 * very program is this adoption again. A second adoption never replaces the first.
 */
export function runtimeIdOf(backend: string, version: string, slug: string, program: string, taken: ReadonlyMap<string, string>): string {
  const free = (id: string): boolean => !taken.has(id) || taken.get(id) === program;
  const base = version !== '' ? `${backend}-${version}` : slug === '' ? `${backend}-unknown` : slug.startsWith(`${backend}-`) ? slug : `${backend}-${slug}`;
  if (free(base)) return base;
  if (version !== '' && slug !== '' && free(`${base}-${slug}`)) return `${base}-${slug}`;
  for (let count = 2; ; count += 1) {
    if (free(`${base}-${String(count)}`)) return `${base}-${String(count)}`;
  }
}

/** The folder that holds `program`, when the path says one; adoption needs no folder. */
function folderOf(program: string): string | null {
  const cut = Math.max(program.lastIndexOf('/'), program.lastIndexOf('\\'));
  return cut > 0 ? program.slice(0, cut) : null;
}

/** `folder` without a trailing folder whose name starts with a dot: `/opt/x/.venv` is read as `/opt/x`. */
function outOfHidden(folder: string): string {
  const trimmed = folder.replace(/[\\/]+$/, '');
  const cut = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
  return cut > 0 && trimmed.slice(cut + 1).startsWith('.') ? trimmed.slice(0, cut) : folder;
}

/** What the person chose to adopt: the program, the folder the registration keeps with it, and whether the library read its version. */
interface Chosen {
  readonly program: string;
  readonly runtimeDir: string | null;
  readonly versionRead: boolean;
}

const NOTHING: Chosen = { program: '', runtimeDir: null, versionRead: false };

function chosenFrom(candidate: RuntimeCandidate | undefined): Chosen {
  if (candidate === undefined) return NOTHING;
  return { program: candidate.program, runtimeDir: candidate.runtime_dir === '' ? null : candidate.runtime_dir, versionRead: candidate.version !== null };
}

export function AdoptDialog({ targets, backend, initialProgram = '', pinnedVersion, onAdopt, onClose, onCloseAutoFocus }: AdoptDialogProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const registered = useAppState((state) => state.product?.runtimes);
  const [engine, setEngine] = useState(backend ?? targets[0]?.backend ?? '');
  const [folder, setFolder] = useState<string | null>(null);
  const [chosen, setChosen] = useState<Chosen>({ ...NOTHING, program: initialProgram });
  const [choice, setChoice] = useState(0);
  const [version, setVersion] = useState('');
  /** What the person typed as the name; `null` while they have not, so that the name follows the engine chosen. */
  const [typedName, setTypedName] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [asked, setAsked] = useState(false);
  const mounted = useRef(true);
  /** The person typed a version since the last pick: what the library reads must not overwrite it. */
  const typedVersion = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const target = targets.find((entry) => entry.backend === engine);
  const missingProgram = chosen.program.trim() === '';
  // An empty version is allowed (it is stored as unknown); one that is typed has to be a name an id may carry.
  const versionProblem = version.trim() === '' || SAFE.test(version.trim()) ? null : t('engines.adopt.badVersion');
  const engineName = target === undefined ? '' : backendName(i18n, target.backend, target.family);
  const name = typedName ?? engineName;
  const entries: SelectEntry[] = FAMILIES.flatMap((family) =>
    targets
      .filter((entry) => entry.family === family.id)
      .map((entry) => ({ value: entry.backend, label: backendName(i18n, entry.backend, family.id) })),
  );

  /** Takes the first program of an answer (or none) as what is to be adopted, with its version. */
  const take = (candidate: RuntimeCandidate | undefined, overwriteVersion: boolean): void => {
    setChosen(chosenFrom(candidate));
    if (overwriteVersion || !typedVersion.current) setVersion(candidate?.version ?? '');
  };

  // A look that was held back for the background service runs again by itself when the service is known
  // differently; the program the person has chosen stays, and a version they typed is kept.
  const locator = useLocator((answer) => {
    take(answer.candidates[choice] ?? answer.candidates[0], false);
  });

  /** Looks at `path` for the program of `forEngine`; what it finds replaces what was chosen, and a look that finds nothing leaves nothing chosen. */
  const look = async (forEngine: string, path: string): Promise<void> => {
    setChosen(NOTHING);
    setChoice(0);
    const answer = await locator.run(forEngine, path);
    if (answer === null || !mounted.current) return;
    take(answer.candidates[0], false);
  };

  // The setup offers a program it found: the library reads its version while the dialog opens. A
  // version the person types before the answer comes is kept.
  const first = useRef({ engine, program: initialProgram });
  const { available, run } = locator;
  useEffect(() => {
    const { engine: startEngine, program: startProgram } = first.current;
    if (startProgram === '' || !available) return;
    void run(startEngine, startProgram).then((answer) => {
      const candidate = answer?.candidates[0];
      if (candidate === undefined || !mounted.current) return;
      setChosen(chosenFrom(candidate));
      if (!typedVersion.current) setVersion(candidate.version ?? '');
    });
  }, [available, run]);

  /** The native picker; a cancelled picker (or one that fails) changes nothing. */
  const pick = async (kind: 'file' | 'folder'): Promise<string | null> => {
    const path = await api.pickPath(kind).catch(() => null);
    return path === null || !mounted.current ? null : path;
  };

  const chooseFolder = async (): Promise<void> => {
    const path = await pick('folder');
    if (path === null) return;
    typedVersion.current = false;
    setFolder(path);
    await look(engine, path);
  };

  const chooseFile = async (): Promise<void> => {
    const path = await pick('file');
    if (path === null) return;
    typedVersion.current = false;
    setFolder(null);
    if (locator.available) await look(engine, path);
    else setChosen({ ...NOTHING, program: path });
  };

  const changeEngine = (next: string): void => {
    setEngine(next);
    // The folder (or file) already chosen is looked at again for the other engine's program.
    const again = folder ?? (chosen.program === '' ? null : chosen.program);
    if (locator.available && again !== null) {
      typedVersion.current = false;
      void look(next, again);
    }
  };

  const choose = (index: number): void => {
    setChoice(index);
    typedVersion.current = false;
    take(locator.look.kind === 'done' ? locator.look.found.candidates[index] : undefined, true);
  };

  const submit = (): void => {
    setAsked(true);
    if (target === undefined || missingProgram || versionProblem !== null) return;
    const trimmed = version.trim();
    const program = chosen.program.trim();
    const registration: RuntimeRegistration = {
      id: runtimeIdOf(
        target.backend,
        trimmed,
        slugOf(slugFolderOf(folder, program, chosen.runtimeDir), target.backend),
        program,
        new Map((registered ?? []).map((runtime) => [runtime.id, runtime.program])),
      ),
      backend: target.backend,
      label: name.trim() === '' ? engineName : name.trim(),
      version: trimmed,
      program,
      runtime_dir: chosen.runtimeDir ?? folderOf(program),
      ownership: 'adopted',
      source: null,
      integrity: null,
      previous: [],
    };
    setBusy(true);
    setFailure(null);
    void onAdopt(registration).then((outcome) => {
      setBusy(false);
      if (outcome.ok) onClose();
      else setFailure(outcome.words);
    });
  };

  const looking = locator.look.kind === 'looking';
  // The rows the two fields share: label, hint, input, and the message when Version has one.
  const versionMessage = asked ? (versionProblem ?? undefined) : undefined;
  const fieldRows = versionMessage === undefined ? 'row-span-3 grid-rows-subgrid' : 'row-span-4 grid-rows-subgrid';
  // What the hint under Version says: where the number came from, or why nothing gave one.
  const held = locator.look.kind === 'done' ? locator.look.found.version_held : null;
  const versionHint =
    !locator.available || chosen.program === ''
      ? t('engines.adopt.versionHint')
      : chosen.versionRead && version !== ''
        ? t('engines.adopt.versionRead')
        : version !== ''
          ? t('engines.adopt.versionHint')
          : held === 'model'
            ? t('engines.adopt.versionHeld')
            : held === 'waiting'
              ? t('engines.adopt.versionWaiting')
              : t('engines.adopt.versionNotFound');
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent
        title={t('engines.adopt.title')}
        description={t('engines.adopt.intro')}
        closeLabel={t('engines.adopt.closeLabel')}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <form
          noValidate
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          <DialogBody>
            <Field label={t('engines.adopt.engine')}>
              {(control) => <Select id={control.id} label={t('engines.adopt.engine')} entries={entries} value={engine} onValueChange={changeEngine} className="w-full" />}
            </Field>
            {locator.available ? (
              <AdoptFolder
                look={locator.look}
                folder={folder}
                engine={target === undefined ? engine : backendName(i18n, target.backend, target.family)}
                program={chosen.program}
                choice={choice}
                busy={busy}
                missing={asksForFolder({ asked, missingProgram, looking, folder })}
                onChooseFolder={() => {
                  void chooseFolder();
                }}
                onChooseFile={() => {
                  void chooseFile();
                }}
                onChoose={choose}
              />
            ) : (
              <Field
                label={t('engines.adopt.program')}
                hint={t('engines.adopt.programHint')}
                tone={asked && missingProgram ? 'error' : 'neutral'}
                message={asked && missingProgram ? t('engines.adopt.needProgram') : undefined}
              >
                {(control) => (
                  <>
                    <Input
                      {...control}
                      mono
                      value={chosen.program}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => {
                        setChosen({ ...NOTHING, program: event.target.value });
                      }}
                    />
                    <div className="flex flex-wrap gap-1.5">
                      <Button
                        size="sm"
                        icon={File}
                        disabled={busy}
                        onClick={() => {
                          void chooseFile();
                        }}
                      >
                        {t('engines.adopt.chooseFile')}
                      </Button>
                    </div>
                  </>
                )}
              </Field>
            )}
            {/* One grid for both fields, its rows shared (a subgrid): a hint that wraps to two or three lines pushes both inputs down together. */}
            <div className="grid grid-cols-2 gap-x-4 max-[639px]:grid-cols-1 max-[639px]:gap-y-4">
              <Field
                className={fieldRows}
                label={t('engines.adopt.version')}
                hint={versionHint}
                tone={asked && versionProblem !== null ? 'error' : 'neutral'}
                message={versionMessage}
              >
                {(control) => (
                  <Input
                    {...control}
                    mono
                    value={version}
                    placeholder={pinnedVersion(engine) ?? undefined}
                    autoComplete="off"
                    onChange={(event) => {
                      typedVersion.current = true;
                      setVersion(event.target.value);
                    }}
                  />
                )}
              </Field>
              <Field className={fieldRows} label={t('engines.adopt.name')} hint={t('engines.adopt.nameHint')}>
                {(control) => (
                  <Input
                    {...control}
                    value={name}
                    autoComplete="off"
                    onChange={(event) => {
                      setTypedName(event.target.value);
                    }}
                  />
                )}
              </Field>
            </div>
            {failure === null ? null : (
              <FieldMessage tone="error">{t('engines.adopt.failed', { words: failure === '' ? t('engines.toast.failed') : failure })}</FieldMessage>
            )}
          </DialogBody>
          <DialogFooter
            summary={
              <span className="inline-flex items-center gap-1.5">
                <Icon icon={FolderOpen} size={14} />
                {t('engines.adopt.nothingCopied')}
              </span>
            }
          >
            <DialogClose asChild>
              <Button variant="ghost" disabled={busy}>
                {t('engines.adopt.cancel')}
              </Button>
            </DialogClose>
            <Button type="submit" variant="primary" busy={busy} disabled={busy || looking || target === undefined}>
              {busy ? t('engines.adopt.busy') : t('engines.adopt.submit')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
