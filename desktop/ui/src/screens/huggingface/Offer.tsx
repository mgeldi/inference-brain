// The one action of an open repository, in two parts that can sit apart: the button that starts the
// download (it names what it costs, the size) and the sentence beside it (what happens, or, when the
// button is off, why). The sheet puts them in its footer, the wizard under the file list; both read
// the same rules, so a download that cannot start is off in the same words in both.
import { Download, TriangleAlert } from 'lucide-react';

import type { RepoHit } from '../../api/huggingface';
import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import { BLOCK_KEY, blockOf, fileOf, isModelFolder, strataInklingFile, strataUnknown, tooLarge, type Block } from './model';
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
  return { repo: open, inkling: (hf.engine === 'strata' || file?.path.endsWith('.strata') === true) && strataInklingFile(file), block: blockOf(open, file, hf.hasEngine, hf.engine, hf.review), choose: file === null, size: file?.bytes ?? null, large: file !== null && tooLarge(open, file) };
}

/** The sentence beside the button: why it is off, or what pressing it does; for a file larger than
 *  this PC holds, the warning and the box that says "download it anyway". */
export function OfferSummary({ hf, id }: { readonly hf: HuggingFace; readonly id: string }) {
  const { t, dynamic } = useI18n();
  const offer = offerOf(hf);
  if (offer === null) return null;
  const reason = offer.block === 'noEngine' && hf.missingRelease ? t('hf.search.needRelease', { engine: hf.missingRelease }) : offer.block !== null ? dynamic(BLOCK_KEY[offer.block], { architecture: offer.repo.architecture ?? '' }) : offer.choose ? t('hf.download.chooseFirst') : null;
  // For Strata the hub states no architecture: the download is not refused, and the sentence says the file decides.
  const unknown = reason === null && !offer.inkling && strataUnknown(offer.repo, hf.engine);
  const warn = offer.block !== null || (reason === null && (offer.large || unknown));
  return (
    <div id={id} className="grid min-w-0 gap-1.5">
      <p className="m-0 flex min-w-0 items-start gap-1.5 text-xs leading-[18px] text-fg-2">
        {warn ? <Icon icon={TriangleAlert} size={14} className="mt-0.5 text-warn" /> : null}
        <span className="min-w-0">{reason ?? (offer.large ? t('hf.large.warning') : unknown ? t('hf.download.strataUnknown') : t('hf.download.what'))}</span>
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
