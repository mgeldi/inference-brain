// A figure that goes over to its new value instead of jumping: the number a person watches while the
// model answers. The page holds the true value at every moment; only the picture takes half a second.
import { useLayoutEffect, useRef } from 'react';

import { isWindowHidden } from '../../lib/windowState';
import { BLEND_MS, easeOut } from '../charts/glide';

interface RollingNumberProps {
  readonly value: number;
  readonly format: (value: number) => string;
}

/** The number, as text. */
export function RollingNumber({ value, format }: RollingNumberProps) {
  const node = useRef<HTMLSpanElement | null>(null);
  const shown = useRef(value);
  const write = useRef(format);
  write.current = format;
  useLayoutEffect(() => {
    const element = node.current;
    const from = shown.current;
    if (element === null || from === value) return undefined;
    const still = isWindowHidden() || getComputedStyle(element).getPropertyValue('--ib-duration-moderate').trim() === '0ms';
    if (still) {
      shown.current = value;
      return undefined;
    }
    const start = performance.now();
    let frame = 0;
    const step = (now: number): void => {
      const progress = easeOut((now - start) / BLEND_MS);
      shown.current = progress >= 1 ? value : from + (value - from) * progress;
      element.textContent = write.current(shown.current);
      if (progress < 1) frame = requestAnimationFrame(step);
    };
    step(start);
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [value]);
  return <span ref={node}>{format(value)}</span>;
}
