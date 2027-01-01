import type { ReactNode, Ref } from 'react';
import { cn } from '#lib/utils';
import { dateLabel } from '../board';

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

/** Head of the Chief conversation beside a page or in phone « Échange ». */
export function Opening({
  headline,
  heading,
  write,
  end,
}: {
  headline: string;
  heading: Ref<HTMLHeadingElement>;
  /** Goes to the field under it. */
  write?: () => void;
  /** At the end of the headline. */
  end?: ReactNode;
}) {
  return (
    <section data-part="opening" aria-live="off" className="group/decision">
      <div data-part="head">
        <Mark large />
        <h1
          ref={heading}
          tabIndex={-1}
          className="outline-none"
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || !write) return;
            e.preventDefault();
            write();
          }}
        >
          {headline}
        </h1>
        {end}
      </div>
    </section>
  );
}
