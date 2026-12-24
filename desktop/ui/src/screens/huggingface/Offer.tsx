// The one action of an open repository, in two parts that can sit apart: the button that starts the
// download (it names what it costs, the size) and the sentence beside it (what happens, or, when the
// button is off, why). The sheet puts them in its footer, the wizard under the file list; both read
// the same rules, so a download that cannot start is off in the same words in both.
import { Download, TriangleAlert } from 'lucide-react';
import { Link } from 'react-router';

import type { RepoHit } from '../../api/huggingface';
import { useAppState } from '../../app/AppContext';
import { ENGINES } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import { blockedWords } from '../engines/engineAccess';
import { engineLabel } from '../engines/words';
import { blockedEngine } from '../models/add/hits';
import { BLOCK_KEY, blockOf, fileOf, isModelFolder, engineDecides, strataInklingFile, tooLarge, type Block } from './model';
import type { HuggingFace } from './useHuggingFace';
import { bytesText } from './words';

interface Offer {
  readonly repo: RepoHit;
  /** What stops the download, if anything: a rule of the library or no engine to add the file to. */
  readonly block: Block | null;
  /** The file is not chosen yet. */
  readonly choose: boolean;
  readonly size: number | null;
  /** The chosen file is larger than the card and the system memory together. */
  readonly large: boolean;
  readonly inkling: boolean;
}

function offerOf(hf: HuggingFace): Offer | null {
  const { open } = hf;
  // A model folder has no file to pick: its one button, and the sentence above it, are the folder page's own (`FolderPage`).
  if (open === null || isModelFolder(open)) return null;
  const file = hf.chosen === null ? null : fileOf(open, hf.chosen);
  return { repo: open, inkling: (hf.engine === 'strata' || file?.path.endsWith('.strata') === true) && strataInklingFile(file), block: blockOf(open, file, hf.hasEngine), choose: file === null, size: file?.bytes ?? null, large: file !== null && tooLarge(open, file) };
}

/** Why no engine takes the file: it does not run on this PC, or it has to be installed or updated first. */
function NoEngine({ repo, missing }: { readonly repo: RepoHit; readonly missing: string | null }) {
  const i18n = useI18n();
  const { t } = i18n;
  const product = useAppState((state) => state.product);
  const blocked = product === null ? null : blockedEngine(repo, product);
  if (blocked !== null) return `${engineLabel(i18n, blocked.backend)} ${blockedWords(i18n, blocked.access)}`;
  return (
    <>
      {missing === null ? t('hf.block.noEngine') : t('hf.search.needRelease', { engine: missing })}
      <Link to={ENGINES.path} className="ml-1.5 rounded-sm font-medium text-fg underline">{t('addModel.openEngines')}</Link>
    </>
  );
}

/** The sentence beside the button: why it is off, or what pressing it does; for a file larger than
 *  this PC holds, the warning and the box that says "download it anyway". */
export function OfferSummary({ hf, id }: { readonly hf: HuggingFace; readonly id: string }) {
  const { t, dynamic } = useI18n();
  const offer = offerOf(hf);
  if (offer === null) return null;
  const reason = offer.block !== null ? dynamic(BLOCK_KEY[offer.block], {}) : offer.choose ? t('hf.download.chooseFirst') : null;
  const unknown = reason === null && !offer.inkling && engineDecides(offer.repo, hf.engine, hf.review);
  const warn = offer.block !== null || (reason === null && (offer.large || unknown));
  return (
    <div id={id} className="grid min-w-0 gap-1.5">
      <p className="m-0 flex min-w-0 items-start gap-1.5 text-xs leading-[18px] text-fg-2">
        {warn ? <Icon icon={TriangleAlert} size={14} className="mt-0.5 text-warn" /> : null}
        <span className="min-w-0">{offer.block === 'noEngine' ? <NoEngine repo={offer.repo} missing={hf.missingRelease ?? null} /> : reason ?? (offer.large ? t('hf.large.warning') : unknown ? t('hf.download.engineDecides') : t('hf.download.what'))}</span>
      </p>
      {reason === null && hf.review === 'matched' ? <p className="m-0 text-xs text-fg-2">{t('hf.download.matchedBuild')}</p> : null}
      {reason === null && hf.basaltVersion != null ? <p className="m-0 text-xs text-fg-2">{t('hf.download.basaltVersion', { version: hf.basaltVersion })}</p> : null}
      {reason === null && offer.inkling ? <p className="m-0 text-xs text-fg-2">{t('hf.download.strataInklingSetup')}</p> : null}
      {reason === null && offer.large ? (
        <Checkbox
          checked={hf.largeConfirmed}
          onCheckedChange={(next) => {
            hf.confirmLarge(next === true);
          }}
          label={t('hf.large.confirm')}
          className="text-xs"
        />
      ) : null}
    </div>
  );
}

/** The primary button: "Download 25.1 GB". */
export function OfferButton({ hf, describedBy, variant = 'primary' }: { readonly hf: HuggingFace; readonly describedBy: string; readonly variant?: 'primary' | 'secondary' }) {
  const i18n = useI18n();
  const { t } = i18n;
  const offer = offerOf(hf);
  if (offer === null) return null;
  return (
    <Button
      variant={variant}
      icon={Download}
      disabled={offer.block !== null || offer.choose || (offer.large && !hf.largeConfirmed)}
      aria-describedby={describedBy}
      onClick={hf.start}
    >
      {offer.size === null ? t('hf.download.button') : t('hf.download.buttonSize', { size: bytesText(offer.size, i18n) })}
    </Button>
  );
}

/** Both parts under the page itself, where no footer holds them (the wizard). */
export function InlineOffer({ hf }: { readonly hf: HuggingFace }) {
  return (
    <div className="grid gap-2.5 border-t border-line pt-4">
      <OfferSummary hf={hf} id="hf-offer" />
      <div className="flex flex-wrap items-center gap-2.5">
        <OfferButton hf={hf} describedBy="hf-offer" variant="secondary" />
      </div>
    </div>
  );
}
