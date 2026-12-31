import { createContext, useContext, useState } from 'react';
import { Button } from '#components/ui/button';
import type { Scope } from './desktop';
import { Named, useAct } from './FactoryLine';
import { draftOf, sameAs, titleOf, type OrderDraft } from './factory';
import type { Orders } from './useOrders';
import { WaitingLine } from './waiting-line';

interface Desk {
  scope: Scope;
  orders: Orders;
  offline: boolean;
  /** Leads to the order that a draft became. */
  open: (id: string) => void;
  /** Takes in hand the one that has just started, while its owner reads on. */
  started: (id: string, name: string) => void;
}

/** Where the owner can start an order that a reply holds: the conversation of the Chief, when the daemon lets them act. */
export const Drafts = createContext<Desk | null>(null);

function Draft({ draft, desk: { scope, orders, offline, open, started } }: { draft: OrderDraft; desk: Desk }) {
  const { page, past } = orders;
  /** What this window started has its place at once, before the next reading. */
  const [made, setMade] = useState<string>();
  const { busy, wait, problem, send } = useAct(scope, (id) => {
    setMade(id);
    orders.act();
    started(id, titleOf(task) || slug);
  });
  const { project, repo, slug, task } = draft;
  const known = [...(page?.open ?? []), ...past.rows];
  /** One that was given up leaves its draft to start again. */
  const goes = made && !known.some(({ id, phase }) => id === made && phase === 'abandoned') ? made : undefined;
  const order = goes ?? known.find((one) => sameAs(one, draft))?.id;
  const takes = page?.projects.includes(project);
  return (
    <section aria-label={`Ordre écrit par le Chief : ${slug}`} data-part="order-draft" className="my-3 grid gap-3 rounded-lg border border-edge p-4">
      <p className="m-0 text-sm/5 text-muted-foreground">
        {order ? 'Ordre lancé' : 'Ordre à lancer'} · {[project, repo?.split('/').pop(), slug].filter(Boolean).join(' · ')}
      </p>
      <p className="m-0 whitespace-pre-wrap">{task}</p>
      {!order && page && !takes && <p className="m-0 text-sm/5 text-muted-foreground">Le projet {project} ne prend pas d’ordre.</p>}
      {!order && takes && <Named scope={scope} offline={offline} project={project} task={task} />}
      {order ? (
        <Button variant="outline" className="justify-self-start" onClick={() => open(order)}>
          Voir l’ordre
        </Button>
      ) : (
        takes && (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <Button
              variant="outline"
              atOnce
              waiting={busy && 'Lancement…'}
              wait={wait}
              disabled={offline}
              onClick={() => void send({ act: 'start', ...draft })}
            >
              Lancer sur {project}
            </Button>
            <WaitingLine wait={wait} problem={problem} />
          </div>
        )
      )}
    </section>
  );
}

/** A block of a reply: an order to start when it is one, whole, and the owner can. */
export function Block({ raw, text, lang }: { raw: string; text: string; lang?: string }) {
  const desk = useContext(Drafts);
  const draft = desk && lang === 'ordre' ? draftOf(raw, text) : undefined;
  if (desk && draft) return <Draft draft={draft} desk={desk} />;
  return <pre className="overflow-auto rounded-xl border border-border/70 bg-surface-subtle px-4 py-3 font-mono text-sm">{text}</pre>;
}
