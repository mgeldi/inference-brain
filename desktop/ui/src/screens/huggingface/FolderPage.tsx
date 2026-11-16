// The page of a repository that is one released model folder (Edge0's): what the one button does, said
// above it, and the button. The size in files and GB, where it comes from, the fit verdict (measured for
// the shipped repository, worked out from the file sizes for the others), the engine (installed, or set up
// first: on Linux it is built on this PC, which takes minutes), how every file is checked, the free disk
// space, and, when the setup cannot start, the reason in place of the promise. "Likely does not fit" does
// not switch the button off: the box "Download it anyway" does. The window decides nothing the library
// decides: the plan of the setup judges all of it again when the button is pressed.
import { Download, Hammer, ShieldCheck, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';

import type { ModelFolder, RepoHit } from '../../api/huggingface';
import { useApi, useAppState } from '../../app/AppContext';
import { cn } from '../../lib/cn';
import { setupUnderway } from '../../app/setupUnderway';
import type { FitTone } from '../../components/state/FitLabel';
import type { GlyphName } from '../../components/state/glyphs';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Icon } from '../../components/ui/Icon';
import { Tag } from '../../components/ui/Tag';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { engineLabel } from '../engines/words';
import { engineOf, folderOfferOf, type FolderOffer } from './folder';
import { repoFit } from './model';
import { useEnginePlan } from './useEnginePlan';
import type { HuggingFace } from './useHuggingFace';
import { bytesText, commitText, fitVerdict, folderBlockWords, folderSize, folderTag } from './words';

type FolderRepo = RepoHit & { readonly model_folder: ModelFolder };

/** The glyph of a verdict's tone: the one the fit label draws (a verdict of a folder is never `tight`). */
const VERDICT_GLYPH: Readonly<Record<FitTone, GlyphName>> = { good: 'ready', half: 'half', tight: 'none', no: 'failed', missing: 'none', idle: 'none' };

/** One line of what the button does: a glyph of its own, the sentence, and a quieter line under it. */
function Fact({ glyph, children, note }: { readonly glyph: ReactNode; readonly children: ReactNode; readonly note?: ReactNode }) {
  return (
    <li className="grid grid-cols-[16px_minmax(0,1fr)] items-start gap-x-2.5 gap-y-0.5">
      <span className="mt-0.5 flex h-4 items-center justify-center text-fg-2">{glyph}</span>
      <div className="min-w-0 text-fg-2 [overflow-wrap:anywhere]">{children}</div>
      {note === undefined ? null : <p className="col-start-2 m-0 max-w-[64ch] text-xs leading-[18px] text-fg-3">{note}</p>}
    </li>
  );
}

interface ViewProps {
  readonly repo: FolderRepo;
  readonly offer: FolderOffer;
  /** The person's word for a folder that does not fit this PC. */
  readonly consent: boolean;
  readonly onConsent: (consent: boolean) => void;
  readonly onStart: () => void;
  /**
   * The action row stays at the bottom of the panel's scroll area, so that the button is in view without
   * scrolling past the folder's facts (the sheet: its body scrolls and its footer holds only Close).
   */
  readonly pinned?: boolean;
  /** The words of a press the shell refused, shown with the button so that they are in view where it is. */
  readonly notice?: ReactNode;
}

/**
 * The pinned action row: opaque on the sheet's own surface, across the body's whole width (`-mx-5` and `-bottom-7`
 * undo the body's `px-5` and `pb-7`, which sticky positioning counts as room inside the scroll area), a hairline above.
 */
const PINNED_ROW = 'sticky -bottom-7 z-10 -mx-5 border-t border-line bg-panel px-5 py-3';

/**
 * The engine line. "Built from source, a few minutes" is said only where the engine's install plan is a build of
 * pinned source; a download says its size, and a plan not read yet (or one that cannot be) says no more than that the
 * engine is set up first.
 */
function engineWords(offer: FolderOffer, engine: string, i18n: I18n): string {
  const { t } = i18n;
  if (offer.engine === 'installed') return t('hf.folder.engineHere', { engine });
  const { plan } = offer;
  if (plan?.kind === 'build') return t('hf.folder.engineBuild', { engine });
  if (plan?.kind === 'download' && plan.bytes !== null) return t('hf.folder.engineDownload', { engine, size: bytesText(plan.bytes, i18n) });
  return t('hf.folder.engineMissing', { engine });
}

/** The page of a folder, from what the offer says; no state of its own, so that a test can read every state. */
export function FolderOfferView({ repo, offer, consent, onConsent, onStart, pinned = false, notice = null }: ViewProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const { model_folder: folder } = repo;
  const engine = engineLabel(i18n, folder.engine);
  const verdict = fitVerdict(repoFit(repo, null, null), i18n);
  const { block } = offer;
  const reason = block === null ? null : folderBlockWords(block, offer, i18n, engine);
  const held = offer.needsConsent && !consent;
  const all = offer.remaining === 0;
  return (
    <>
      <section aria-labelledby="hf-folder" className="grid gap-3.5">
        <h4 id="hf-folder" className="m-0 text-sm font-semibold">
          {t('hf.folder.title')}
        </h4>
        <p className="m-0 flex items-center gap-2 tabular-nums">
          <Tag>{folderTag(folder, i18n)}</Tag>
          <span>{folderSize(folder, i18n)}</span>
        </p>
        <ul className="m-0 grid list-none gap-2.5 p-0">
          <Fact glyph={<Icon icon={Download} />} {...(offer.here > 0 ? { note: t('hf.folder.here', { size: bytesText(offer.here, i18n) }) } : {})}>
            {t('hf.folder.source', { repo: repo.repo })}
          </Fact>
          <Fact glyph={<StateGlyph name={VERDICT_GLYPH[verdict.tone]} />} note={verdict.detail}>
            <span className={verdict.tone === 'no' ? 'text-bad-fg' : undefined}>{verdict.label}</span>
          </Fact>
          <Fact glyph={offer.engine === 'installed' ? <StateGlyph name="ready" /> : <Icon icon={offer.plan?.kind === 'build' ? Hammer : Download} />}>{engineWords(offer, engine, i18n)}</Fact>
          {offer.revision === null ? null : <Fact glyph={<Icon icon={ShieldCheck} />}>{t('hf.folder.checked', { commit: commitText(offer.revision) })}</Fact>}
        </ul>
      </section>
      {/*
        What the button does, what stops it, the word that releases it and the button itself: one group, and a sibling
        of the section above so that, pinned, it stays in view for the whole of the page it belongs to.
      */}
      <div className={cn('grid gap-3.5', pinned && PINNED_ROW)}>
        <p id="hf-folder-what" className="m-0 max-w-[64ch] text-fg-2">
          {t('hf.folder.what', { files: format.number(folder.files), engine })}
        </p>
        {reason === null ? null : (
          <p id="hf-folder-block" role="status" className="m-0 flex items-start gap-1.5 text-xs leading-[18px] text-warn-fg">
            <Icon icon={TriangleAlert} size={14} className="mt-0.5 text-warn" />
            <span className="min-w-0">{reason}</span>
          </p>
        )}
        {block === null && offer.needsConsent ? (
          <Checkbox
            checked={consent}
            onCheckedChange={(next) => {
              onConsent(next === true);
            }}
            label={t('hf.large.confirm')}
            className="text-xs"
          />
        ) : null}
        {notice}
        <div className="flex flex-wrap items-center gap-2.5">
          <Button variant="primary" icon={Download} disabled={block !== null || held} aria-describedby={block === null ? 'hf-folder-what' : 'hf-folder-block'} onClick={onStart}>
            {all ? t('hf.folder.buttonHere') : t('hf.folder.button', { size: bytesText(offer.remaining, i18n) })}
          </Button>
        </div>
      </div>
    </>
  );
}

/** The page of a folder in the panel: the offer made from this PC's engines and jobs, and the press that asks for the setup. */
export function FolderPage({ repo, hf, pinned = false, notice = null }: { readonly repo: FolderRepo; readonly hf: HuggingFace; readonly pinned?: boolean; readonly notice?: ReactNode }) {
  const api = useApi();
  const runtimes = useAppState((state) => state.product?.runtimes);
  const support = useAppState((state) => state.product?.support);
  const jobs = useAppState((state) => state.product?.jobs);
  const context = { runtimes: runtimes ?? [], support: support ?? [] };
  // how the engine gets here is read from its install plan, only while it is not installed
  const plan = useEnginePlan(engineOf(repo.model_folder, context).state === 'missing' ? repo.model_folder.engine : null);
  const offer = folderOfferOf(repo, repo.model_folder, { ...context, busy: setupUnderway(jobs ?? []) !== null, canSetUp: api.pairs !== undefined, plan });
  return <FolderOfferView repo={repo} offer={offer} consent={hf.largeConfirmed} onConsent={hf.confirmLarge} onStart={hf.start} pinned={pinned} notice={notice} />;
}
