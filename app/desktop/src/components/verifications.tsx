import type { ComponentProps } from 'react';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { Command } from './command';
import { quoted } from '../holds';
import { checkRecourse, hostOf, type Target, type VerificationItem } from '../board';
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
  refresh,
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
    refresh: () => void;
    target: Target;
    /** Prepares a message to the Chief about it. */
    talk?: () => void;
    /** A message waits in the field: its button is the one to press. */
    written?: boolean;
    /** Puts it back in the line that counts the checks. */
    close: () => void;
  }) {
  const effect = item.kind === 'unknown' && item.id ? quoted(item.id) : undefined;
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
      {effect ? (
        <div className={cn(prose, 'mt-2 min-w-0')}>
          <h3 className="text-sm font-semibold">Fleet ne sait pas si c’est fait</h3>
          <p>Ne relance pas l’envoi. Sur {hostOf(target)}, lis la demande, puis vérifie le résultat à la source, par exemple sur GitHub.</p>
          <Command of="Lire la demande" text={`fleet context --proposal ${effect}`} />
          <p className="mt-3">Si tu as vérifié que l’action a abouti, dis-le à Fleet.</p>
          <Command of="Action confirmée" text={`fleet settle ${effect} done`} />
          <p className="mt-3">Si tu as vérifié qu’elle a échoué, signale l’échec.</p>
          <Command of="Échec confirmé" text={`fleet settle ${effect} failed`} />
        </div>
      ) : (
        <p className={cn(prose, 'mt-2')}>
          {why}
          {!open && ' ' + checkRecourse(target)}
        </p>
      )}
      <Acts {...line}>
        {effect && <Button variant="outline" onClick={refresh}>Vérifier</Button>}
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
