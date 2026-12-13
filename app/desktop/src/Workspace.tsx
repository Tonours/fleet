import { Search } from 'lucide-react';
import { Fragment, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import { dateLabel } from './board';
import { type Cursor, type Scope, type Space, keyOf, shortcuts, spaces } from './desktop';
import { Decision } from './Decision';
import { Help } from './Help';
import { type Draft, pendingId } from './decisions';
import { behindModal, openModal } from './modal';
import { ResultDialog } from './ResultDialog';
import type { Pull } from './proofs';
import { Planning } from './MissionPanel';
import { Conversation } from './Conversation';
import { useReturn } from './Return';
import type { Subject } from './dialogue';
import { Feed } from './Feed';
import { Reviews } from './Reviews';
import { Fleet, Personal } from './Work';

interface Props extends Scope {
  drafts: Map<string, Draft>;
  main: RefObject<HTMLElement | null>;
  context: RefObject<{ cursor?: Cursor; threads?: string[] }>;
  retry: () => void;
  /** The scroller is announced under the name of the space it shows. */
  announce: (space: string) => void;
}

type Position = { top: number; focus?: HTMLElement; anchor?: HTMLElement; offset?: number };

function remember(main: HTMLElement, focus?: HTMLElement): Position {
  const top = main.getBoundingClientRect().top;
  const bounds = focus?.getBoundingClientRect();
  // A changed line above a focused control can reflow even within one event.
  const anchor =
    bounds && bounds.bottom > top && bounds.top < main.getBoundingClientRect().bottom
      ? focus
      : [...main.querySelectorAll<HTMLElement>('.workspace > :not([hidden]) > [data-anchor]')].find(
          (el) => el.getBoundingClientRect().bottom > top,
        );
  return { top: main.scrollTop, focus, anchor, offset: anchor && anchor.getBoundingClientRect().top - top };
}

function restore(main: HTMLElement, position?: Position) {
  main.scrollTop = position?.top ?? 0;
  if (position?.anchor?.isConnected && position.offset !== undefined && position.top > 0) {
    main.scrollTop +=
      position.anchor.getBoundingClientRect().top - main.getBoundingClientRect().top - position.offset;
  }
  const element = position?.focus;
  (element?.isConnected && element.getClientRects().length ? element : main).focus({ preventScroll: true });
}

export function Workspace(props: Props) {
  const { board, main, retry, context, announce } = props;
  const d = board.desktop;
  const [space, setSpace] = useState<Space>('feed');
  const [selected, setSubject] = useState<Subject>();
  const subject = !d.dialogue && selected?.saved ? undefined : selected;
  const [origin, setOrigin] = useState<Space>('feed');
  const [decision, decide] = useState<string>();
  // `review` opens the request panel at once, without waiting for GitHub.
  const [result, openResult] = useState<Pull & { review?: boolean }>();
  const inspect = d.proofs ? (pr: Pull) => openResult(pr) : undefined;
  const consult = d.reviewRequest ? (pr: Pull) => openResult({ ...pr, review: true }) : undefined;
  const readable = d.proofs || d.reviewRequest;
  useLayoutEffect(() => {
    if (!readable) openResult(undefined);
  }, [readable]);
  const [cleaned, clear] = useState(0);
  const [planning, plan] = useState(false);
  const pending = d.decisions ? pendingId(props) : undefined;
  useLayoutEffect(() => {
    if (!d.decisions) decide(undefined);
  }, [d.decisions]);
  const [dialog, setDialog] = useState<'help' | 'search'>();
  const [query, setQuery] = useState('');
  const [recent, setRecent] = useState(false);
  const [notice, setNotice] = useState(d.feed.reset);
  const positions = useRef<Partial<Record<Space, Position>>>({});
  const move = useRef(false);
  const modal = useRef<HTMLDialogElement>(null);
  const { summary, archive } = useReturn(props, space, main);
  const nav = document.getElementById('spaces');
  const link = subject?.thread ? d.feed.links[subject.thread] : undefined;
  const root = link?.root ?? subject?.root;
  const mission =
    d.missions.find((m) => m.id === (link && !link.incomplete ? link.id : subject?.id)) ??
    d.missions.find((m) => m.members.some((member) => member.id === subject?.thread)) ??
    d.missions.find(
      (m) => root && (m.id === 'thread:' + root || m.members.some((member) => member.id === root)),
    );
  const stale = board.sources.filter((s) => s.stale);
  const waiting = space !== 'feed' && board.needsYou.questions.items.length > 0;

  function go(to: Space, topic?: Subject) {
    if (to === 'talk') {
      setSubject(topic);
      if (space !== 'talk') setOrigin(space);
    }
    if (to === space || !main.current) return;
    // Closing a modal restores the previous focus before we capture the origin.
    modal.current?.close();
    const active = document.activeElement;
    const focus =
      active instanceof HTMLElement && main.current.contains(active)
        ? active
        : positions.current[space]?.focus;
    positions.current[space] = remember(main.current, focus);
    move.current = true;
    setSpace(to);
  }
  function discuss(id: string, label: string, thread?: string, root?: string) {
    thread ??= d.missions.find((m) => m.id === id)?.members[0]?.id;
    go('talk', { id, label, thread, root });
  }
  function back() {
    go(space === 'talk' ? origin : 'feed');
  }

  useLayoutEffect(() => announce(spaces[space]), [space, announce]);
  useLayoutEffect(() => {
    if (move.current && main.current) restore(main.current, positions.current[space]);
    move.current = false;
  }, [space, main]);

  useLayoutEffect(() => {
    if (dialog !== 'search' || !modal.current) return;
    const close = openModal(modal.current);
    modal.current.querySelector('input')?.focus();
    return close;
  }, [dialog]);

  useLayoutEffect(() => {
    function key(e: KeyboardEvent) {
      if (e.isComposing || e.defaultPrevented || e.altKey || !(e.target instanceof HTMLElement)) return;
      if (behindModal(e)) {
        if (dialog === 'search' && e.key === 'Escape') {
          e.preventDefault();
          setDialog(undefined);
        }
        return;
      }
      if (e.target.closest('input, textarea, select, [contenteditable=true]')) return;
      const key = e.key.toLowerCase();
      if (e.metaKey || e.ctrlKey) {
        if (key === 'k') {
          e.preventDefault();
          setQuery('');
          setDialog('search');
        }
        return;
      }
      const item = e.target.closest<HTMLElement>('[data-item]');
      if (key === '?') setDialog('help');
      else if (Object.hasOwn(shortcuts, key)) go(shortcuts[key]);
      else if (key === 'h' && space === 'personal') setRecent(!recent);
      else if (key === 'escape') {
        const open = e.target.closest('details[open]');
        if (open instanceof HTMLDetailsElement) {
          open.open = false;
          open.querySelector('summary')?.focus();
        } else back();
      } else if (key === 'j' || key === 'k') {
        const items = [...(main.current?.querySelectorAll<HTMLElement>('[data-item]') ?? [])].filter(
          (el) => el.getClientRects().length && !el.matches('details:not([open]) details > summary'),
        );
        const index = item ? items.indexOf(item) : -1;
        const next = index === -1 ? (key === 'j' ? 0 : items.length - 1) : index + (key === 'j' ? 1 : -1);
        items[next]?.focus();
      } else if (key === '/') {
        const button =
          item?.closest('details')?.querySelector<HTMLButtonElement>('[data-action=discuss]') ??
          (space === 'feed' && !item
            ? main.current?.querySelector<HTMLButtonElement>('[data-part=priority] [data-action=discuss]')
            : null);
        if (button) button.click();
        else go('talk');
      } else return;
      e.preventDefault();
    }
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  });

  return (
    <div className="workspace">
      {nav &&
        createPortal(
          <>
            <nav
              aria-label="Espaces"
              className="order-last flex w-full min-w-0 flex-wrap justify-center gap-0.5 @min-[50rem]:order-none @min-[50rem]:w-auto @min-[50rem]:flex-1"
            >
              {(Object.keys(spaces) as Space[]).map((id) => {
                const key = keyOf(id);
                return (
                  <Fragment key={id}>
                    {/* The first four spaces are the owner's work. Reviews is about someone else's. */}
                    {id === 'reviews' && (
                      <span
                        data-part="rule"
                        className="mx-0.5 my-1.5 w-px shrink-0 bg-border @min-[50rem]:mx-1.5"
                      />
                    )}
                    <Button
                      variant="ghost"
                      className="relative shrink-0 gap-1 rounded-none px-1 text-xs/5 @min-[34rem]:px-1.5 @min-[34rem]:text-[0.8125rem]/5 aria-[current]:text-foreground aria-[current]:shadow-[inset_0_-2px_var(--foreground)]"
                      aria-current={space === id ? 'page' : undefined}
                      aria-keyshortcuts={key}
                      aria-describedby={id === 'feed' && waiting ? 'waiting' : undefined}
                      onClick={() => go(id)}
                    >
                      {spaces[id]}
                      {id === 'feed' && waiting && (
                        <span
                          aria-hidden
                          data-part="dot"
                          className="absolute top-0.5 right-0 size-1.5 rounded-full bg-attention"
                        />
                      )}
                      <Kbd aria-hidden className="hidden @min-[50rem]:inline-block">
                        {key}
                      </Kbd>
                    </Button>
                  </Fragment>
                );
              })}
              {waiting && (
                <span id="waiting" className="sr-only">
                  Décisions en attente
                </span>
              )}
            </nav>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Rechercher"
              aria-keyshortcuts="Control+K Meta+K"
              onClick={() => {
                setQuery('');
                setDialog('search');
              }}
            >
              <Search className="size-4" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Raccourcis"
              aria-keyshortcuts="?"
              onClick={() => setDialog('help')}
            >
              ?
            </Button>
          </>,
          nav,
        )}
      {notice && (
        <p role="status">
          Journal réinitialisé · La continuité de lecture est interrompue.{' '}
          <Button variant="outline" onClick={() => setNotice(false)}>
            Compris
          </Button>
        </p>
      )}
      {stale.map((s) => (
        <StatusLabel as="p" tone="warning" key={s.name} className="mb-4">
          {s.name} à vérifier · {s.readAt ? 'Dernier succès ' + dateLabel(s.readAt) : 'Aucune lecture datée'}
        </StatusLabel>
      ))}
      {result && readable && (
        <ResultDialog
          scope={props}
          pr={{ repo: result.repo, number: result.number }}
          review={!!result.review}
          close={() => openResult(undefined)}
        />
      )}
      {dialog === 'help' && <Help close={() => setDialog(undefined)} />}
      {decision && d.decisions && (
        <Decision
          key={decision}
          memory={props.drafts}
          scope={props}
          id={decision}
          open={decide}
          close={() => decide(undefined)}
          refresh={retry}
        />
      )}
      <section hidden={space !== 'feed'} aria-label="Fil">
        {d.dialogue && summary}
        {pending && !decision && (
          <Button variant="outline" className="my-2" onClick={() => decide(pending)}>
            Vérifier l’envoi des réponses
          </Button>
        )}
        <Feed
          decide={decide}
          {...props}
          active={space === 'feed'}
          discuss={discuss}
          talk={() => go('talk')}
          context={context}
          retry={retry}
        />
        {d.dialogue && archive}
      </section>
      <section hidden={space !== 'talk'} aria-label="Avec Fleet">
        <Button variant="ghost" className="my-2 -ml-2.5" onClick={back}>
          ←{' '}
          {
            {
              feed: 'Retour au Fil',
              fleet: 'Retour à la Flotte',
              personal: 'Retour à Mes PR',
              reviews: 'Retour aux Reviews',
              talk: 'Retour à Avec Fleet',
            }[origin]
          }
        </Button>
        <h1>{(d.dialogue ? subject?.label : mission?.name) || subject?.label || 'Avec Fleet'}</h1>
        {d.decisions &&
          mission &&
          board.needsYou.questions.items
            .filter(
              (q) =>
                q.actionable && q.id && (q.members ?? [q.id]).some((id) => mission.decisions.includes(id)),
            )
            .map((q) => (
              <Button
                key={q.id}
                variant="outline"
                className="my-1 flex text-left wrap-anywhere"
                onClick={() => decide(q.id)}
              >
                Répondre · {q.text}
              </Button>
            ))}
        {d.planning && space === 'talk' && (
          <Planning
            inspect={inspect}
            key={cleaned}
            scope={props}
            decide={d.decisions ? decide : undefined}
            opened={plan}
          />
        )}
        {d.dialogue ? (
          space === 'talk' && (
            <Conversation
              inspect={inspect}
              consult={consult}
              key={subject?.saved ?? subject?.id ?? 'global'}
              scope={props}
              subject={subject}
              main={!(d.planning && planning)}
              open={(topic) => go('talk', topic)}
              clearDecisions={() => {
                props.drafts.clear();
                clear((n) => n + 1);
              }}
            />
          )
        ) : (
          <p>Lecture seule · Les messages ne sont pas encore disponibles.</p>
        )}
        {subject?.saved ? null : subject ? (
          <>
            <h2>Contexte de la mission</h2>
            <p>{mission?.fact ?? 'Mission hors du relevé actuel.'}</p>
            {mission?.members.map((m) => (
              <p key={m.id}>
                {m.slug} · {m.note || m.fact}
              </p>
            ))}
          </>
        ) : (
          <>
            <h2>Missions</h2>
            {d.missions.map((m) => (
              <Button data-item variant="ghost" size="row" key={m.id} onClick={() => discuss(m.id, m.name)}>
                {m.name}
              </Button>
            ))}
          </>
        )}
      </section>
      <section hidden={space !== 'fleet'} aria-label="Flotte">
        <Fleet board={board} discuss={discuss} />
      </section>
      <section hidden={space !== 'personal'} aria-label="Mes PR">
        <Personal
          {...props}
          active={space === 'personal' && !result}
          recent={recent}
          setRecent={setRecent}
          inspect={inspect}
          consult={consult}
        />
      </section>
      <section hidden={space !== 'reviews'} aria-label="Reviews">
        <Reviews {...props} active={space === 'reviews'} />
      </section>
      <dialog ref={modal} onCancel={() => setDialog(undefined)} aria-label="Rechercher">
        <div className="subject">
          <h1>Rechercher</h1>
          <Button variant="ghost" onClick={() => setDialog(undefined)}>
            Fermer
          </Button>
        </div>
        {dialog === 'search' && (
          <>
            <Input
              type="search"
              className="mt-2 mb-3"
              value={query}
              aria-label="Rechercher une mission"
              placeholder="Projet, mission ou espace"
              onChange={(e) => setQuery(e.currentTarget.value)}
            />
            {(Object.keys(spaces) as Space[])
              .filter((s) => spaces[s].toLowerCase().includes(query.toLowerCase()))
              .map((s) => (
                <Button
                  key={s}
                  variant="ghost"
                  size="row"
                  onClick={() => {
                    setDialog(undefined);
                    go(s);
                  }}
                >
                  {spaces[s]}
                </Button>
              ))}
            {d.missions
              .filter((m) =>
                [m.name, m.fact, ...m.members.map((t) => t.project)]
                  .join(' ')
                  .toLowerCase()
                  .includes(query.toLowerCase()),
              )
              .map((m) => (
                <Button
                  variant="ghost"
                  size="row"
                  key={m.id}
                  onClick={() => {
                    setDialog(undefined);
                    discuss(m.id, m.name);
                  }}
                >
                  {m.name}
                </Button>
              ))}
          </>
        )}
      </dialog>
    </div>
  );
}
