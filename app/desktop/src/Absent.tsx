import { useRef } from 'react';
import { Page, type Place } from '#components/page';
import { Button } from '#components/ui/button';
import { draftsOf } from './AgentDialogue';
import { dated, hostOf } from './board';
import type { Scope } from './desktop';

/** A work in hand whose agent has left the reading. */
export interface Gone {
  /** Its tab. */
  id: string;
  thread: string;
  name: string;
}

const box = 'rounded-lg bg-secondary px-4 py-3 text-sm/5';

interface Ways {
  scope: Scope;
  read: () => unknown;
  /** Closes its tab. */
  drop: () => void;
  search: () => void;
}

/** What says that this reading does not have a work. What its owner wrote there stays, and nothing takes its place. */
export function Missing({ thread, scope, read, drop, search }: Ways & { thread?: string }) {
  const drafts = thread ? draftsOf(scope, thread) : [];
  return (
    <div data-part="missing" className="grid max-w-(--line) gap-4 py-6">
      <section className={box}>
        <h3 className="m-0 text-sm/5 font-medium text-foreground">Introuvable à la dernière lecture</h3>
        <p className="mt-1 mb-0 text-foreground">
          Fleet ne le voit plus. Il a pu être rangé depuis une autre fenêtre, ou {hostOf(scope.target)} n’a pas tout dit.
        </p>
        <p className="mt-1 mb-0">
          {drafts.length > 0 && 'Ce que tu avais écrit ici est gardé. '}Rien d’autre ne s’ouvre à sa place.
        </p>
      </section>
      {drafts.length > 0 && (
        <section className={box}>
          <h3 className="m-0 text-sm/5 font-normal text-muted-foreground">Pas encore envoyé :</h3>
          {drafts.map((words) => (
            <p key={words} className="mt-1 mb-0 whitespace-pre-wrap text-foreground">
              {words}
            </p>
          ))}
        </section>
      )}
      <div className="flex flex-wrap gap-2 phone:grid phone:*:min-h-11 beside:flex">
        <Button variant="default" during="Lecture…" onClick={read}>
          Lire à nouveau
        </Button>
        <Button variant="outline" onClick={drop}>
          Fermer l’onglet
        </Button>
        <Button variant="ghost" onClick={search}>
          Chercher dans les travaux finis
        </Button>
      </div>
    </div>
  );
}

/** The page of a work whose agent has left. */
export function Absent({ gone: { thread, name }, scope, read, drop, search, ...place }: Place & Ways & { gone: Gone }) {
  const heading = useRef<HTMLHeadingElement>(null);
  const { at } = scope.board;
  return (
    <Page {...place} label={`Discussion · ${name}`} title={name} state={`Introuvable ${dated('à', at, at)}`} heading={heading}>
      <div className="column scroller min-h-0 flex-1 overscroll-contain">
        <Missing thread={thread} scope={scope} read={read} drop={drop} search={search} />
      </div>
    </Page>
  );
}
