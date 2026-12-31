import type { ReactNode, Ref } from 'react';
import { cn } from '#lib/utils';
import { dateLabel } from '../board';
import type { AnswerKeys } from '../Decision';
import { singleKeys } from '../singleKeys';
import { Beside } from './request';

/** The mark of the Chief: 28 px beside the headline, 20 px before each of its messages. */
function Mark({ large }: { large?: boolean }) {
  return (
    <span
      aria-hidden
      className={cn(
        'inline-flex shrink-0 items-center justify-center bg-surface-strong font-mono font-bold tracking-tight text-foreground',
        large ? 'size-7 rounded-md text-base' : 'size-5 rounded-sm text-[0.6875rem]',
      )}
    >
      f_
    </span>
  );
}

/** Who speaks, and when. */
export function Signed({ at, now }: { at?: string | number | null; now: string }) {
  return (
    <h3 className="mb-1 flex items-center gap-2 text-sm font-medium text-foreground">
      <Mark />
      Chief
      {at != null && <time>{dateLabel(at, now)}</time>}
    </h3>
  );
}

/**
 * What waits for the owner, counted, then one request at a time. With columns it stays at the top of the
 * first one and the conversation goes on under it. On one page it is a message of the conversation.
 */
export function Opening({
  headline,
  heading,
  asked,
  keys,
  leftOut,
  told,
  label,
  beside,
  brief,
  write,
  end,
  children,
}: {
  headline: string;
  heading: Ref<HTMLHeadingElement>;
  /** The id of what is asked: a screen reader says it after the headline. */
  asked?: string;
  /** The digits of the answers act from the headline, while a single key can act there. The one that is picked comes back into view. */
  keys: AnswerKeys;
  /** The requests that this reading does not hold. */
  leftOut?: ReactNode;
  /** What became of the last answer, once another request took its place. */
  told?: string | null;
  /** The name of the request, for a screen reader. */
  label: string;
  beside: Beside;
  /** What moved is told in the same column: the request has fewer words. */
  brief?: boolean;
  /** Goes to the field under it, which comes alive. */
  write?: () => void;
  /** At the end of the headline. */
  end?: ReactNode;
  /** The request. */
  children?: ReactNode;
}) {
  return (
    <section data-part="opening" data-brief={brief || undefined} aria-live="off" className="group/decision">
      <div data-part="head">
        <Mark large />
        <h1
          ref={heading}
          tabIndex={-1}
          aria-describedby={asked}
          className="outline-none"
          onKeyDown={(e) => {
            if (/^[1-9]$/.test(e.key) && singleKeys()) keys.current?.(e);
            if (e.key !== 'Enter' || !write) return;
            e.preventDefault();
            write();
          }}
        >
          {headline}
        </h1>
        {end}
      </div>
      {leftOut && <p className="m-0 border-b border-border px-(--inset) py-3">{leftOut}</p>}
      {told && <p className="m-0 border-b border-border px-(--inset) py-3">{told}</p>}
      {children && (
        <section id="priority" data-part="priority" aria-label={label} className="border-b border-border px-(--inset) pt-6 pb-4">
          <Beside.Provider value={beside}>{children}</Beside.Provider>
        </section>
      )}
    </section>
  );
}
