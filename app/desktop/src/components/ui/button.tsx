import { cva, type VariantProps } from 'class-variance-authority';
import { useEffect, useLayoutEffect, useRef, useState, type ComponentProps, type MouseEvent } from 'react';
import { flushSync } from 'react-dom';
import { Turning } from '#components/turning';
import { cn } from '#lib/utils';

const styles = cva(
  // Labels wrap between words, never inside one.
  'inline-flex max-w-full cursor-pointer items-center justify-center rounded-md border border-transparent text-center text-sm font-medium wrap-normal text-balance disabled:cursor-default disabled:opacity-50 aria-disabled:cursor-default aria-disabled:opacity-50 data-waiting:relative data-waiting:opacity-100!',
  {
    variants: {
      variant: {
        default: 'bg-primary text-primary-foreground shadow-(--main-depth) hover:bg-primary-hover',
        outline: 'border-(--control-edge) bg-control bg-clip-padding text-foreground shadow-(--control-depth) hover:bg-control-hover',
        ghost: 'bg-transparent text-muted-foreground hover:bg-accent hover:text-foreground',
        link: 'bg-transparent text-muted-foreground underline underline-offset-3 decoration-muted-foreground/60 hover:text-foreground',
        // Red is a word and a line here, not a ground: the button of a surface that is filled is the one that sends.
        destructive: 'border-destructive/45 bg-transparent contrast-more:border-destructive text-destructive hover:bg-accent',
      },
      size: {
        // One line of 20 px and its outline make a control of 32.
        default: 'gap-2 px-3 py-1.25',
        icon: 'size-8 shrink-0 p-0',
        // One line of a list: it carries foreign text, so it may break anywhere.
        row: 'bleed w-full justify-start gap-2 px-0 py-2 text-left font-normal text-wrap wrap-anywhere text-foreground',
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
export const firstClick = (act: (e: MouseEvent) => unknown) => (e: MouseEvent) => (e.detail < 2 ? act(e) : undefined);

/**
 * True while what an act gave is on its way. One that gives no promise is over at once. Its end shows in the same update
 * as what came of it: a later one, which a busy browser puts off, would let a press fall on a button that looks free.
 */
export function useFollowed(): [boolean, (given: unknown) => void] {
  const [going, set] = useState(false);
  return [
    going,
    (given) => {
      if (!(given instanceof Promise)) return;
      set(true);
      void given.finally(() => flushSync(() => set(false)));
    },
  ];
}

/** A reply that comes at once changes no word. */
export function useLate(waits: boolean) {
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

/** What an act waits for, once that can last. The button and the line beside it (`waiting-line.tsx`) read the same one. */
export interface Wait {
  /** When it left. Nothing once its call is over and nobody knows what became of it. */
  since?: number;
  /** What goes on, and whether one can leave. */
  says: string;
  /** What is said instead, once Fleet was asked again or went silent. */
  doubt?: string;
  /** Whether its receipt is being read. */
  reading?: boolean;
  /** Reads the receipt. It never sends again. What sent nothing has none, and says its seconds alone. */
  check?: () => void;
}

/** Whether something has gone on for `ms`. It is right from the first look at a page that one comes back to. */
export function usePast(since: number | undefined, ms: number) {
  const [past, set] = useState<number>();
  useEffect(() => {
    if (since === undefined) return;
    const timer = setTimeout(() => set(since), since + ms - Date.now());
    return () => clearTimeout(timer);
  }, [since, ms]);
  return since !== undefined && (past === since || Date.now() - since >= ms);
}

/**
 * Whether a press falls: it was meant for what stood here a moment ago, and other acts have just taken its place by
 * themselves. The keyboard, which reports no count, is not concerned, nor is a dialog of these acts, which has not moved.
 */
export function useFalls(acts: unknown) {
  const last = useRef({ acts, since: 0 });
  useLayoutEffect(() => {
    if (last.current.acts !== acts) last.current = { acts, since: Date.now() };
  }, [acts]);
  return (e: MouseEvent) => e.detail > 0 && Date.now() - last.current.since < 300 && e.currentTarget.contains(e.target as Node);
}

/** The variant is required: a surface names its one `default` action, nothing becomes it by position.
 *  A press that gives a promise makes the button wait for it. A surface that sends otherwise, as a form does, says so
 *  with `waiting`. It then stays pressed, as wide, and takes no other click, and it keeps the focus. Past a moment, or
 *  `atOnce` when it leads to a page, it is full again and a mark turns on it, beside the word (`waiting`, or `during`)
 *  when there is room for both. With a `wait`, it reads the receipt instead once that lasts. */
export function Button({
  variant,
  size,
  className,
  type = 'button',
  waiting,
  during = 'Un instant…',
  atOnce,
  wait,
  onClick,
  children,
  ...props
}: ComponentProps<'button'> & { variant: Variant; size?: Variants['size']; waiting?: string | false; during?: string; atOnce?: boolean; wait?: Wait }) {
  const [going, follow] = useFollowed();
  const check = wait?.check;
  const long = usePast(check && wait.since, 15_000);
  const checks = !!check && (long || wait.doubt !== undefined);
  const falls = useFalls(checks);
  const word = checks ? wait.reading && 'Lecture du reçu…' : waiting || (going && during);
  const said = useLate(!!word);
  const late = said || (!!word && !!atOnce && !checks);
  const row = size === 'row';
  const act = checks ? (
    <span className="grid w-full grid-cols-1 justify-items-center">
      <span aria-hidden className="invisible col-start-1 row-start-1 inline-flex items-center justify-center gap-2">
        {children}
      </span>
      {/* Nothing moves under a finger: where the act is too narrow for these words, they take two lines, and it stays as high. */}
      <span className="col-start-1 row-start-1 self-center pointer-coarse:w-0 pointer-coarse:min-w-full pointer-coarse:leading-4">Vérifier l’envoi</span>
    </span>
  ) : (
    children
  );
  return (
    <button
      data-variant={variant}
      type={type}
      className={cn(styles({ variant, size }), className)}
      {...props}
      {...(!!word && {
        // Pressed until its mark comes.
        'data-waiting': late ? 'late' : '',
        'aria-disabled': true,
        'aria-label': late && !row ? undefined : props['aria-label'],
      })}
      {...(checks && { 'aria-label': undefined, 'aria-haspopup': undefined, 'aria-disabled': !!word || undefined })}
      // What opens a menu does it before the click, or with an arrow.
      {...((!!word || checks) && { disabled: undefined, onMouseDown: undefined, onKeyDown: undefined })}
      onClick={(e) => {
        const fell = falls(e);
        if (word || checks || fell) e.preventDefault();
        if (word || fell) return;
        if (checks) check();
        else follow(onClick?.(e));
      }}
    >
      {!late ? (
        act
      ) : row ? (
        <>
          {act}
          {/* In the tint past its words, so that none of them moves. */}
          <Turning className="absolute top-1/2 -right-2.75 size-2.5 -translate-y-1/2" />
        </>
      ) : (
        <>
          <span aria-hidden className="invisible inline-flex items-center justify-center gap-2">
            {act}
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
