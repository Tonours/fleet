import { TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { Button } from './ui/button';

export interface Stop {
  cause: string;
  /** Only when reading again can help. */
  retry?: () => void;
  busy?: boolean;
}

/** What stops Fleet, above the field or over a list: the cause, what is kept, and the way out. */
export function Stopped({
  cause,
  kept = false,
  retry,
  busy,
  children,
}: Stop & {
  /** A draft of the owner waits here. */
  kept?: boolean;
  /** Its other ways out. */
  children?: ReactNode;
}) {
  return (
    <div data-part="stopped" className="flex min-w-0 flex-wrap items-baseline gap-x-2 text-sm/5">
      <p role="status" className="m-0 min-w-0 text-foreground">
        <TriangleAlert aria-hidden className="mr-2 inline size-4 align-[-0.2em] text-warning" />
        {cause}
        {kept && <span data-part="draft-preserved"> Ton brouillon est gardé.</span>}
      </p>
      {retry && (
        <Button variant="link" className="border-0 p-0 text-foreground" aria-disabled={busy} onClick={retry}>
          Réessayer
        </Button>
      )}
      {children}
    </div>
  );
}
