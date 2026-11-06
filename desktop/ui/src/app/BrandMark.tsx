import { BRAND_NAME } from './brand';

interface BrandMarkProps {
  readonly className?: string;
}

/**
 * The brand mark: a brain hemisphere with a wing on a rounded badge. Drawn with design tokens only,
 * so it follows the theme. The geometry is that of assets/tray/inference-brain.svg.
 */
export function BrandMark({ className }: BrandMarkProps) {
  return (
    <svg viewBox="0 0 64 64" role="img" aria-label={BRAND_NAME} className={className}>
      <rect x="2" y="2" width="60" height="60" rx="15" className="fill-surface-2 stroke-line-strong" />
      <path
        d="M30.5 12.5 C22 10.5 13 15.5 13 24 C7.5 27.5 7.5 36.5 13 40 C13 48.5 22 53.5 30.5 51.5 Z"
        className="fill-fg"
      />
      <path
        d="M22 21.5 C25.2 23.6 25.2 28 22 30.2 M19.5 36.8 C23.5 37.8 25.8 40.8 24 44.5"
        className="fill-none stroke-surface-2"
        strokeWidth="2.6"
        strokeLinecap="round"
      />
      <path d="M33.5 28 C38 19 46 12.5 57 11 C53.5 17.5 47 24 33.5 30.5 Z" className="fill-fg" />
      <path d="M33.5 35.5 C39.5 29 47 25.5 56 25.5 C52 31 45 35.5 33.5 38.5 Z" className="fill-fg" />
      <path d="M33.5 43.5 C39.5 39.5 46 38 53 39 C49 43.5 42.5 46.5 33.5 47.5 Z" className="fill-fg" />
    </svg>
  );
}
