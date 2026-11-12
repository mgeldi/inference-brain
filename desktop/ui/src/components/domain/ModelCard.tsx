import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { FitLabel, type FitTone } from '../state/FitLabel';
import { StateGlyph } from '../state/StateGlyph';
import type { GlyphName } from '../state/glyphs';
import { Tag } from '../ui/Tag';
import { FitBar } from './FitBar';

/** The name as the one button of a card: its hit area is the whole card, and the focus ring draws round the card. */
const OPEN_BUTTON =
  "block max-w-full truncate text-left after:absolute after:inset-0 after:rounded-xl after:content-[''] focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-iris";

interface ModelCardProps {
  readonly state: GlyphName;
  readonly name: string;
  /** The repo slug, mono `fg-3`. */
  readonly repo: string;
  readonly fit: {
    readonly gpuGb: number;
    readonly ramGb: number;
    readonly doesNotFit?: boolean;
    /** Where the capacity mark sits, in GB: the machine's card (the 32 GB of the mockup when omitted). */
    readonly markGb?: number;
    readonly label: string;
  };
  readonly verdict: { readonly tone: FitTone; readonly label: string; readonly detail?: string | undefined };
  /** The size, right of the verdict, in tabular figures ("16.5 GB"). */
  readonly sizeText?: string;
  /**
   * The quiet line under the verdict: what this PC measured of the model (`⌀ 173 t/s decode · …`), or
   * that it did not. It wraps at its separators and never overflows the card; `measuredHint` is its
   * tooltip.
   */
  readonly measured?: { readonly text: string; readonly hint: string };
  /** Quant, MoE, vision and engine tags, one line under a hairline. A part that is not installed is a `missing` tag (dashed). */
  readonly tags: readonly (string | { readonly label: string; readonly missing: true })[];
  /** The one action, top right (a secondary small button), or a status pill when the model is loaded. */
  readonly action?: ReactNode;
  /** While downloading, this replaces the tags: a progress header and the bar. */
  readonly downloading?: ReactNode;
  /**
   * A few lines about the model (the setup wizard's suggestion cards), in place of the tags row: no
   * hairline above it, `fg-3` text. A card that has both a `downloading` header and a description
   * shows the header.
   */
  readonly description?: ReactNode;
  readonly progress?: number;
  readonly selected?: boolean;
  /** Makes the whole card open something: the name becomes the one button, stretched over the card. */
  readonly onOpen?: () => void;
  /** The state in words, for assistive technology: the glyph is a picture. */
  readonly stateLabel?: string;
  /**
   * The muted line of an archived card: the date its data went and what that freed. It stands in
   * place of the fit bar and the verdict line, because a card whose model's data is gone has no fit
   * to judge; the name is muted with it, so the card reads as a reference and not as a model.
   */
  readonly archivedLine?: string;
  /** Draws a state without the pointer (the specimen). */
  readonly forceState?: string;
  readonly className?: string;
}

/**
 * For a curated set of six or fewer (first-run suggestions, the Models grid); a long list uses
 * rows. The action sits top right so every footer is one line (models.html). Selected: an
 * `iris-soft` wash and an iris border at 55 %. A model that does not fit shows its verdict in
 * `bad-fg`.
 */
export function ModelCard({
  state,
  name,
  repo,
  fit,
  verdict,
  sizeText,
  measured,
  tags,
  action,
  downloading,
  description,
  progress,
  selected = false,
  onOpen,
  stateLabel,
  archivedLine,
  forceState,
  className,
}: ModelCardProps) {
  return (
    <article
      aria-current={selected ? true : undefined}
      data-ib-force={forceState}
      className={cn(
        'relative grid min-w-0 content-start gap-3 rounded-xl border border-line bg-surface p-4 text-left shadow-hi transition-colors duration-(--ib-duration-fast) hover:border-line-strong aria-[current=true]:border-[color-mix(in_srgb,var(--ib-iris)_55%,transparent)] aria-[current=true]:bg-[linear-gradient(var(--ib-iris-soft),var(--ib-iris-soft)),var(--ib-surface)]',
        className,
      )}
    >
      <div className="flex min-w-0 items-start gap-2.5">
        <StateGlyph name={state} progress={progress} className="mt-0.5" />
        <div className="min-w-0 flex-1">
          <h3 className={cn('m-0 block truncate text-md leading-5 font-medium', archivedLine !== undefined && 'text-fg-2')} title={name}>
            {onOpen === undefined ? (
              name
            ) : (
              <button type="button" onClick={onOpen} className={OPEN_BUTTON}>
                {name}
              </button>
            )}
          </h3>
          {repo === '' ? null : (
            <span className="block truncate font-mono text-code leading-[18px] text-fg-3" title={repo}>
              {repo}
            </span>
          )}
          {stateLabel === undefined ? null : <span className="sr-only">{stateLabel}</span>}
        </div>
        {action === undefined ? null : <div className="relative z-1 flex-none">{action}</div>}
      </div>
      {archivedLine === undefined ? (
        <>
          <FitBar gpuGb={fit.gpuGb} ramGb={fit.ramGb} doesNotFit={fit.doesNotFit} markGb={fit.markGb} label={fit.label} />
          <div className="flex min-w-0 items-start gap-2 tabular-nums">
            <FitLabel tone={verdict.tone} label={verdict.label} detail={verdict.detail} className="min-w-0" />
            {sizeText === undefined ? null : <span className="ml-auto whitespace-nowrap text-fg-2">{sizeText}</span>}
          </div>
          {measured === undefined ? null : (
            <p className="m-0 min-w-0 text-xs leading-[18px] text-fg-3 tabular-nums [overflow-wrap:anywhere]" data-measured title={measured.hint}>
              {measured.text}
            </p>
          )}
        </>
      ) : (
        <p className="m-0 truncate text-sm leading-[18px] text-fg-3" data-archived-line title={archivedLine}>
          {archivedLine}
        </p>
      )}
      {downloading === undefined && description !== undefined ? (
        <div className="min-w-0 text-xs leading-[18px] text-fg-3">{description}</div>
      ) : downloading === undefined ? (
        <div className="flex flex-wrap items-center gap-1.5 border-t border-line pt-3">
          {tags.map((tag) =>
            typeof tag === 'string' ? (
              <Tag key={tag}>{tag}</Tag>
            ) : (
              <Tag key={tag.label} missing>
                {tag.label}
              </Tag>
            ),
          )}
        </div>
      ) : (
        <div className="grid gap-1.5 border-t border-line pt-3">{downloading}</div>
      )}
    </article>
  );
}
