import type { ComponentProps } from 'react';

import { Tag } from '../ui/Tag';
import { StateGlyph } from './StateGlyph';

type EngineBadgeProps = Omit<ComponentProps<'span'>, 'children'> &
  (
    | { readonly state?: 'installed'; readonly label: string }
    | { readonly state: 'update'; readonly label: string; readonly updateLabel: string }
    | { readonly state: 'missing'; readonly label: string }
    | { readonly state: 'broken'; readonly label: string }
  );

/**
 * An engine is a name, never a colour or a logo. States: installed, update available (a 6 px iris
 * dot that says so to a screen reader), not installed (dashed), broken (the failed glyph).
 */
export function EngineBadge(props: EngineBadgeProps) {
  const { label, className } = props;
  const state = props.state ?? 'installed';
  const rest: ComponentProps<'span'> = { className };
  if (state === 'missing') return <Tag {...rest} missing>{label}</Tag>;
  return (
    <Tag {...rest}>
      {state === 'broken' ? <StateGlyph name="failed" size={12} /> : null}
      {label}
      {props.state === 'update' ? (
        <span role="img" aria-label={props.updateLabel} className="size-1.5 rounded-full bg-iris" />
      ) : null}
    </Tag>
  );
}
