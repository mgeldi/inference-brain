// The small pieces every row of the Expert view is made of: the row itself (name and what it is on
// the left, the controls on the right), the line that says why a row cannot be changed (a raw
// argument holds it, the engine locks it, the engine has none) with the way to what to do instead,
// and the text link both use.
import { ArrowDown, ArrowUpRight, type LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';
import { useNavigate } from 'react-router';

import { ENGINES } from '../../../app/routes';
import { Why } from '../../../components/domain/ReasonBlock';
import { Icon } from '../../../components/ui/Icon';
import { OverrideBadge } from '../../../components/ui/Tag';
import { useI18n } from '../../../i18n/react';
import { cn } from '../../../lib/cn';
import { SPACE } from '../../../lib/symbols';
import { liftWords } from '../liftWords';
import type { RowGate } from './profile';

/** The id of the raw arguments' field: the places that send a person to it. */
export const RAW_FIELD_ID = 'md-raw-field';
/** The id of the raw arguments' row. */
export const RAW_ROW_ID = 'md-raw';

/** Takes the person to the raw arguments' field. */
export function goToRawField(): void {
  const field = document.getElementById(RAW_FIELD_ID);
  if (field === null) return;
  field.scrollIntoView({ block: 'center', behavior: 'smooth' });
  field.focus({ preventScroll: true });
}

interface TextLinkProps {
  readonly children: ReactNode;
  readonly onClick: () => void;
  /** The arrow after the words: out to another screen (the default), or down to a field of this page. */
  readonly icon?: LucideIcon;
  readonly className?: string;
}

/** A button that reads as a link (`fg-2`, 500), for a way out inside a sentence's reach. */
export function TextLink({ children, onClick, icon = ArrowUpRight, className }: TextLinkProps) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn(
        'inline-flex items-center gap-1 rounded-sm text-xs font-medium text-fg-2 underline decoration-line-strong underline-offset-2 transition-colors duration-(--ib-duration-fast) hover:text-fg hover:decoration-fg-3',
        className,
      )}
    >
      {children}
      <Icon icon={icon} size={12} />
    </button>
  );
}

/** The way a link word of the daemon leads out: `raw-args` to the field below, `engines` to the Engines screen. */
export function useLinkAction(link: string): { readonly label: string; readonly go: () => void; readonly icon: LucideIcon } {
  const { t } = useI18n();
  const navigate = useNavigate();
  if (link === 'raw-args') return { label: t('modelExpert.link.raw-args'), go: goToRawField, icon: ArrowDown };
  if (link === 'engines') {
    return {
      label: t('modelExpert.link.engines'),
      go: () => {
        void navigate(ENGINES.path);
      },
      icon: ArrowUpRight,
    };
  }
  return { label: t('modelExpert.link.other'), go: goToRawField, icon: ArrowDown };
}

/** A reason and the way out, in one line: `info`, the reason in `fg-3`, the link after it. */
export function ReasonLine({ lead, children, link, id }: { readonly lead?: ReactNode; readonly children: ReactNode; readonly link?: string; readonly id?: string }) {
  const way = useLinkAction(link ?? '');
  return (
    <Why id={id} lead={lead}>
      {children}
      {link === undefined || link === '' ? null : (
        <>
          {SPACE}
          <TextLink onClick={way.go} icon={way.icon}>
            {way.label}
          </TextLink>
        </>
      )}
    </Why>
  );
}

interface XRowProps {
  readonly id?: string;
  readonly title: string;
  readonly hint?: string;
  /** The id of the title, so that the control's group can name itself by it. */
  readonly titleId?: string;
  readonly children: ReactNode;
}

/** `200 px` for the name and what it is, the rest for the controls; one column in a narrow card. */
export function XRow({ id, title, hint, titleId, children }: XRowProps) {
  return (
    <div id={id} className="grid grid-cols-[minmax(0,1fr)] gap-x-4 gap-y-2 p-4 @min-[560px]:grid-cols-[200px_minmax(0,1fr)]">
      <div className="grid content-start gap-0.5 @min-[560px]:pt-1">
        <b id={titleId} className="font-medium">
          {title}
        </b>
        {hint === undefined ? null : <span className="text-xs text-fg-3">{hint}</span>}
      </div>
      {/* One column the width of the row: a long argument wraps in it and never widens it (WIN-270). */}
      <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] content-start gap-2">{children}</div>
    </div>
  );
}

interface GateNoteProps {
  readonly gate: RowGate;
}

/** What stops a row: the badge and the raw argument that holds it, the engine's reason, or that the engine has none. */
export function GateNote({ gate }: GateNoteProps) {
  const i18n = useI18n();
  const { t } = i18n;
  if (gate.kind === 'raw') {
    return (
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <OverrideBadge>{t('modelExpert.byRaw')}</OverrideBadge>
        <span className="text-xs text-fg-3">
          {t('modelExpert.byRawWhich', { args: gate.args.join(SPACE) })}
          {SPACE}
          <TextLink onClick={goToRawField} icon={ArrowDown}>
            {t('modelExpert.link.raw-args')}
          </TextLink>
        </span>
      </div>
    );
  }
  if (gate.kind === 'locked') {
    return (
      <ReasonLine lead={t('modelExpert.lock.locked')} link={gate.link}>
        {liftWords(i18n, gate) ?? gate.reason}
      </ReasonLine>
    );
  }
  if (gate.kind === 'absent') return <ReasonLine>{t('modelExpert.absent')}</ReasonLine>;
  return null;
}

/** Whether the controls of a row with this gate may be used. */
export function usable(gate: RowGate): boolean {
  return gate.kind === 'editable';
}

/** A row of a setting the engine does not declare: its name and the reason, with no control that could not be used. */
export function AbsentRow({ id, title, hint }: { readonly id: string; readonly title: string; readonly hint: string }) {
  return (
    <XRow id={id} title={title} hint={hint}>
      <GateNote gate={{ kind: 'absent' }} />
    </XRow>
  );
}
