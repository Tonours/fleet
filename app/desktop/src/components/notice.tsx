import { TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';

/** One line under the bar, above every column: what to know before reading them. */
export function Notice({ children }: { children: ReactNode }) {
  return (
    <div className="flex items-start gap-2 border-b border-border px-(--inset) py-2.5 text-sm/5 text-pretty wrap-anywhere text-foreground">
      <TriangleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-warning" />
      <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">{children}</div>
    </div>
  );
}
