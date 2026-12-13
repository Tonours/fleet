import { CircleCheck, CircleDashed, CircleDot, CircleX, TriangleAlert } from 'lucide-react';
import type { HTMLAttributes } from 'react';
import { cn } from '#lib/utils';

const tones = {
  // Reserved for a choice that waits for the person.
  attention: ['text-attention', CircleDot],
  warning: ['text-warning', TriangleAlert],
  destructive: ['text-destructive', CircleX],
  success: ['text-success', CircleCheck],
  muted: ['text-muted-foreground', CircleDashed],
} as const;

export type Tone = keyof typeof tones;
export type BadgeTone = Exclude<Tone, 'attention'>;

const soft: Record<BadgeTone, string> = {
  warning: 'bg-warning-soft',
  destructive: 'bg-destructive-soft',
  success: 'bg-success-soft',
  muted: 'bg-secondary',
};

type Props = HTMLAttributes<HTMLElement> & { as?: 'span' | 'p' } & (
    | { tone?: Tone; badge?: false }
    // The warm surface belongs to the pending decision, so a badge never takes its tone.
    | { tone?: BadgeTone; badge?: boolean }
  );

/**
 * A state told by its icon and its words. Colour only repeats it. Without a tone it
 * stays plain text. `badge` gives it a surface, for an exception in a list.
 */
export function StatusLabel({ tone, as: Tag = 'span', badge, className, children, ...props }: Props) {
  const [color, Icon] = tone ? tones[tone] : [];
  return (
    <Tag
      data-tone={tone}
      className={cn(
        color,
        badge && 'inline-block max-w-full rounded-sm px-1.5 text-xs/5 font-medium',
        badge && (tone ? soft[tone] : 'bg-secondary text-foreground'),
        className,
      )}
      {...props}
    >
      {Icon && <Icon className="mr-1.5 inline size-[1.1em] align-[-0.15em]" />}
      {children}
    </Tag>
  );
}
