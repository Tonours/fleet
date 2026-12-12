import { useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { dateLabel } from './board';
import { type Cursor, type Scope, type Space, shortcuts, spaces } from './desktop';
import { Decision } from './Decision';
import { type Draft, pendingId } from './decisions';
import { ResultDialog } from './ResultDialog';
import type { Pull } from './proofs';
import { Planning } from './MissionPanel';
import { Conversation } from './Conversation';
import { useReturn } from './Return';
import type { Subject } from './dialogue';
import { Feed } from './Feed';
import { Fleet, Personal, Reviews } from './Work';

interface Props extends Scope {
  drafts: Map<string, Draft>;
  main: RefObject<HTMLElement | null>;
  context: RefObject<{ cursor?: Cursor; threads?: string[] }>;
  retry: () => void;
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
  const { board, main, retry, context } = props;
  const d = board.desktop;
  const [space, setSpace] = useState<Space>('feed');
  const [selected, setSubject] = useState<Subject>();
  const subject = !d.dialogue && selected?.saved ? undefined : selected;
  const [origin, setOrigin] = useState<Space>('feed');
  const [decision, decide] = useState<string>();
  const [result, openResult] = useState<Pull>();
  const inspect = d.proofs ? openResult : undefined;
  useLayoutEffect(() => {
    if (!d.proofs) openResult(undefined);
  }, [d.proofs]);
  const [cleaned, clear] = useState(0);
  const pending = d.decisions ? pendingId(props) : undefined;
  useLayoutEffect(() => {
    if (!d.decisions) decide(undefined);
  }, [d.decisions]);
  const [dialog, setDialog] = useState<'help' | 'search'>();
  const [query, setQuery] = useState('');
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

  useLayoutEffect(() => {
    if (move.current && main.current) restore(main.current, positions.current[space]);
    move.current = false;
  }, [space, main]);

  useLayoutEffect(() => {
    if (dialog) {
      modal.current?.showModal();
      modal.current?.querySelector('input')?.focus();
    } else modal.current?.close();
  }, [dialog]);

  useLayoutEffect(() => {
    function key(e: KeyboardEvent) {
      if (decision || result) return;
      if (e.isComposing || e.defaultPrevented || e.altKey || !(e.target instanceof HTMLElement)) return;
      if (dialog) {
        if (e.key === 'Escape') {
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
          item?.closest('details')?.querySelector<HTMLButtonElement>('.inline') ??
          (space === 'feed' && !item
            ? main.current?.querySelector<HTMLButtonElement>('.priority .discuss')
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
            <nav aria-label="Espaces">
              {(Object.keys(spaces) as Space[]).map((id) => (
                <button key={id} aria-current={space === id ? 'page' : undefined} onClick={() => go(id)}>
                  {spaces[id]}
                </button>
              ))}
            </nav>
            <button
              className="search"
              aria-label="Rechercher"
              onClick={() => {
                setQuery('');
                setDialog('search');
              }}
            >
              <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
                <circle cx="8" cy="8" r="5.5" />
                <path d="M12 12l5 5" />
              </svg>
            </button>
            <button aria-label="Raccourcis" onClick={() => setDialog('help')}>
              ?
            </button>
          </>,
          nav,
        )}
      {notice && (
        <p role="status">
          Journal réinitialisé · La continuité de lecture est interrompue.
          <button onClick={() => setNotice(false)}>Compris</button>
        </p>
      )}
      {stale.map((s) => (
        <p key={s.name} className="stale">
          {s.name} à vérifier · {s.readAt ? 'Dernier succès ' + dateLabel(s.readAt) : 'Aucune lecture datée'}
        </p>
      ))}
      {result && d.proofs && <ResultDialog scope={props} pr={result} close={() => openResult(undefined)} />}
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
          <button className="inline" onClick={() => decide(pending)}>
            Vérifier l’envoi des réponses
          </button>
        )}
        <Feed
          decide={decide}
          {...props}
          active={space === 'feed'}
          discuss={discuss}
          context={context}
          retry={retry}
        />
        {d.dialogue && archive}
      </section>
      <section hidden={space !== 'talk'} aria-label="Avec Fleet">
        <button className="inline" onClick={back}>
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
        </button>
        <h1>{(d.dialogue ? subject?.label : mission?.name) || subject?.label || 'Avec Fleet'}</h1>
        {d.decisions &&
          mission &&
          board.needsYou.questions.items
            .filter(
              (q) =>
                q.actionable && q.id && (q.members ?? [q.id]).some((id) => mission.decisions.includes(id)),
            )
            .map((q) => (
              <button key={q.id} className="inline" onClick={() => decide(q.id)}>
                Répondre · {q.text}
              </button>
            ))}
        {d.planning && space === 'talk' && (
          <Planning inspect={inspect} key={cleaned} scope={props} decide={d.decisions ? decide : undefined} />
        )}
        {d.dialogue ? (
          space === 'talk' && (
            <Conversation
              inspect={inspect}
              key={subject?.saved ?? subject?.id ?? 'global'}
              scope={props}
              subject={subject}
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
              <button data-item className="line" key={m.id} onClick={() => discuss(m.id, m.name)}>
                {m.name}
              </button>
            ))}
          </>
        )}
      </section>
      <section hidden={space !== 'fleet'} aria-label="Flotte">
        <Fleet board={board} discuss={discuss} />
      </section>
      <section hidden={space !== 'personal'} aria-label="Mes PR">
        <Personal board={board} inspect={inspect} />
      </section>
      <section hidden={space !== 'reviews'} aria-label="Reviews">
        <Reviews {...props} active={space === 'reviews'} />
      </section>
      <dialog
        ref={modal}
        onCancel={() => setDialog(undefined)}
        aria-label={dialog === 'help' ? 'Raccourcis' : 'Rechercher'}
      >
        <div className="subject">
          <h1>{dialog === 'help' ? 'Raccourcis' : 'Rechercher'}</h1>
          <button onClick={() => setDialog(undefined)}>Fermer</button>
        </div>
        {dialog === 'help' ? (
          <div className="guide">
            <p>1 Fil · 2 Avec Fleet · 3 Flotte · 4 Reviews · P Mes PR</p>
            <p>J / K · Parcourir les sujets</p>
            <p>Entrée · Ouvrir le détail</p>
            <p>/ · En parler</p>
            <p>Échap · Revenir</p>
            <p>⌘ ou Ctrl K · Rechercher</p>
          </div>
        ) : (
          dialog === 'search' && (
            <>
              <input
                type="search"
                value={query}
                aria-label="Rechercher une mission"
                placeholder="Projet, mission ou espace"
                onChange={(e) => setQuery(e.currentTarget.value)}
              />
              {(Object.keys(spaces) as Space[])
                .filter((s) => spaces[s].toLowerCase().includes(query.toLowerCase()))
                .map((s) => (
                  <button
                    key={s}
                    className="line"
                    onClick={() => {
                      setDialog(undefined);
                      go(s);
                    }}
                  >
                    {spaces[s]}
                  </button>
                ))}
              {d.missions
                .filter((m) =>
                  [m.name, m.fact, ...m.members.map((t) => t.project)]
                    .join(' ')
                    .toLowerCase()
                    .includes(query.toLowerCase()),
                )
                .map((m) => (
                  <button
                    className="line"
                    key={m.id}
                    onClick={() => {
                      setDialog(undefined);
                      discuss(m.id, m.name);
                    }}
                  >
                    {m.name}
                  </button>
                ))}
            </>
          )
        )}
      </dialog>
    </div>
  );
}
