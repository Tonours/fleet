import type { ReactNode } from 'react';

/** One line above the field: what stops it and what waits in it, then the way to what waits for the owner. */
export function FootLine({ children }: { children: ReactNode }) {
  return (
    <div
      data-part="line"
      className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 text-sm/5 not-empty:pb-2"
    >
      {children}
    </div>
  );
}
