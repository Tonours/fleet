import type { ComponentProps } from 'react';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { checkRecourse, type Target, type VerificationItem } from '../board';
import { doubt } from '../waiting';
import { Acts, Lead, prose } from './request';

/** The windows that say more than the reading does. */
interface Ways {
  openQueue?: () => void;
  /** Checks the repositories themselves. The reading only counts some of them. */
  openAccess?: () => void;
  /** Observes the agents themselves, at one time. The reading only names some of them. */
  openBlockages?: () => void;
}

/** A check, told as a request: its subject, what is not sure, then what the owner can do about it. */
export function Check({
  item,
  name,
  whole,
  target,
  headingId,
  openQueue,
  openAccess,
  openBlockages,
  talk,
  written,
  close,
  ...line
}: Ways &
  Pick<ComponentProps<typeof Lead>, 'name' | 'whole' | 'headingId'> &
  Pick<ComponentProps<typeof Acts>, 'next' | 'reach' | 'openAll'> & {
    item: VerificationItem;
    target: Target;
    /** Prepares a message to the Chief about it. */
    talk?: () => void;
    /** A message waits in the field: its button is the one to press. */
    written?: boolean;
    /** Puts it back in the line that counts the checks. */
    close: () => void;
  }) {
  const { asked, why } = doubt(item);
  const [way, open] = {
    unknown: ['Consulter la demande', openQueue] as const,
    proposal: ['Consulter la demande', openQueue] as const,
    blocked: ['Voir les agents bloqués', openBlockages] as const,
    trust: ['Voir les accès', openAccess] as const,
  }[item.kind];
  return (
    <>
      <Lead
        name={name}
        whole={whole}
        says={`${name ? ', à' : 'À'} vérifier\u00a0:`}
        asked={asked}
        headingId={headingId}
        aside={
          <Button variant="ghost" onClick={close}>
            Fermer
          </Button>
        }
      />
      <p className={cn(prose, 'mt-2')}>
        {why}
        {!open && ' ' + checkRecourse(target)}
      </p>
      <Acts {...line}>
        {talk && (
          <Button variant={written ? 'outline' : 'default'} onClick={talk}>
            M’en parler
          </Button>
        )}
        {open && (
          <Button variant="outline" onClick={open}>
            {way}
          </Button>
        )}
      </Acts>
    </>
  );
}
