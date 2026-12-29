import { cva, type VariantProps } from 'class-variance-authority';
import { useEffect, useState, type ComponentProps, type MouseEvent } from 'react';
import { cn } from '#lib/utils';

/** The tint of a line goes past its words, on both sides. */
export const bleed =
  'hover:shadow-[0.75rem_0_var(--accent),-0.75rem_0_var(--accent)] focus-visible:shadow-[0.75rem_0_var(--surface-strong),-0.75rem_0_var(--surface-strong)]';

const styles = cva(
  // Labels wrap between words, never inside one.
  'inline-flex max-w-full cursor-pointer items-center justify-center rounded-sm border border-transparent text-center text-sm font-medium wrap-normal text-balance disabled:cursor-default disabled:opacity-50 aria-disabled:cursor-default aria-disabled:opacity-50 data-waiting:opacity-100!',
  {
    variants: {
      variant: {
        default: 'bg-primary text-primary-foreground hover:bg-primary/85 active:bg-primary/75',
        outline: 'border-input bg-background text-foreground hover:bg-accent active:bg-surface-strong',
        soft: 'bg-secondary text-foreground hover:bg-surface-strong active:bg-edge',
        ghost: 'bg-transparent text-muted-foreground hover:bg-accent hover:text-foreground active:bg-surface-strong',
        link: 'bg-transparent text-muted-foreground underline underline-offset-3 hover:bg-transparent hover:text-foreground active:text-muted-foreground',
        // Red is a word here, not a ground: the button of a surface that is filled is the one that sends.
        destructive: 'border-input bg-background text-destructive hover:bg-accent active:bg-surface-strong',
      },
      size: {
        // One line of 20 px and its outline make a control of 32.
        default: 'gap-2 px-3 py-1.25',
        icon: 'size-8 shrink-0 p-0',
        // One line of a list: it carries foreign text, so it may break anywhere.
        row: `w-full justify-start gap-2 px-0 py-2 text-left font-normal text-wrap wrap-anywhere text-foreground ${bleed}`,
      },
    },
    defaultVariants: { size: 'default' },
  },
);

type Variants = VariantProps<typeof styles>;
export type Variant = NonNullable<Variants['variant']>;

/**
 * For an action that cannot be taken back, when its button takes the place of the one just pressed:
 * the second click of a double click is not the answer. The keyboard reports no count.
 */
export const firstClick = (act: () => void) => (e: MouseEvent) => {
  if (e.detail < 2) act();
};

/** A reply that comes at once changes no word. */
function useLate(waits: boolean) {
  const [late, setLate] = useState(false);
  useEffect(() => {
    if (!waits) return;
    const timer = setTimeout(() => setLate(true), 300);
    return () => {
      clearTimeout(timer);
      setLate(false);
    };
  }, [waits]);
  return waits && late;
}

/** The variant is required: a surface names its one `default` action, nothing becomes it by position.
 *  `waiting` is what it says while what it asked for is on its way: it stays full, as wide, and takes no other click. */
export function Button({
  variant,
  size,
  className,
  type = 'button',
  waiting,
  children,
  ...props
}: ComponentProps<'button'> & { variant: Variant; size?: Variants['size']; waiting?: string | false }) {
  const late = useLate(!!waiting);
  return (
    <button
      data-variant={variant}
      type={type}
      className={cn(styles({ variant, size }), className)}
      {...props}
      {...(waiting && {
        'data-waiting': '',
        'aria-disabled': true,
        'aria-label': late ? undefined : props['aria-label'],
        onClick: (e: MouseEvent) => e.preventDefault(),
      })}
    >
      {late ? (
        <span className="relative inline-flex">
          <span aria-hidden className="invisible inline-flex items-center justify-center gap-2">
            {children}
          </span>
          {/* Longer words go over the sides of the button. They never widen it. */}
          <span className="absolute inset-0 flex items-center justify-center whitespace-nowrap">
            <span className="appear">{waiting}</span>
          </span>
        </span>
      ) : (
        children
      )}
    </button>
  );
}
