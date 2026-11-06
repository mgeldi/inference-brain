// The one place a model is picked: a field that opens a searchable, scrollable list. Roles, the
// start page's "Switch model" and the approval sidecar's model use it. It is a combobox: the field
// opens a popover that holds a search input and a listbox, the input keeps the focus and drives the
// list with `aria-activedescendant`, and the keys are Up, Down, Page Up, Page Down, Enter and Esc
// (Esc clears a search first, then closes).
//
// The popover is modal in the Radix sense, as the Select is: its list scrolls with the wheel and
// the touch pad also inside a dialog or a sheet (whose own scroll lock would otherwise swallow the
// wheel), and it is drawn at `--ib-z-popover`, above a scrim. Its height is bounded by the room the
// window has left, and the list scrolls inside it. The rows that cannot start sit behind a toggle.
// The list opens on the chosen row, in the middle, once its height has settled.
//
// The panel does not change size while a search narrows the list. A popover that shrinks is placed
// again a frame or more after its content changed (more under load), and it may swap sides of the
// field: the row the person is about to click moves, and the click lands outside and closes the
// list. So the panel is as high as the list is with no search, and a search draws what it keeps at
// the top of it; the toggle row stays while any row is behind it.
//
// A choice closes the list, and the list fades out for a moment: it takes no click then (a double
// click is one choice), and it keeps its rows until it is gone (the search is emptied when the list
// opens, never when it closes).
//
// The component holds no words and no catalog: the rows are `PickerOption`s with their strings
// already made (`screens/models/pick.ts`), and the words of the picker itself come in `words`.
import { Check, ChevronDown, Search, X } from 'lucide-react';
import { Popover } from 'radix-ui';
import { memo, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { ComponentProps, KeyboardEvent, ReactElement, RefObject } from 'react';

import { cn } from '../../lib/cn';
import { MIDDLE_DOT } from '../../lib/symbols';
import { StateGlyph } from '../state/StateGlyph';
import { Icon } from '../ui/Icon';
import { Switch } from '../ui/Switch';
import { canChoose, hasNotReady, pageIndex, roomRows, rowsOf, startIndex, stepIndex, viewOf, type PickerOption } from './pickerList';

/** The words of the picker itself; the words of a row are in its `PickerOption`. */
export interface ModelPickerWords {
  /** In the search field, when it is empty. */
  readonly placeholder: string;
  /** The name of the list. */
  readonly list: string;
  /** Said to a screen reader for a row that can start and is idle (its glyph says it to the eye). */
  readonly readyToStart: string;
  /** The heading of the rows behind the toggle, and of the others while those are shown. */
  readonly notReadyHeading: string;
  readonly readyHeading: string;
  /** The toggle, with the number of rows behind it. */
  readonly showNotReady: (count: number) => string;
  /** The list when the search keeps nothing. */
  readonly noMatch: (query: string) => string;
  /** The list when the search keeps no row that can start, but some that cannot (they sit behind the toggle). */
  readonly noMatchReady: (query: string) => string;
  /** The list when no row can start and nothing is searched. */
  readonly noneReady: string;
  /** Said to a screen reader after each change of the search: how many rows are listed. */
  readonly results: (count: number) => string;
  /** The name of the button that empties the search. */
  readonly clear: string;
}

const TRIGGER =
  'inline-flex h-(--ib-h-md) min-w-[150px] items-center justify-between gap-2 rounded-md border border-line-strong bg-surface-2 pr-2 pl-2.5 text-left text-fg shadow-hi transition-colors duration-(--ib-duration-fast) hover:border-line-hover data-[state=open]:border-line-hover disabled:opacity-(--ib-disabled-opacity)';

const SECTION = 'px-2 pt-2 pb-1 text-xs font-medium text-fg-3';

interface FieldTriggerProps extends ComponentProps<'button'> {
  readonly label: string;
  readonly selected: PickerOption | undefined;
  readonly value: string;
  readonly placeholder: string | undefined;
}

/** The field: what is chosen (its glyph, its name, its mark), or the placeholder. It looks like a Select. */
function FieldTrigger({ label, selected, value, placeholder, className, 'aria-expanded': expanded, 'aria-controls': controls, ...rest }: FieldTriggerProps) {
  return (
    <button
      {...rest}
      type="button"
      role="combobox"
      aria-expanded={expanded ?? false}
      aria-controls={controls}
      aria-label={label}
      className={cn(TRIGGER, className)}
    >
      {selected === undefined && value === '' ? (
        <span className="truncate text-fg-3">{placeholder}</span>
      ) : (
        <span className="flex min-w-0 items-center gap-2">
          {selected === undefined ? null : <StateGlyph name={selected.glyph} />}
          <span className="truncate">{selected === undefined ? value : selected.name}</span>
          {selected === undefined || selected.mark === null ? null : <span className="flex-none text-xs text-fg-3">{selected.mark.text}</span>}
        </span>
      )}
      <Icon icon={ChevronDown} size={14} className="text-fg-3" />
    </button>
  );
}

interface RowProps {
  readonly option: PickerOption;
  readonly id: string;
  readonly active: boolean;
  readonly selected: boolean;
  readonly readyToStart: string;
  readonly onPick: (option: PickerOption) => void;
  readonly onHover: (key: string) => void;
}

const Row = memo(function Row({ option, id, active, selected, readyToStart, onPick, onHover }: RowProps) {
  const locked = !canChoose(option);
  return (
    // The row is an option of a listbox that the search field drives; it takes the pointer and never the focus.
    // eslint-disable-next-line jsx-a11y/click-events-have-key-events
    <div
      role="option"
      id={id}
      tabIndex={-1}
      aria-selected={selected}
      aria-disabled={locked ? true : undefined}
      data-active={active ? 'true' : undefined}
      data-key={option.key}
      // A click on a row must not take the focus from the search field: the keys go on working.
      onMouseDown={(event) => {
        event.preventDefault();
      }}
      onClick={() => {
        onPick(option);
      }}
      onMouseMove={() => {
        if (!locked) onHover(option.key);
      }}
      className={cn(
        'group/option grid cursor-pointer grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-x-2.5 rounded-md px-2 py-1.5 text-left',
        'data-[active=true]:bg-press',
        locked && 'cursor-default opacity-(--ib-disabled-opacity)',
      )}
    >
      <StateGlyph name={option.glyph} />
      <span className="min-w-0">
        <span className="block truncate text-md leading-5 font-medium text-fg">{option.name}</span>
        {option.facts.length === 0 ? null : (
          <span className="block truncate text-xs leading-4 text-fg-3 group-data-[active=true]/option:text-fg-2">
            {option.facts.join(` ${MIDDLE_DOT} `)}
          </span>
        )}
      </span>
      <span className="flex items-center gap-2">
        {option.mark === null ? (
          <span className="sr-only">{readyToStart}</span>
        ) : (
          <span className={cn('text-xs', option.mark.tone === 'good' ? 'text-fg-2' : 'text-fg-3 group-data-[active=true]/option:text-fg-2')}>
            {option.mark.text}
          </span>
        )}
        {selected ? <Icon icon={Check} size={14} className="text-fg-2" /> : null}
      </span>
    </div>
  );
});

/** Moves `list` so that `row` is in view: at the middle (`center`) or by the least that shows it (`nearest`). */
function reveal(list: HTMLElement, row: HTMLElement, how: 'center' | 'nearest'): void {
  const top = row.offsetTop;
  const bottom = top + row.offsetHeight;
  if (how === 'center') {
    list.scrollTop = Math.max(0, top - (list.clientHeight - row.offsetHeight) / 2);
  } else if (top < list.scrollTop) {
    list.scrollTop = top;
  } else if (bottom > list.scrollTop + list.clientHeight) {
    list.scrollTop = bottom - list.clientHeight;
  }
}

/** How far Page Up and Page Down move. */
const PAGE = 8;

/**
 * The size of the panel, which does not change while a search narrows the list: the most it is high
 * (the same as `max-h` of the popover), the height of a row, the padding of the list, the search row
 * and the toggle row. The estimate may be a few pixels too high (a little blank under the last row),
 * never too low (a list that scrolls by a few pixels).
 */
const MAX_HEIGHT = '36rem';
const ROW_PX = 48;
const LIST_PAD_PX = 8;
const SEARCH_PX = 44;
const TOGGLE_PX = 40;

interface BodyProps {
  readonly label: string;
  readonly options: readonly PickerOption[];
  readonly words: ModelPickerWords;
  readonly value: string;
  readonly query: string;
  readonly onQuery: (query: string) => void;
  readonly showNotReady: boolean;
  readonly onShowNotReady: (show: boolean) => void;
  readonly inputRef: RefObject<HTMLInputElement | null>;
  readonly onPick: (option: PickerOption) => void;
}

/**
 * Keeps the chosen row in the middle of the list while the list settles. The popover is placed and
 * sized after it has mounted (the room the window has left arrives as a CSS variable a moment
 * later), so the list's height changes once or twice; every change before the person scrolls, types
 * or presses a key centers the row again. `touched.current` is what ends it.
 */
function useCenterOnOpen(listRef: RefObject<HTMLDivElement | null>, touched: RefObject<boolean>): void {
  useLayoutEffect(() => {
    const list = listRef.current;
    if (list === null) return undefined;
    const center = (): void => {
      if (touched.current) return;
      const held = list.querySelector<HTMLElement>('[aria-selected="true"]');
      if (held !== null) reveal(list, held, 'center');
    };
    center();
    const observer = new ResizeObserver(center);
    observer.observe(list);
    return () => {
      observer.disconnect();
    };
  }, [listRef, touched]);
}

/** What is inside the popover. It mounts when the popover opens, so every opening starts from the chosen row. */
function Body({ label, options, words, value, query, onQuery, showNotReady, onShowNotReady, inputRef, onPick }: BodyProps) {
  const base = useId();
  const listRef = useRef<HTMLDivElement>(null);
  const touched = useRef(false);
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const view = useMemo(() => viewOf(options, query, value), [options, query, value]);
  const rows = useMemo(() => rowsOf(view, showNotReady), [view, showNotReady]);
  const searching = query.trim() !== '';
  const fromKey = activeKey === null ? -1 : rows.findIndex((option) => option.key === activeKey);
  const index = fromKey >= 0 ? fromKey : startIndex(rows, searching ? '' : value);
  const empty = rows.length === 0;
  const optionId = (at: number): string => `${base}-option-${String(at)}`;
  const activeId = index === null || empty ? undefined : optionId(index);

  useCenterOnOpen(listRef, touched);
  // The keys keep the active row in view.
  useEffect(() => {
    const list = listRef.current;
    const row = activeId === undefined ? null : document.getElementById(activeId);
    if (list !== null && row !== null) reveal(list, row, 'nearest');
  }, [activeId]);

  const hover = useCallback((key: string): void => {
    setActiveKey(key);
  }, []);
  const go = (to: number | null): void => {
    const row = to === null ? undefined : rows[to];
    if (row !== undefined) setActiveKey(row.key);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>): void => {
    // A key that composes a character (an input method) is not a command.
    if (event.nativeEvent.isComposing) return;
    touched.current = true;
    const before = index ?? -1;
    const after = index ?? rows.length;
    switch (event.key) {
      case 'ArrowDown':
        event.preventDefault();
        go(stepIndex(rows, before, 1));
        break;
      case 'ArrowUp':
        event.preventDefault();
        go(stepIndex(rows, after, -1));
        break;
      case 'PageDown':
        event.preventDefault();
        go(pageIndex(rows, before, 1, PAGE));
        break;
      case 'PageUp':
        event.preventDefault();
        go(pageIndex(rows, after, -1, PAGE));
        break;
      case 'Enter': {
        event.preventDefault();
        const row = index === null ? undefined : rows[index];
        if (row !== undefined && canChoose(row)) onPick(row);
        break;
      }
      default:
        break;
    }
  };

  const grouped = showNotReady && view.notReady.length > 0 && view.ready.length > 0;
  const entry = (option: PickerOption, at: number) => (
    <Row
      key={option.key}
      option={option}
      id={optionId(at)}
      active={at === index}
      selected={option.key === value}
      readyToStart={words.readyToStart}
      onPick={onPick}
      onHover={hover}
    />
  );
  const offset = view.held === null ? 0 : 1;
  const readyRows = view.ready.map((option, at) => entry(option, offset + at));
  const emptyWords = !searching ? words.noneReady : view.notReady.length > 0 ? words.noMatchReady(query.trim()) : words.noMatch(query.trim());
  return (
    <>
      <div className="flex h-10 flex-none items-center gap-2 border-b border-line px-3">
        <Icon icon={Search} className="text-fg-3" />
        <input
          ref={inputRef}
          role="combobox"
          aria-expanded={!empty}
          aria-controls={empty ? undefined : `${base}-list`}
          aria-activedescendant={activeId}
          aria-autocomplete="list"
          aria-label={label}
          placeholder={words.placeholder}
          autoComplete="off"
          spellCheck={false}
          value={query}
          onChange={(event) => {
            onQuery(event.target.value);
            setActiveKey(null);
          }}
          onKeyDown={onKeyDown}
          className="min-w-0 flex-1 truncate bg-transparent text-md text-fg outline-none placeholder:text-fg-3"
        />
        {query === '' ? null : (
          <button
            type="button"
            aria-label={words.clear}
            onClick={() => {
              onQuery('');
              setActiveKey(null);
              inputRef.current?.focus();
            }}
            className="grid size-5 flex-none place-items-center rounded-sm text-fg-3 hover:bg-press hover:text-fg"
          >
            <Icon icon={X} size={14} />
          </button>
        )}
      </div>
      {empty ? (
        <p className="m-0 min-h-0 flex-1 px-3 py-3 text-fg-2">{emptyWords}</p>
      ) : (
        <div
          ref={listRef}
          id={`${base}-list`}
          role="listbox"
          aria-label={words.list}
          onWheel={() => {
            touched.current = true;
          }}
          onPointerDown={() => {
            touched.current = true;
          }}
          className="relative min-h-0 flex-1 overflow-y-auto overscroll-contain p-1"
        >
          {view.held === null ? null : entry(view.held, 0)}
          {grouped ? (
            <div role="group" aria-label={words.readyHeading}>
              <div className={SECTION}>{words.readyHeading}</div>
              {readyRows}
            </div>
          ) : (
            readyRows
          )}
          {showNotReady && view.notReady.length > 0 ? (
            <div role="group" aria-label={words.notReadyHeading}>
              <div className={SECTION}>{words.notReadyHeading}</div>
              {view.notReady.map((option, at) => entry(option, offset + view.ready.length + at))}
            </div>
          ) : null}
        </div>
      )}
      <div role="status" className="sr-only">
        {words.results(rows.length)}
      </div>
      {showNotReady || hasNotReady(options, value) ? (
        // The toggle takes clicks without taking the focus: the search field keeps the keys. It stays while any row is behind it, so that the panel keeps its size.
        <div
          role="presentation"
          className="flex-none border-t border-line px-3 py-2"
          onMouseDown={(event) => {
            event.preventDefault();
          }}
        >
          <Switch
            checked={showNotReady}
            onCheckedChange={onShowNotReady}
            label={<span className="text-xs text-fg-2">{words.showNotReady(view.notReady.length)}</span>}
          />
        </div>
      ) : null}
    </>
  );
}

interface ModelPickerProps {
  /** The name of the field: what the person is choosing a model for ("Model"). */
  readonly label: string;
  readonly options: readonly PickerOption[];
  readonly words: ModelPickerWords;
  /** The key of the model chosen now, or `''` for none. */
  readonly value: string;
  /** Called with the key of a model that is not the chosen one. */
  readonly onValueChange: (key: string) => void;
  /** In the field when no model is chosen. */
  readonly placeholder?: string;
  /** Nothing opens; a field that is disabled looks it (a custom `trigger` says so by itself). */
  readonly disabled?: boolean;
  readonly id?: string;
  readonly className?: string;
  /** Opens from this element (a button) instead of from a field; it must take a ref and props. */
  readonly trigger?: ReactElement;
  readonly align?: 'start' | 'end';
}

/** A field that opens a searchable, scrollable list of the models. */
export function ModelPicker({
  label,
  options,
  words,
  value,
  onValueChange,
  placeholder,
  disabled = false,
  id,
  className,
  trigger,
  align = 'start',
}: ModelPickerProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [showNotReady, setShowNotReady] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  /** Whether the list is open and not on its way out: the fade-out still takes clicks, and they are not choices. */
  const live = useRef(false);
  const selected = useMemo(() => options.find((option) => option.key === value), [options, value]);
  // The panel keeps the size the list has with no search, so that it does not move while one narrows it:
  // a panel that shrinks is placed again a frame or more later, and may swap sides of the field.
  const height = useMemo(() => {
    const rows = Math.max(1, roomRows(options, value, showNotReady));
    const chrome = SEARCH_PX + (showNotReady || hasNotReady(options, value) ? TOGGLE_PX : 0);
    return `min(${MAX_HEIGHT}, var(--radix-popover-content-available-height, ${MAX_HEIGHT}), ${String(rows * ROW_PX + LIST_PAD_PX + chrome)}px)`;
  }, [options, value, showNotReady]);

  const change = useCallback(
    (next: boolean): void => {
      if (next && disabled) return;
      live.current = next;
      // Every opening starts clean; a closing leaves the rows as they are while the list fades out.
      if (next) {
        setQuery('');
        setShowNotReady(false);
      }
      setOpen(next);
    },
    [disabled],
  );
  const pick = useCallback(
    (option: PickerOption): void => {
      if (!live.current || !canChoose(option)) return;
      if (option.key !== value) onValueChange(option.key);
      change(false);
    },
    [change, onValueChange, value],
  );

  return (
    <Popover.Root open={open} onOpenChange={change} modal>
      <Popover.Trigger asChild>
        {trigger ?? (
          <FieldTrigger
            id={id}
            label={label}
            selected={selected}
            value={value}
            placeholder={placeholder}
            disabled={disabled}
            className={className}
            onKeyDown={(event) => {
              if (event.key === 'ArrowDown' && !disabled) {
                event.preventDefault();
                change(true);
              }
            }}
          />
        )}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          side="bottom"
          align={align}
          sideOffset={4}
          collisionPadding={8}
          aria-label={label}
          style={{ height }}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            inputRef.current?.focus({ preventScroll: true });
          }}
          onEscapeKeyDown={(event) => {
            // The first Esc empties a search; the next one closes.
            if (query !== '') {
              event.preventDefault();
              setQuery('');
            }
          }}
          className={cn(
            // The room the window has left arrives as a variable once the popover is placed; until then the list is as high as it may be.
            'z-(--ib-z-popover) flex w-[min(36rem,var(--radix-popover-content-available-width,36rem))] max-h-[min(36rem,var(--radix-popover-content-available-height,36rem))] min-w-[min(var(--radix-popover-trigger-width),var(--radix-popover-content-available-width,36rem))] flex-col overflow-hidden rounded-lg bg-surface-2 text-fg shadow-pop outline-none',
            'data-[state=open]:animate-enter data-[state=closed]:pointer-events-none data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-exit)_forwards]',
          )}
        >
          <Body
            label={label}
            options={options}
            words={words}
            value={value}
            query={query}
            onQuery={setQuery}
            showNotReady={showNotReady}
            onShowNotReady={setShowNotReady}
            inputRef={inputRef}
            onPick={pick}
          />
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
