import type { ReactNode } from 'react';
import { host } from '../phone';

/**
 * One line at most above the field: what stops it and what waits in it, else what waits for the owner, else what waits to leave, else who works.
 * A finger on it leaves the focus where it is: the field would move with the focus, and the line from under the finger.
 */
export function FootLine({ children }: { children: ReactNode }) {
  return (
    <div
      data-part="line"
      onMouseDown={(e) => {
        if (host) e.preventDefault();
      }}
      className="foot-line flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 text-sm/5 not-empty:pb-2"
    >
      {children}
    </div>
  );
}
