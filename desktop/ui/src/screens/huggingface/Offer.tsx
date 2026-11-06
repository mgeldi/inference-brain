// The one action of an open repository, in two parts that can sit apart: the button that starts the
// download (it names what it costs, the size) and the sentence beside it (what happens, or, when the
// button is off, why). The sheet puts them in its footer, the wizard under the file list; both read
// the same rules, so a download that cannot start is off in the same words in both.
import { Download, TriangleAlert } from 'lucide-react';

import type { RepoHit } from '../../api/huggingface';
import { Button } from '../../components/ui/Button';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import { BLOCK_KEY, blockOf, fileOf, type Block } from './model';
import type { HuggingFace } from './useHuggingFace';
import { bytesText } from './words';

interface Offer {
  readonly repo: RepoHit;
  /** What stops the download, if anything: a rule of the library or no engine to add the file to. */
  readonly block: Block | null;
  /** The file is not chosen yet. */
  readonly choose: boolean;
  readonly size: number | null;
}

function offerOf(hf: HuggingFace): Offer | null {
  const { open } = hf;
  if (open === null) return null;
  const file = hf.chosen === null ? null : fileOf(open, hf.chosen);
  return { repo: open, block: blockOf(open, file, hf.hasEngine), choose: file === null, size: file?.bytes ?? null };
}

/** The sentence beside the button: why it is off, or what pressing it does. */
export function OfferSummary({ hf, id }: { readonly hf: HuggingFace; readonly id: string }) {
  const { t, dynamic } = useI18n();
  const offer = offerOf(hf);
  if (offer === null) return null;
  const reason = offer.block !== null ? dynamic(BLOCK_KEY[offer.block]) : offer.choose ? t('hf.download.chooseFirst') : null;
  return (
    <p id={id} className="m-0 flex min-w-0 items-start gap-1.5 text-xs leading-[18px] text-fg-2">
      {offer.block === null ? null : <Icon icon={TriangleAlert} size={14} className="mt-0.5 text-warn" />}
      <span className="min-w-0">{reason ?? t('hf.download.what')}</span>
    </p>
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
      disabled={offer.block !== null || offer.choose}
      aria-describedby={describedBy}
      onClick={hf.start}
    >
      {offer.size === null ? t('hf.download.button') : t('hf.download.buttonSize', { size: bytesText(offer.size, i18n) })}
    </Button>
  );
}
