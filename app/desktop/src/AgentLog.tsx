import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from 'react';
import { Button } from '#components/ui/button';
import { kinds } from './activity';
import type { AgentExactRef } from './agents';
import type { Scope } from './desktop';
import { exchange, type AgentEvent } from './dialogue';

type Journal = { events: AgentEvent[]; earlier: boolean; live: boolean };

const clock = new Intl.DateTimeFormat('fr-FR', { timeStyle: 'medium' });

/** Mounted only while the board still attests this exact worker and its private root. */
export function AgentLog({ scope, identity, root }: {
  scope: Scope;
  identity: AgentExactRef;
  root: string;
}) {
  const [page, setPage] = useState<Journal>();
  const [paused, setPaused] = useState(false);
  const [failed, setFailed] = useState(false);
  const list = useRef<HTMLDivElement>(null);
  const lastHeight = useRef(0);
  const inFlight = useRef<Promise<Journal> | null>(null);
  const read = useEffectEvent(async (): Promise<Journal> => {
    const { epoch, memberId: thread, generation } = identity;
    const { events, earlier, live } = await exchange(scope, 'agent-history', {
      epoch, target: { thread, generation, root },
    });
    return { events: events ?? [], earlier: !!earlier, live };
  });

  // One request at a time, independent of the board refresh. A pause freezes the
  // visible window even if a pending read completes and would evict its oldest row.
  useEffect(() => {
    if (paused || failed) return;
    let active = true;
    let timer: number | undefined;
    async function refresh() {
      try {
        const next = await (inFlight.current ??= read().finally(() => { inFlight.current = null; }));
        if (!active) return;
        setPage(next);
        if (next.live) timer = window.setTimeout(refresh, 2000);
      } catch {
        if (active) setFailed(true);
      }
    }
    void refresh();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [paused, failed]);

  useLayoutEffect(() => {
    const el = list.current;
    if (!el || paused) return;
    const follow = () => {
      lastHeight.current = el.scrollHeight - el.clientHeight;
      el.scrollTop = lastHeight.current;
    };
    follow();
    const observer = new ResizeObserver(follow);
    observer.observe(el);
    const entries = el.querySelector('ol');
    if (entries) observer.observe(entries);
    return () => observer.disconnect();
  }, [page, paused]);

  return (
    <section className="grid min-w-0 gap-2 rounded-xl border p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="m-0 text-sm/5 font-semibold">Journal du fil</h3>
          <p role="status" className="m-0 text-xs/5 text-muted-foreground">
            {failed ? 'Actualisation interrompue' : paused ? 'Lecture en pause' : !page ? 'Chargement…'
              : !page.live ? 'Fil inactif' : 'En direct · toutes les 2 s'}
          </p>
        </div>
        {failed ? (
          <Button variant="outline" onClick={() => { setPaused(false); setFailed(false); }}>Réessayer</Button>
        ) : page?.live && (
          <Button variant="outline" onClick={() => setPaused(!paused)}>{paused ? 'Reprendre' : 'Pause'}</Button>
        )}
      </div>
      {page?.earlier && <p className="m-0 text-xs/5 text-muted-foreground">40 derniers événements</p>}
      <div
        ref={list}
        role="region"
        aria-label="Journal du fil"
        tabIndex={0}
        className="h-[clamp(14rem,48vh,28rem)] overflow-y-auto overscroll-contain rounded-md focus-visible:-outline-offset-2"
        onScroll={e => {
          const el = e.currentTarget;
          // A resize may deliver scroll before ResizeObserver has repinned the list.
          const bottom = el.scrollHeight - el.clientHeight;
          if (page?.live && bottom === lastHeight.current && bottom - el.scrollTop > 24) setPaused(true);
        }}
      >
        {page && !page.events.length && <p className="text-sm/5 text-muted-foreground">Aucun événement pour ce fil.</p>}
        <ol className="m-0 list-none divide-y p-0">
          {page?.events.map(event => {
            const at = Date.parse(event.at);
            return (
              <li key={event.seq} className="grid gap-1 py-2.5">
                <div className="flex items-baseline gap-2 text-xs/5 text-muted-foreground">
                  <time dateTime={event.at} title={event.at} className="font-mono tabular-nums">
                    {Number.isFinite(at) ? clock.format(at) : 'Heure inconnue'}
                  </time>
                  <span>{kinds[event.kind] ?? 'Activité'}</span>
                </div>
                <p className="m-0 text-sm/5 whitespace-pre-wrap text-foreground">{event.text}</p>
              </li>
            );
          })}
        </ol>
      </div>
    </section>
  );
}
