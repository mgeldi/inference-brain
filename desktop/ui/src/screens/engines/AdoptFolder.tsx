// The folder part of the adopt dialog: the person picks the engine's folder and the library finds the
// server program in it. This draws what the look found (`useLocate.ts`): the program in a read-only
// field when there is one, a short list to choose from when there are several, and the name of the
// file that was expected when there is none. Choosing the file itself stays one press away, for a
// program the folder does not hold or one that is called something else.
import { File, FolderOpen } from 'lucide-react';
import { useId } from 'react';

import { OptionCard, OptionGroup } from '../../components/domain/OptionCard';
import { Button } from '../../components/ui/Button';
import { Field, FieldMessage, Input } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { StateGlyph } from '../../components/state/StateGlyph';
import { useI18n } from '../../i18n/react';
import { shownBelow, type Look } from './useLocate';

interface AdoptFolderProps {
  readonly look: Look;
  /** The folder that was picked; `null` before one was, and after a file was picked instead. */
  readonly folder: string | null;
  /** The name of the engine, for the sentence that says no program was found. */
  readonly engine: string;
  /** The program the registration would name; empty when none is chosen. */
  readonly program: string;
  /** Which of several programs is chosen. */
  readonly choice: number;
  readonly busy: boolean;
  /** The person asked to adopt and no program is chosen. */
  readonly missing: boolean;
  readonly onChooseFolder: () => void;
  readonly onChooseFile: () => void;
  readonly onChoose: (index: number) => void;
}

/** The sentence under a look that did not end in a program: working, failed, or nothing in the folder. */
function Verdict({ look, engine }: { readonly look: Look; readonly engine: string }) {
  const { t } = useI18n();
  if (look.kind === 'looking') {
    return (
      <p role="status" className="m-0 flex items-center gap-2 text-xs text-fg-3">
        <StateGlyph name="loading" size={12} color="current" />
        {t('engines.adopt.looking')}
      </p>
    );
  }
  if (look.kind === 'failed') return <FieldMessage tone="error">{t('engines.adopt.lookFailed')}</FieldMessage>;
  if (look.kind !== 'done' || look.found.candidates.length > 0) return null;
  const { found } = look;
  if (found.cut) return <FieldMessage tone="warn">{t('engines.adopt.cut')}</FieldMessage>;
  const names = found.expected.join(' / ');
  if (found.blocked) {
    if (found.outside_environment) {
      return <Refused path={found.path}>{t('engines.adopt.outsideEnvironment')}</Refused>;
    }
    return found.picked === 'file' ? (
      <Refused path={found.path}>{t('engines.adopt.blockedFile')}</Refused>
    ) : (
      <FieldMessage tone="warn">{t('engines.adopt.blockedFolder', { names })}</FieldMessage>
    );
  }
  return <FieldMessage tone="warn">{found.expects === 'environment' ? t('engines.adopt.noneEnvironment', { engine }) : t('engines.adopt.none', { engine, names })}</FieldMessage>;
}

/** The file the person picked and the library left out, with the reason under it: the field of the program is gone, so the path is shown here. */
function Refused({ path, children }: { readonly path: string; readonly children: string }) {
  return (
    <>
      <span className="flex min-w-0 items-center gap-1.5 text-fg-2">
        <Icon icon={File} size={14} className="shrink-0 text-fg-3" />
        <span className="min-w-0 truncate font-mono text-code" title={path}>
          {path}
        </span>
      </span>
      <FieldMessage tone="warn">{children}</FieldMessage>
    </>
  );
}

/**
 * Whether the folder field says "choose the engine's folder": after "Adopt" was pressed with no program
 * found and nothing being looked for, and only while no folder is chosen. With a folder chosen the
 * warning under the field says why it holds no engine (a red "choose the folder" beside a chosen
 * folder read as a contradiction, 2026-11-14).
 */
export function asksForFolder(args: { readonly asked: boolean; readonly missingProgram: boolean; readonly looking: boolean; readonly folder: string | null }): boolean {
  return args.asked && args.missingProgram && !args.looking && args.folder === null;
}

export function AdoptFolder({ look, folder, engine, program, choice, busy, missing, onChooseFolder, onChooseFile, onChoose }: AdoptFolderProps) {
  const { t, tn } = useI18n();
  const id = useId();
  const found = look.kind === 'done' ? look.found : null;
  const several = found !== null && found.candidates.length > 1;
  // The programs are shown below the folder the library searched: the picked one after its links.
  const root = found !== null && found.picked === 'folder' ? found.path : folder;
  // A search that did not reach the end of the folder says what it found, and that the rest was not looked at.
  const first = found?.candidates[0];
  const cutFound =
    found !== null && found.cut && first !== undefined
      ? tn('engines.adopt.cutFound', found.candidates.length, { program: root === null ? first.program : shownBelow(first.program, root) })
      : null;
  return (
    <>
      <div role="group" aria-labelledby={`${id}-label`} className="grid min-w-0 gap-1.5">
        <span id={`${id}-label`} className="font-medium">
          {t('engines.adopt.folder')}
        </span>
        <span id={`${id}-hint`} className="-mt-0.5 text-xs text-fg-3">
          {t('engines.adopt.folderHint')}
        </span>
        <div className="flex min-w-0 items-center gap-2.5">
          <Button
            icon={FolderOpen}
            disabled={busy}
            aria-describedby={`${id}-hint${missing ? ` ${id}-message` : ''}`}
            onClick={onChooseFolder}
          >
            {folder === null ? t('engines.adopt.chooseFolder') : t('engines.adopt.chooseOtherFolder')}
          </Button>
          {folder === null ? null : (
            <span className="min-w-0 truncate font-mono text-code text-fg-2" title={folder}>
              {folder}
            </span>
          )}
        </div>
        {missing ? (
          <FieldMessage id={`${id}-message`} tone="error">
            {t('engines.adopt.needFolder')}
          </FieldMessage>
        ) : null}
      </div>
      <div className="grid gap-2" aria-live="polite">
        {several ? (
          <div className="grid gap-2">
            <span className="font-medium">{t('engines.adopt.several')}</span>
            <OptionGroup
              label={t('engines.adopt.several')}
              value={String(choice)}
              onValueChange={(value) => {
                onChoose(Number(value));
              }}
            >
              {found.candidates.map((candidate, index) => (
                <OptionCard
                  key={candidate.program}
                  value={String(index)}
                  title={root === null ? candidate.program : shownBelow(candidate.program, root)}
                  aside={candidate.version ?? undefined}
                />
              ))}
            </OptionGroup>
            {found.more ? <Note>{t('engines.adopt.more')}</Note> : null}
          </div>
        ) : program === '' ? null : (
          <Field label={t('engines.adopt.program')}>{(control) => <Input {...control} mono readOnly value={program} />}</Field>
        )}
        <Verdict look={look} engine={engine} />
        {cutFound === null ? null : <Note>{cutFound}</Note>}
      </div>
      <div>
        <Button size="sm" variant="ghost" icon={File} disabled={busy} onClick={onChooseFile}>
          {t('engines.adopt.chooseFileInstead')}
        </Button>
      </div>
    </>
  );
}
