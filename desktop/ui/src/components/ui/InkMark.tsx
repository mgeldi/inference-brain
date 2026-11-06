import { cn } from '../../lib/cn';

/**
 * The brand mark as the workspace button draws it: a 20 px ink badge with a 5 px corner and the
 * glyph cut out in the ground colour. Decoration: the button or the heading beside it carries the
 * product name.
 */
export function InkMark({ className }: { readonly className?: string }) {
  return (
    <span aria-hidden="true" className={cn('grid size-5 flex-none place-items-center rounded-[5px] bg-fg', className)}>
      <svg viewBox="0 0 64 64" width="14" height="14" aria-hidden="true">
        <path className="fill-ground" d="M30.5 12.5C22 10.5 13 15.5 13 24c-5.5 3.5-5.5 12.5 0 16 0 8.5 9 13.5 17.5 11.5Z" />
        <path
          className="fill-ground"
          d="M33.5 28C38 19 46 12.5 57 11c-3.5 6.5-10 13-23.5 19.5ZM33.5 35.5c6-6.5 13.5-10 22.5-10-4 5.5-11 10-22.5 13ZM33.5 43.5c6-4 12.5-5.5 19.5-4.5-4 4.5-10.5 7.5-19.5 8.5Z"
        />
      </svg>
    </span>
  );
}
