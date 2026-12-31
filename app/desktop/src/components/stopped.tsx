import { CircleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { host } from '../phone';
import { CopyButton } from './copy-button';
import { Button } from './ui/button';

export interface Stop {
  cause: string;
  /** Only when reading again can help. */
  retry?: () => unknown;
  /** What the owner can run where Fleet is, and what for. The day says it. */
  run?: { to: string; command: string };
}

/** The command that this window cannot run. The computer has it to paste: a phone only shows it. */
export const Run = ({ to, command, on }: NonNullable<Stop['run']> & { on: string }) => (
  <p className="m-0 min-w-0 text-sm/5">
    {to}, lance <code className="text-foreground select-all">{command}</code> sur {on}.
    {!host && <CopyButton compact value={command} label={`Copier ${command}`} />}
  </p>
);

/** What stops Fleet, above the field or over a list: the cause, what is kept, and the way out. */
export function Stopped({
  cause,
  kept = false,
  retry,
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
        <CircleAlert aria-hidden className="mr-2 inline size-4 align-[-0.2em] text-warning" />
        {cause}
        {kept && <span data-part="draft-preserved"> Ton brouillon est gardé.</span>}
      </p>
      {retry && (
        <Button variant="link" className="border-0 p-0 text-foreground" during="Nouvel essai…" onClick={retry}>
          Réessayer
        </Button>
      )}
      {children}
    </div>
  );
}
