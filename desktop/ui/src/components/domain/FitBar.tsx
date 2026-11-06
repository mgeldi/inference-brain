import { cn } from '../../lib/cn';
import { pct } from '../../lib/format';
import { FIT_SCALE_GB, GPU_MARK_GB, fitBarGeometry } from './memory';

interface FitBarProps {
  /** Weights on the GPU, in GB. */
  readonly gpuGb: number;
  /** Weights in system memory, in GB. */
  readonly ramGb: number;
  /** This engine cannot run the model: the RAM part is `mem-over`, not `mem-offload`. */
  readonly doesNotFit?: boolean;
  readonly scaleGb?: number;
  readonly markGb?: number;
  /** Reads the numbers: "22.1 GB on GPU, 0 GB in system memory". */
  readonly label: string;
  readonly className?: string;
}

/**
 * The placement of a whole model at one fixed scale with a 1 px tick at the GPU's size (4 px above
 * and below), so rows compare directly. 6 px high, ends rounded to 3. It is paired with the fit
 * verdict in words, never alone.
 */
export function FitBar({ gpuGb, ramGb, doesNotFit = false, scaleGb = FIT_SCALE_GB, markGb = GPU_MARK_GB, label, className }: FitBarProps) {
  const { gpuPct, ramPct, markPct } = fitBarGeometry(gpuGb, ramGb, scaleGb, markGb);
  return (
    <span
      role="img"
      aria-label={label}
      className={cn('relative flex h-1.5 min-w-0 gap-0.5 rounded-[3px] bg-mem-free', className)}
    >
      {gpuPct > 0 ? (
        <i
          className={cn('block h-full flex-none rounded-l-[3px] bg-mem-weights', ramPct === 0 && 'rounded-r-[3px]')}
          style={{ width: pct(gpuPct) }}
        />
      ) : null}
      {ramPct > 0 ? (
        <i
          className={cn('block h-full flex-none rounded-r-[3px]', doesNotFit ? 'bg-mem-over' : 'bg-mem-offload', gpuPct === 0 && 'rounded-l-[3px]')}
          style={{ width: pct(ramPct) }}
        />
      ) : null}
      <i aria-hidden="true" className="absolute -top-1 -bottom-1 w-px bg-mem-mark" style={{ left: pct(markPct) }} />
    </span>
  );
}
