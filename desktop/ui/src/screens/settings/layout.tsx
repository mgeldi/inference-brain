// The furniture of the Settings screen: a section (a heading and a card), a row (what it is, what it
// does, the control), and the section navigation at the left. Rows follow design-system.md
// "Settings row": 16 px above and below with a hairline between, the label 500, the description 12
// `fg-3`, the control at the right (or under the text when it is wide).
import type { LucideIcon } from 'lucide-react';
import type { ComponentProps, ReactNode } from 'react';

import { Card } from '../../components/ui/Card';
import { FieldMessage } from '../../components/ui/Field';
import type { MessageTone } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { OverrideBadge } from '../../components/ui/Tag';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import type { MessageKey } from '../../i18n';
import type { AppliesAt, SettingMessage } from './useAction';

interface SetSectionProps {
  readonly id: string;
  readonly title: string;
  /** A small aside after the title (`public port in front of the engines`). */
  readonly meta?: ReactNode;
  /** The section is its own list (the hooks); it brings its own frame. */
  readonly bare?: boolean;
  readonly children: ReactNode;
}

/** A heading and the card its rows sit in. */
export function SetSection({ id, title, meta, bare = false, children }: SetSectionProps) {
  return (
    <section id={id} aria-labelledby={`${id}-title`} className="scroll-mt-6">
      <h2 id={`${id}-title`} className="mb-2.5 flex flex-wrap items-baseline gap-x-2 text-sm font-semibold">
        {title}
        {meta === undefined ? null : <span className="text-xs font-normal text-fg-3">{meta}</span>}
      </h2>
      {bare ? children : <Card className="p-4">{children}</Card>}
    </section>
  );
}

interface SetRowProps {
  /** Stable: names the row for the label, the message and the specs. */
  readonly id: string;
  readonly label: ReactNode;
  /** The catalog key behind the setting, in Geist Mono beside the label (Expert rows). */
  readonly keyName?: string;
  readonly description?: ReactNode;
  /** The setting cannot be changed from here yet: why, as the end of "Not available yet: ...". */
  readonly reason?: ReactNode;
  /** The answer to the last change: a refusal or "applies after a restart". */
  readonly message?: SettingMessage | null;
  /** More under the text: a note that is not an answer to a change. */
  readonly after?: ReactNode;
  /** The control goes under the text, at full width. */
  readonly stack?: boolean;
  /** The row names a setting that applies after a restart; the rule stands in the description. */
  readonly restartNeeded?: boolean;
  /** The row names a setting that applies the next time a model starts (instead of `restartNeeded`). */
  readonly appliesAt?: AppliesAt;
  /** A change the person made that has not taken effect: only now the badge beside the control stands. */
  readonly pendingApply?: boolean;
  readonly children?: ReactNode;
  readonly className?: string;
}

/** The id of the element that holds a row's message, for `aria-describedby` of its control. */
export function messageId(id: string): string {
  return `${id}-message`;
}

/** The id of a row's description. */
export function descriptionId(id: string): string {
  return `${id}-description`;
}

/** The `aria-describedby` of a control: its row's description and message, as far as the row has them. */
export function describedBy(id: string, description: boolean, message: boolean): string | undefined {
  const ids = [description ? descriptionId(id) : null, message ? messageId(id) : null].filter((entry): entry is string => entry !== null);
  return ids.length === 0 ? undefined : ids.join(' ');
}

export function SetRow({ id, label, keyName, description, reason, message, after, stack = false, restartNeeded = false, appliesAt, pendingApply = false, children, className }: SetRowProps) {
  const { t } = useI18n();
  const tone: MessageTone = message?.tone === 'error' ? 'error' : 'neutral';
  // When the value takes effect is a rule of the setting, said as plain text in the row; the badge
  // is the mark of the pending change, so it appears only once a change the person made awaits it.
  const appliesText = appliesAt === 'model-start' ? t('settings.common.appliesNextStart') : restartNeeded ? t('settings.common.appliesRestart') : null;
  const hasDescription = description !== undefined || appliesText !== null;
  return (
    <div
      role="group"
      aria-labelledby={`${id}-label`}
      data-setting={id}
      className={cn(
        'flex flex-wrap items-center gap-x-6 gap-y-3 border-t border-line py-4 first:border-t-0 first:pt-0 last:pb-0',
        className,
      )}
    >
      <div className="grid min-w-[min(16rem,100%)] flex-1 basis-64 gap-1">
        <span id={`${id}-label`} className="flex flex-wrap items-center gap-x-2 gap-y-0.5 font-medium">
          {label}
          {keyName === undefined ? null : <code className="font-mono text-code font-normal text-fg-3">{keyName}</code>}
        </span>
        {!hasDescription ? null : (
          <p id={descriptionId(id)} className="m-0 max-w-[72ch] text-xs leading-[18px] text-fg-3">
            {description}
            {appliesText === null ? null : (
              <span data-when-applies>
                {description === undefined ? '' : ' '}
                {appliesText}
              </span>
            )}
          </p>
        )}
        {reason === undefined ? null : (
          <Note lead={t('settings.common.notAvailable')} className="mt-0.5">
            {reason}
          </Note>
        )}
        {message === undefined || message === null ? null : (
          <FieldMessage id={messageId(id)} tone={tone} className="mt-0.5">
            {message.text}
          </FieldMessage>
        )}
        {after}
      </div>
      {children === undefined ? null : (
        <div className={cn('flex min-w-0 items-center gap-1.5', stack ? 'basis-full' : 'flex-none justify-end')}>
          {children}
          {pendingApply && restartNeeded ? <OverrideBadge>{t('settings.common.restartNeeded')}</OverrideBadge> : null}
          {pendingApply && appliesAt === 'model-start' ? <OverrideBadge>{t('settings.common.nextStart')}</OverrideBadge> : null}
        </div>
      )}
    </div>
  );
}

export interface NavEntry {
  readonly id: string;
  readonly label: MessageKey;
  readonly icon: LucideIcon;
}

interface SubNavProps extends Omit<ComponentProps<'nav'>, 'children'> {
  readonly groups: readonly { readonly heading?: MessageKey; readonly entries: readonly NavEntry[] }[];
  readonly active: string;
  readonly onGo: (id: string) => void;
}

/** Section navigation: a column at the left of a wide window, a scrolling strip above the sections in a narrow one. */
export function SubNav({ groups, active, onGo, className, ...rest }: SubNavProps) {
  const { t, dynamic } = useI18n();
  return (
    <nav
      {...rest}
      aria-label={t('settings.nav.label')}
      className={cn('sticky top-0 z-10 min-w-0 bg-panel @min-[720px]:max-h-[calc(100dvh-7rem)] @min-[720px]:self-start @min-[720px]:overflow-y-auto', className)}
    >
      <ul className="m-0 flex list-none gap-1 overflow-x-auto p-0 pb-1 [mask-image:linear-gradient(to_right,black_calc(100%-40px),transparent)] @min-[720px]:grid @min-[720px]:gap-px @min-[720px]:overflow-visible @min-[720px]:pb-0 @min-[720px]:[mask-image:none]">
        {groups.map((group) => (
          <li key={group.heading ?? 'main'} className="contents">
            {group.heading === undefined ? null : (
              <span className="hidden px-2.5 pt-4 pb-1.5 text-xs font-medium text-fg-3 @min-[720px]:block">{dynamic(group.heading)}</span>
            )}
            {group.entries.map((entry) => (
              <NavButton key={entry.id} entry={entry} current={entry.id === active} onGo={onGo} />
            ))}
          </li>
        ))}
      </ul>
    </nav>
  );
}

function NavButton({ entry, current, onGo }: { readonly entry: NavEntry; readonly current: boolean; readonly onGo: (id: string) => void }) {
  const { dynamic } = useI18n();
  return (
    <button
      type="button"
      aria-current={current ? 'location' : undefined}
      onClick={() => {
        onGo(entry.id);
      }}
      className="flex h-[30px] flex-none items-center gap-2.5 rounded-md px-2.5 text-left font-medium whitespace-nowrap text-fg-2 transition-colors duration-(--ib-duration-fast) hover:bg-hover hover:text-fg aria-[current=location]:bg-surface-2 aria-[current=location]:text-fg aria-[current=location]:shadow-hi"
    >
      <Icon icon={entry.icon} size={16} className="text-fg-3" />
      {dynamic(entry.label)}
    </button>
  );
}
