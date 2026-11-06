import { cn } from '../../lib/cn';
import { endPoint, linePath, maxOf, runs, type Plot } from './path';

interface SparklineProps {
  readonly values: readonly (number | null)[];
  readonly width?: number;
  readonly height?: number;
  readonly className?: string;
}

/** Only beside the number it explains: a 1.5 px iris line, no axis, an end dot of radius 2.5. Decoration, hidden from assistive technology. */
export function Sparkline({ values, width = 96, height = 24, className }: SparklineProps) {
  const plot: Plot = { left: 1, right: width - 5, top: 3, bottom: height - 3 };
  const max = maxOf([values]);
  const drawn = runs(values, max, plot);
  const end = endPoint(drawn);
  return (
    <svg
      width={width}
      height={height}
      viewBox={`0 0 ${String(width)} ${String(height)}`}
      aria-hidden="true"
      focusable="false"
      className={cn('overflow-visible', className)}
    >
      <path d={linePath(drawn)} fill="none" strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" className="stroke-iris" />
      {end === null ? null : <circle cx={end.x} cy={end.y} r={2.5} strokeWidth={1.5} className="fill-iris stroke-surface" />}
    </svg>
  );
}
