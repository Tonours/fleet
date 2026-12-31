import { cva, type VariantProps } from 'class-variance-authority';
import { useEffect, useState, type ComponentProps, type MouseEvent } from 'react';
import { Turning } from '#components/turning';
import { cn } from '#lib/utils';

/** The tint of a line goes past its words, on both sides. */
export const bleed =
  'hover:shadow-[0.75rem_0_var(--accent),-0.75rem_0_var(--accent)] focus-visible:shadow-[0.75rem_0_var(--surface-strong),-0.75rem_0_var(--surface-strong)]';

const styles = cva(
  // Labels wrap between words, never inside one.
  'inline-flex max-w-full cursor-pointer items-center justify-center rounded-sm border border-transparent text-center text-sm font-medium wrap-normal text-balance disabled:cursor-default disabled:opacity-50 aria-disabled:cursor-default aria-disabled:opacity-50 data-waiting:relative data-waiting:opacity-100!',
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
export const firstClick = (act: () => unknown) => (e: MouseEvent) => (e.detail < 2 ? act() : undefined);

/** True while what an act gave is on its way. One that gives no promise is over at once. */
export function useFollowed(): [boolean, (given: unknown) => void] {
  const [going, set] = useState(false);
  return [
    going,
    (given) => {
      if (!(given instanceof Promise)) return;
      set(true);
      void given.finally(() => set(false));
    },
  ];
}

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
 *  A press that gives a promise makes the button wait for it. A surface that sends otherwise, as a form does, says so
 *  with `waiting`. It then stays full, as wide, and takes no other click, and it keeps the focus. Past a moment a mark
 *  turns on it, beside the word (`waiting`, or `during`) when there is room for both. */
export function Button({
  variant,
  size,
  className,
  type = 'button',
  waiting,
  during = 'Un instant…',
  onClick,
  children,
  ...props
}: ComponentProps<'button'> & { variant: Variant; size?: Variants['size']; waiting?: string | false; during?: string }) {
  const [going, follow] = useFollowed();
  const word = waiting || (going && during);
  const late = useLate(!!word);
  const row = size === 'row';
  return (
    <button
      data-variant={variant}
      type={type}
      className={cn(styles({ variant, size }), className)}
      {...props}
      {...(word
        ? {
            'data-waiting': '',
            disabled: undefined,
            'aria-disabled': true,
            'aria-label': late && !row ? undefined : props['aria-label'],
            onClick: (e: MouseEvent) => e.preventDefault(),
          }
        : { onClick: (e: MouseEvent<HTMLButtonElement>) => follow(onClick?.(e)) })}
    >
      {!late ? (
        children
      ) : row ? (
        <>
          {children}
          {/* In the tint past its words, so that none of them moves. */}
          <Turning className="absolute top-1/2 -right-2.75 size-2.5 -translate-y-1/2" />
        </>
      ) : (
        <>
          <span aria-hidden className="invisible inline-flex items-center justify-center gap-2">
            {children}
          </span>
          {/* One line. A word that has no room beside the mark goes to a second one, which nobody sees. */}
          <span data-part="waits" className="appear absolute inset-x-1.5 top-1/2 flex h-lh -translate-y-1/2 flex-wrap content-start justify-center gap-x-1.5 overflow-hidden whitespace-nowrap">
            <span className="flex h-lh items-center">
              <Turning />
            </span>
            {word}
          </span>
        </>
      )}
    </button>
  );
}
