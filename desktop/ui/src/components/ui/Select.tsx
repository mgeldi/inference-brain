import { Check, ChevronDown } from 'lucide-react';
import { Select as Primitive } from 'radix-ui';
import { useState } from 'react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from './Icon';
import { MENU_GROUP_LABEL, MENU_ITEM, MENU_META, MENU_NOTE, MENU_PANEL, MENU_SEPARATOR } from './menuStyles';

export interface SelectItem {
  readonly value: string;
  readonly label: ReactNode;
  readonly disabled?: boolean;
  /** Why it is disabled, or a short fact; shown at the right in `fg-3`. */
  readonly meta?: ReactNode;
  /**
   * One line under the label, in `fg-3`: what choosing this entry is. It is `aria-hidden`, so the
   * option keeps the label as its name and a person who hears the menu is not read two lines for
   * every choice.
   */
  readonly description?: ReactNode;
}

export type SelectEntry =
  | SelectItem
  | { readonly group: string; readonly items: readonly SelectItem[] }
  | { readonly separator: true };

interface SelectProps {
  /** The accessible name of the trigger. */
  readonly label: string;
  readonly entries: readonly SelectEntry[];
  readonly value: string;
  readonly onValueChange: (value: string) => void;
  readonly placeholder?: string;
  readonly disabled?: boolean;
  readonly id?: string;
  /** `sm` is 26 px with 12 px text: a control beside small segments (a toolbar). */
  readonly size?: 'md' | 'sm';
  readonly className?: string;
}

const TRIGGER_SIZE = {
  md: 'h-(--ib-h-md) min-w-[150px] pl-2.5',
  sm: 'h-(--ib-h-sm) min-w-[140px] pl-2 text-xs',
} as const;

function Item({ item, onShow }: { readonly item: SelectItem; readonly onShow: (value: string) => void }) {
  return (
    <Primitive.Item
      value={item.value}
      disabled={item.disabled}
      className={MENU_ITEM}
      onFocus={() => {
        onShow(item.value);
      }}
      onPointerMove={() => {
        onShow(item.value);
      }}
    >
      <Primitive.ItemText>{item.label}</Primitive.ItemText>
      {item.meta === undefined ? null : <span className={MENU_META}>{item.meta}</span>}
      <Primitive.ItemIndicator className="ml-auto">
        <Icon icon={Check} size={14} />
      </Primitive.ItemIndicator>
    </Primitive.Item>
  );
}

/** The entries that carry an item, in order. */
function itemsOf(entries: readonly SelectEntry[]): readonly SelectItem[] {
  return entries.flatMap((entry) => ('items' in entry ? entry.items : 'separator' in entry ? [] : [entry]));
}

/**
 * The foot note of a menu: the one line of the entry a person is on — its name, and what choosing it
 * is. The line is `aria-hidden`: it is the sighted reader's explanation, and the option is named by
 * its own words alone.
 */
function noteOf(item: SelectItem | undefined): ReactNode {
  const { description, label } = item ?? {};
  if (description === undefined) return null;
  return (
    <span aria-hidden="true">
      {/* The label, then its colon and a space drawn by CSS: punctuation is not copy to translate. */}
      {typeof label === 'string' ? <span className="after:content-[':_']">{label}</span> : null}
      {description}
    </span>
  );
}

/** The trigger looks like a secondary button; the content is a menu. */
export function Select({ label, entries, value, onValueChange, placeholder, disabled = false, id, size = 'md', className }: SelectProps) {
  const described = itemsOf(entries).filter((item) => item.description !== undefined);
  const [shown, setShown] = useState<string | null>(null);
  const note = described.length === 0 ? null : noteOf(described.find((item) => item.value === (shown ?? value)));
  return (
    <Primitive.Root
      value={value}
      onValueChange={onValueChange}
      onOpenChange={(open) => {
        if (!open) setShown(null);
      }}
      disabled={disabled}
    >
      <Primitive.Trigger
        id={id}
        aria-label={label}
        className={cn(
          'inline-flex items-center justify-between gap-2 rounded-md border border-line-strong bg-surface-2 pr-2 text-left text-fg shadow-hi transition-colors duration-(--ib-duration-fast) hover:border-line-hover data-[state=open]:border-line-hover disabled:opacity-(--ib-disabled-opacity)',
          TRIGGER_SIZE[size],
          className,
        )}
      >
        <Primitive.Value placeholder={placeholder} />
        <Primitive.Icon className="text-fg-3">
          <Icon icon={ChevronDown} size={14} />
        </Primitive.Icon>
      </Primitive.Trigger>
      <Primitive.Portal>
        <Primitive.Content
          position="popper"
          sideOffset={4}
          className={cn(
            MENU_PANEL,
            // The list scrolls inside the room the window has left (Radix measures it), so a long one is never cut off at an edge.
            'z-(--ib-z-popover) max-h-(--radix-select-content-available-height) min-w-(--radix-select-trigger-width) data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-exit)_forwards]',
          )}
        >
          <Primitive.Viewport>
            {entries.map((entry, index) => {
              if ('separator' in entry) {
                return <Primitive.Separator key={`separator-${String(index)}`} className={MENU_SEPARATOR} />;
              }
              if ('group' in entry) {
                return (
                  <Primitive.Group key={entry.group}>
                    <Primitive.Label className={MENU_GROUP_LABEL}>{entry.group}</Primitive.Label>
                    {entry.items.map((item) => (
                      <Item key={item.value} item={item} onShow={setShown} />
                    ))}
                  </Primitive.Group>
                );
              }
              return <Item key={entry.value} item={entry} onShow={setShown} />;
            })}
          </Primitive.Viewport>
          {note === null ? null : (
            <div role="none" className={MENU_NOTE}>
              {note}
            </div>
          )}
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}
