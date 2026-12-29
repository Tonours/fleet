import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import type { Reading } from './desktop';
import { standing, type Improving } from './factory';
import { Live, PullButton } from './OrderFlow';

interface Props {
  all: Improving[];
  board: Reading;
  skew: number;
  offline: boolean;
  answer: (thread?: string) => (() => void) | undefined;
  work: (thread?: string) => (() => void) | undefined;
}

/** The rules of the factory change through one agent and its PR: its line has no five steps to show. */
export function Improvements({ all, board, skew, offline, answer, work }: Props) {
  return (
    <ul aria-label="Améliorations" className="order-rows">
      <li aria-hidden className="order-row order-heads">
        <span>Amélioration de l’usine</span>
        <span>Son agent</span>
        <span>Maintenant</span>
      </li>
      {all.map((each) => {
        const { one, member } = each;
        const { text, over, ready, mine } = standing(each, board);
        const reach = answer(member.id);
        const { pr } = member;
        return (
          <li key={one.id} className="order-row">
            <button type="button" className="order-pick" aria-disabled={!work(member.id) || undefined} onClick={() => work(member.id)?.()}>
              <span className="truncate text-base">{one.title}</span>
              <span className="shrink-0 text-muted-foreground">
                {one.target}
                {pr && ` #${pr.number}`}
              </span>
              <span className="sr-only">, ouvrir son agent</span>
            </button>
            <span className="min-w-0 text-muted-foreground">{!offline && <Live member={member} skew={skew} />}</span>
            <span className="order-doing">
              {(ready || over) && pr?.url ? (
                <PullButton pr={{ number: pr.number, url: pr.url }} merge={ready} short />
              ) : reach ? (
                <Button variant="outline" className="py-0.25" onClick={reach}>
                  Répondre
                </Button>
              ) : (
                <span className={cn('truncate', mine && 'font-medium')}>{text}</span>
              )}
            </span>
          </li>
        );
      })}
    </ul>
  );
}
