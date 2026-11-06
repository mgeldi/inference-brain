// One choice among a few words: the segmented control while its labels fit the room the row gives
// them, and a select in the same place when they do not (a long language, a narrow window). The
// design system says labels never truncate and the caller swaps the control; this is that swap, made
// by measuring, so that no language and no width needs a special case.
import { useLayoutEffect, useRef, useState } from 'react';

import { SegmentedControl, type SegmentOption } from '../../../components/ui/SegmentedControl';
import { Select } from '../../../components/ui/Select';
import { MIDDLE_DOT, SPACE } from '../../../lib/symbols';

interface ChoiceControlProps<T extends string> {
  /** The accessible name of the group. */
  readonly label: string;
  readonly options: readonly (SegmentOption<T> & { readonly label: string })[];
  /** The chosen value, or `''` when none of the options is what the launch has. */
  readonly value: T | '';
  readonly onValueChange: (value: T) => void;
  readonly disabled?: boolean;
  /** Shown in the select while no option is chosen. */
  readonly placeholder?: string;
  /** Two lines per option: the label over the value it costs (the memory a placement leaves on the card). */
  readonly tall?: boolean;
}

export function ChoiceControl<T extends string>({ label, options, value, onValueChange, disabled = false, placeholder, tall = false }: ChoiceControlProps<T>) {
  const room = useRef<HTMLDivElement>(null);
  const [asSelect, setAsSelect] = useState(false);
  // How wide the segments want to be, measured while they overflowed; the select goes back once the room allows it.
  const wanted = useRef(0);
  const signature = options.map((option) => `${String(option.label)}=${option.valueText ?? ''}`).join('|');

  useLayoutEffect(() => {
    const node = room.current;
    if (node === null) return undefined;
    const measure = (): void => {
      if (!asSelect && node.scrollWidth > node.clientWidth + 1) {
        wanted.current = node.scrollWidth;
        setAsSelect(true);
      } else if (asSelect && node.clientWidth >= wanted.current) {
        setAsSelect(false);
      }
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  }, [asSelect, signature]);

  return (
    <div ref={room} className="min-w-0 overflow-x-clip">
      {asSelect ? (
        <Select
          label={label}
          value={value}
          placeholder={placeholder}
          disabled={disabled}
          className="w-full"
          // In the select the option's cost travels in its own line: the choice is asked with the
          // number that belongs to it, in both renderings.
          entries={options.map((option) => ({
            value: option.value,
            label: option.valueText === undefined ? option.label : `${option.label}${SPACE}${MIDDLE_DOT}${SPACE}${option.valueText}`,
            disabled: option.disabled,
          }))}
          onValueChange={(next) => {
            const chosen = options.find((option) => option.value === next);
            if (chosen !== undefined) onValueChange(chosen.value);
          }}
        />
      ) : (
        <SegmentedControl<T | ''>
          block
          tall={tall}
          sizing="content"
          label={label}
          value={value}
          disabled={disabled}
          options={options}
          onValueChange={(next) => {
            const chosen = options.find((option) => option.value === next);
            if (chosen !== undefined) onValueChange(chosen.value);
          }}
        />
      )}
    </div>
  );
}
