import type { ReactNode } from 'react';

import { StateGlyph } from '../state/StateGlyph';
import type { GlyphName } from '../state/glyphs';
import { Cell, Row } from '../ui/Table';
import { Tag } from '../ui/Tag';
import { FitBar } from './FitBar';
import { FitLabel, type FitTone } from '../state/FitLabel';

export interface ModelRowData {
  readonly id: string;
  readonly state: GlyphName;
  readonly name: string;
  /** The secondary line: repo slug, or status ("... · 38 %"). Inter, not mono, because it mixes status. */
  readonly secondary: string;
  readonly quant: string;
  readonly sizeText: string;
  readonly engine: string;
  readonly fit: {
    readonly gpuGb: number;
    readonly ramGb: number;
    readonly doesNotFit?: boolean;
    /** Where the capacity mark sits, in GB: the machine's card (the 32 GB of the mockup when omitted). */
    readonly markGb?: number;
    readonly label: string;
  };
  readonly contextText: string;
  readonly verdict: { readonly tone: FitTone; readonly label: string; readonly detail?: string | undefined };
  readonly progress?: number;
  /** The state in words, for assistive technology: the glyph is a picture. */
  readonly stateLabel?: string;
  /** A small tag after the name (the default model's). */
  readonly tag?: string;
  /**
   * The quiet line under the verdict: what this PC measured of the model (`⌀ 173 t/s decode · …`),
   * with its tooltip. The Fit column is the one with room for it: the name's column is cut short by
   * the others, and a line cut in the middle of a number says nothing.
   */
  readonly measured?: { readonly text: string; readonly hint: string };
  /**
   * The muted line of an archived card, in the Memory column's place: the card has no fit to judge,
   * because its model's data is gone. The cell stays, so the table keeps its columns.
   */
  readonly archivedLine?: string;
}

/**
 * The columns a narrow window gives up, in the order it gives them up (DESIGN.md "Breakpoints"):
 * Context and Engine first, then Size, then Format, so that the name and the fit keep their room.
 * The thresholds are window widths: the sidebar and the page's padding take a fixed share of them.
 */
export const ROW_COLUMN_HIDING = {
  context: 'max-[1359px]:hidden',
  engine: 'max-[1359px]:hidden',
  size: 'max-[1279px]:hidden',
  quant: 'max-[1099px]:hidden',
} as const;

interface ModelRowProps {
  readonly model: ModelRowData;
  readonly selected?: boolean;
  /** Opens the side panel for this row. */
  readonly onSelect: (id: string) => void;
  /** Extra cells appended after the verdict (row actions). */
  readonly trailing?: ReactNode;
  /** Gives up the columns of `ROW_COLUMN_HIDING` in a narrow window; the header and `<col>`s must do the same. */
  readonly collapse?: boolean;
  readonly forceState?: string;
}

/**
 * One model in the list: 52 px. The name cell holds the focusable button, which stretches over the
 * whole row, so the row is one hit target (copy and other row actions sit above it).
 */
export function ModelRow({ model, selected = false, onSelect, trailing, collapse = false, forceState }: ModelRowProps) {
  const hide = (column: keyof typeof ROW_COLUMN_HIDING): string | undefined => (collapse ? ROW_COLUMN_HIDING[column] : undefined);
  return (
    <Row selected={selected} data-ib-force={forceState}>
      <Cell>
        <span className="flex min-w-0 items-center gap-2.5">
          <StateGlyph name={model.state} progress={model.progress} />
          <span className="min-w-0">
            <span className="flex min-w-0 items-center gap-2">
              <button
                type="button"
                onClick={() => {
                  onSelect(model.id);
                }}
                data-ib-force={forceState === 'focus' ? 'focus' : undefined}
                className="block min-w-0 truncate text-left text-md leading-5 font-medium after:absolute after:inset-0 after:content-[''] focus-visible:outline-offset-[-2px] focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-iris focus-visible:outline-none"
              >
                {model.name}
              </button>
              {model.tag === undefined ? null : <Tag className="flex-none">{model.tag}</Tag>}
            </span>
            <span className="block truncate text-xs leading-4 text-fg-3 group-aria-selected/row:text-fg-2">{model.secondary}</span>
            {model.stateLabel === undefined ? null : <span className="sr-only">{model.stateLabel}</span>}
          </span>
        </span>
      </Cell>
      {/* A format longer than its column truncates and says itself in full in the tooltip (WIN-300). */}
      <Cell className={hide('quant')}>
        {model.quant === '' ? null : (
          <Tag className="max-w-full align-middle" title={model.quant}>
            <span className="min-w-0 truncate">{model.quant}</span>
          </Tag>
        )}
      </Cell>
      <Cell muted numeric className={hide('size')}>
        {model.sizeText}
      </Cell>
      <Cell muted className={hide('engine')}>
        {model.engine}
      </Cell>
      <Cell>
        {model.archivedLine === undefined ? (
          <FitBar
            gpuGb={model.fit.gpuGb}
            ramGb={model.fit.ramGb}
            doesNotFit={model.fit.doesNotFit}
            markGb={model.fit.markGb}
            label={model.fit.label}
          />
        ) : (
          <span className="block truncate text-xs leading-4 text-fg-3" data-archived-line title={model.archivedLine}>
            {model.archivedLine}
          </span>
        )}
      </Cell>
      <Cell muted numeric className={hide('context')}>
        {model.contextText}
      </Cell>
      <Cell>
        <FitLabel tone={model.verdict.tone} label={model.verdict.label} detail={model.verdict.detail} />
        {model.measured === undefined ? null : (
          <span className="block truncate pl-5 text-xs leading-4 text-fg-3 tabular-nums" data-measured title={model.measured.hint}>
            {model.measured.text}
          </span>
        )}
      </Cell>
      {trailing}
    </Row>
  );
}
