import { useEffect, useRef, useState } from 'react';
import { cachePrefix, exchange, operationId } from './dialogue';
import { dateLabel } from './board';
import type { Scope } from './desktop';
import {
  emptyIdea,
  phases,
  problems,
  readLocal,
  type Idea,
  type Plan,
  type PlanningAPI,
  type PlanAction,
  type Team,
  type View,
} from './planning';

type Command = { ticket: PlanningAPI['ticket'][0] } | { plan: PlanningAPI['plan'][0] };
const fields = { title: 'Titre', problem: 'Problème', criteria: 'Critères de réussite', scope: 'Périmètre' };
const keys = Object.keys(fields) as (keyof typeof fields)[];
const valid = (value: string, max: number) =>
  value.trim() !== '' && new TextEncoder().encode(value).length <= max;
const label = (s: string) => phases[s] ?? s;
const when = (date: string) => new Date(date).toLocaleString('fr-FR');

function Proposal({ plan: p }: { plan: Plan }) {
  const c = p.content;
  return (
    <article>
      <h3>
        Plan · version {p.revision} <span>{label(p.state)}</span>
      </h3>
      {p.feedback && <p>Modification demandée · {p.feedback}</p>}
      {c && (
        <>
          <p>{c.result}</p>
          <dl>
            {[
              ['Périmètre', c.scope],
              ['Risques', c.risks],
              ['Tests prévus', c.checks],
              ['À vérifier', c.unknowns],
            ].map(([field, text]) => (
              <div key={field}>
                <dt>{field}</dt>
                <dd>{text}</dd>
              </div>
            ))}
          </dl>
          <details>
            <summary>Plan complet</summary>
            <p>{c.detail}</p>
            <small>
              {p.repo} · {p.branch} · {p.destination ?? 'Coordination Fleet'}
              <br />
              Empreinte · {p.fingerprint}
            </small>
          </details>
          <small>
            Plan préparé sans inspection du dépôt.
            {p.approved && ' Validé par le propriétaire le ' + when(p.approved) + '.'}
          </small>
        </>
      )}
    </article>
  );
}

type Decide = (id: string) => void;
type Inspect = { inspect?: import('./proofs').ReviewResult };
function Work({ view, decide, inspect }: { view: View; decide?: Decide } & Inspect) {
  const prs = new Map((view.prs ?? []).map((pr) => [pr.url, pr]));
  for (const w of view.workers ?? []) if (w.pr) prs.set(w.pr.url, w.pr);
  return (
    <>
      {!!(view.workers?.length || view.queued?.length) && <h3>Activité des agents</h3>}
      {view.workers?.map((w) => (
        <div className="line" key={w.thread}>
          <strong>{label(w.role)}</strong> {w.label} · {w.state ? label(w.state) : 'Historique incomplet'}
          {w.decision && decide && (
            <button className="inline" onClick={() => decide(w.decision!)}>
              Décider
            </button>
          )}
        </div>
      ))}
      {view.queued?.map((name) => (
        <p key={name}>
          {name} · {view.mission?.paused ? 'Retenu par la pause' : 'En attente d’une place'}
        </p>
      ))}
      {prs.size > 0 && <h3>PR liées</h3>}
      {[...prs.values()].map((pr) => (
        <p key={pr.url}>
          #{pr.number} · {pr.state} · {pr.url}
          {inspect && /^https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/pull\/\d+$/.test(pr.url) && (
            <button
              className="result-link"
              onClick={() => inspect({ repo: pr.url.split('/').slice(3, 5).join('/'), number: pr.number })}
            >
              Voir le résultat
            </button>
          )}
        </p>
      ))}
    </>
  );
}

function IdeaPreview({ idea, team }: { idea: Idea; team?: Team }) {
  return (
    <>
      <h3>{idea.title}</h3>
      {team && (
        <p>
          {team.key} · {team.project} · {team.state} · assigné à ton compte Linear
        </p>
      )}
      {keys.slice(1).map((k) => (
        <p key={k}>
          <strong>{fields[k]}</strong>
          <br />
          {idea[k]}
        </p>
      ))}
    </>
  );
}

export function Planning({ scope, decide, inspect }: { scope: Scope; decide?: Decide } & Inspect) {
  const prefix = cachePrefix(scope) + 'mission:';
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const receipt = prefix + 'pending';
  const draftKey = prefix + 'idea:draft';
  const [pending, hold] = useState(() => readLocal<Command>(receipt));
  const [absent, retry] = useState(false);
  const [mode, show] = useState<'closed' | 'list' | 'idea' | 'preview' | 'detail'>(() =>
    pending ? 'list' : 'closed',
  );
  const [view, set] = useState<View>();
  const [idea, edit] = useState(() => readLocal<Idea>(draftKey) ?? emptyIdea);
  const [teams, choices] = useState<Team[]>([]);
  const [ref, enter] = useState('');
  const [feedback, comment] = useState('');
  const [changing, change] = useState(false);
  const [abandon, confirmAbandon] = useState(false);
  const [busy, wait] = useState(false);
  const [problem, warn] = useState('');
  const [unsaved, quota] = useState(false);
  const running = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const m = view?.mission;
  const ticket = view?.ticket;
  const p = view?.plan;
  const disabled = busy || scope.disabled;
  const blocked = disabled || scope.board.paused || !!pending;
  const selected = teams.find((t) => t.token === idea.team);

  function save(next: Idea) {
    edit(next);
    try {
      localStorage.setItem(draftKey, JSON.stringify(next));
      quota(false);
    } catch {
      quota(true);
    }
  }

  function withHistory(data: View) {
    if (data.mission?.id === m?.id && data.plan?.revision === p?.revision) {
      const pages = new Map((view?.history ?? []).map((old) => [old.revision, old]));
      for (const old of data.history ?? []) pages.set(old.revision, old);
      return { ...data, history: [...pages.values()].sort((a, b) => b.revision - a.revision) };
    }
    return data;
  }

  async function send(command: Command) {
    if (running.current || scope.disabled) return;
    const q = 'ticket' in command ? command.ticket : command.plan;
    const checking = q.action === 'operation';
    const writing = !!q.operation && !checking;
    if (writing) {
      if (scope.board.paused) return;
      try {
        localStorage.setItem(receipt, JSON.stringify(command));
      } catch {
        warn('Stockage local plein. Aucune action envoyée.');
        return;
      }
      hold(command);
    }
    running.current = true;
    wait(true);
    warn('');
    retry(false);
    function settle() {
      if (!q.operation) return;
      const saved = readLocal<Command>(receipt);
      if (saved && ('plan' in saved ? saved.plan : saved.ticket).operation === q.operation)
        localStorage.removeItem(receipt);
      hold(undefined);
    }
    try {
      const data =
        'ticket' in command
          ? await exchange(scope, 'ticket', command.ticket)
          : await exchange(scope, 'plan', command.plan);
      if (!alive.current) return;
      if (checking && data.state === 'absent') {
        retry(true);
        return;
      }
      if (!checking || data.operation === q.operation) settle();
      if (data.state !== 'ok') {
        warn(problems[data.state] ?? 'État de la mission à vérifier.');
        return;
      }
      if (q.action === 'teams') {
        choices(data.teams ?? []);
        show((current) => (current === 'closed' ? current : 'idea'));
        if (data.teams?.length === 1 && !idea.team) save({ ...idea, team: data.teams[0].token });
        if (!data.teams?.length) warn('Aucune équipe Linear active pour ce projet.');
        else if (data.more) warn('Liste des équipes partielle.');
        return;
      }
      if (q.action === 'list') {
        set(data);
        show((current) => (current === 'closed' ? current : 'list'));
        return;
      }
      if (!data.mission) return;
      if (
        q.action === 'create' ||
        (checking && pending && 'ticket' in pending && pending.ticket.action === 'create')
      ) {
        if (data.mission.delivery !== 'rejected') {
          save(emptyIdea);
        }
      }
      if (q.id !== m?.id || q.action === 'modify' || q.action === 'import') {
        change(false);
        comment('');
      }
      confirmAbandon(false);
      set(q.action === 'detail' ? withHistory(data) : data);
      show((current) => (current === 'closed' ? current : 'detail'));
    } catch (error) {
      if (error === 'rejected' || error === 'refused') settle();
      if (alive.current)
        warn(
          error === 'rejected'
            ? 'Demande refusée. Vérifie le ticket et les champs.'
            : 'Échange interrompu. Vérifie le résultat avant de poursuivre.',
        );
    } finally {
      running.current = false;
      if (alive.current) wait(false);
    }
  }

  const list = () => {
    show('list');
    void send({ ticket: { epoch, action: 'list' } });
  };
  const detail = (id: string, before?: number) => send({ ticket: { epoch, action: 'detail', id, before } });
  const action = (action: PlanAction, feedback?: string) =>
    send({ plan: { epoch, id: m?.id, stamp: view?.stamp, operation: operationId(), action, feedback } });
  useEffect(() => {
    // Leave a plan under review pinned to the version the owner saw.
    if (
      mode === 'detail' &&
      m &&
      !pending &&
      !changing &&
      !abandon &&
      p?.state !== 'ready' &&
      !view?.go &&
      !problem &&
      !busy &&
      !scope.disabled
    ) {
      // A foreground request or navigation supersedes a background read.
      let active = true;
      const timer = setTimeout(async () => {
        try {
          const data = await exchange(scope, 'ticket', { epoch, action: 'detail', id: m.id });
          if (!active || running.current) return;
          if (data.state === 'ok' && data.mission?.id === m.id) set(withHistory(data));
          else warn(problems[data.state] ?? 'Mission à actualiser.');
        } catch {
          if (active && !running.current) warn('Actualisation de la mission interrompue.');
        }
      }, 5000);
      return () => {
        active = false;
        clearTimeout(timer);
      };
    }
  }, [mode, view, pending, changing, abandon, problem, busy, scope.disabled]);
  const receiptId = pending && ('ticket' in pending ? pending.ticket : pending.plan).operation;
  const ended = ticket && ['done', 'stopped', 'stopping', 'failed', 'skipped'].includes(ticket.state);
  return (
    <section className="planning" aria-label="Missions Linear">
      <button
        className="inline"
        disabled={mode === 'closed' && busy}
        aria-expanded={mode !== 'closed'}
        onClick={() => (mode === 'closed' ? list() : show('closed'))}
      >
        {mode === 'closed' ? 'Confier ou retrouver une mission' : 'Fermer les missions'}
      </button>
      {mode !== 'closed' && (
        <>
          {problem && <p role="alert">{problem}</p>}
          {busy && <small role="status">Lecture en cours…</small>}
          {pending && (
            <div className="actions">
              <strong>Opération à vérifier</strong>
              <button
                disabled={disabled}
                onClick={() => send({ ticket: { epoch, action: 'operation', operation: receiptId } })}
              >
                Vérifier le résultat
              </button>
              {absent && (
                <button disabled={disabled || scope.board.paused} onClick={() => send(pending)}>
                  Réessayer la même opération
                </button>
              )}
            </div>
          )}
          {mode !== 'list' && (
            <button disabled={disabled} onClick={list}>
              ← Toutes les missions
            </button>
          )}
          {mode === 'list' && (
            <>
              <form
                className="actions"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!blocked && ref.trim())
                    void send({
                      ticket: { epoch, action: 'import', id: ref.trim(), operation: operationId() },
                    });
                }}
              >
                <label>
                  Lien ou identifiant Linear
                  <input placeholder="ENG-42" value={ref} onChange={(e) => enter(e.target.value)} />
                </label>
                <button type="submit" className="primary" disabled={blocked || !ref.trim()}>
                  Retrouver le ticket
                </button>
                <button
                  type="button"
                  disabled={disabled}
                  onClick={() => send({ ticket: { epoch, action: 'teams' } })}
                >
                  Partir d’une idée
                </button>
              </form>
              {view?.missions?.map((entry) => (
                <button className="line" key={entry.id} disabled={disabled} onClick={() => detail(entry.id)}>
                  {entry.identifier ?? 'Création à vérifier'} · {entry.title ?? 'Voir la mission'}
                </button>
              ))}
              {view?.missions?.length === 100 && (
                <small>100 missions les plus récentes. Recherche les autres par leur identifiant.</small>
              )}
            </>
          )}
          {mode === 'idea' && (
            <>
              <label>
                Équipe et projet
                <select
                  value={selected?.token ?? ''}
                  onChange={(e) => save({ ...idea, team: e.target.value })}
                >
                  <option value="">Choisir une destination</option>
                  {teams.map((t) => (
                    <option value={t.token} key={t.token}>
                      {t.key} · {t.project} · {t.state}
                    </option>
                  ))}
                </select>
              </label>
              {keys.map((k) => (
                <label key={k}>
                  {fields[k]}
                  <textarea
                    rows={k === 'title' ? 1 : 2}
                    value={idea[k]}
                    onChange={(e) => save({ ...idea, [k]: e.target.value })}
                    onBlur={() => {
                      if (k === 'problem' && !idea.title.trim() && idea.problem.trim()) {
                        const title = Array.from(idea.problem.trim().split(/[.?!\n]/)[0])
                          .slice(0, 60)
                          .join('');
                        if (title) save({ ...idea, title });
                      }
                    }}
                  />
                </label>
              ))}
              <small>Titre limité à 240 octets, autres champs à 4 096 octets chacun.</small>
              {unsaved && <p role="alert">Brouillon en mémoire uniquement. Reste dans cet espace.</p>}
              <div className="actions">
                <button
                  className="primary"
                  disabled={!selected || !keys.every((k) => valid(idea[k], k === 'title' ? 240 : 4096))}
                  onClick={() => show('preview')}
                >
                  Relire le ticket
                </button>
              </div>
            </>
          )}
          {mode === 'preview' && (
            <>
              <IdeaPreview idea={idea} team={selected} />
              <div className="actions">
                <button onClick={() => show('idea')} disabled={busy}>
                  Annuler
                </button>
                <button
                  className="primary"
                  disabled={blocked}
                  onClick={() =>
                    send({ ticket: { epoch, action: 'create', operation: operationId(), idea } })
                  }
                >
                  Créer le ticket
                </button>
              </div>
            </>
          )}
          {mode === 'detail' && m && view && (
            <>
              <h2>
                {ticket?.identifier ?? m.identifier} {ticket?.title ?? m.creation?.title}
              </h2>
              {ticket && (
                <>
                  <p>
                    {ticket.team} · {ticket.project} · {label(ticket.state)}
                    {m.paused && !m.abandoned ? ' · En pause' : ''}
                  </p>
                  <small>
                    {ticket.url} · {dateLabel(ticket.updated, scope.board.at)}
                  </small>
                  {ticket.stale && <p className="warning">Données du ticket à actualiser.</p>}
                  {ticket.note && <p>{ticket.note}</p>}
                </>
              )}
              {m.observed && m.status && (
                <p>
                  Linear · {m.status} · relevé du {when(m.observed)}
                </p>
              )}
              {!ticket && m.delivery === 'observed' && !m.abandoned && (
                <p className="warning">{problems.unsupported}</p>
              )}
              {m.delivery !== 'observed' && (
                <>
                  <p role="status">
                    {
                      (
                        {
                          unknown: 'Création incertaine',
                          created: 'Création confirmée, relevé attendu',
                          rejected:
                            'Création refusée par Linear. Vérifie les champs du brouillon avant de réessayer.',
                          notFound: 'Ticket non retrouvé. Une création tardive reste possible.',
                        } as Record<string, string>
                      )[m.delivery]
                    }
                  </p>
                  {m.creation && <IdeaPreview idea={m.creation} />}
                </>
              )}
              <div className="actions">
                <button disabled={disabled} onClick={() => detail(m.id)}>
                  Recharger la mission
                </button>
                <button
                  disabled={blocked}
                  onClick={() =>
                    send({ ticket: { epoch, id: m.id, action: 'check', operation: operationId() } })
                  }
                >
                  Vérifier dans Linear
                </button>
                {m.delivery === 'notFound' && m.creation && !ticket && !m.abandoned && (
                  <button
                    disabled={blocked}
                    onClick={() =>
                      send({
                        ticket: {
                          epoch,
                          id: m.id,
                          idea: m.creation!,
                          action: 'retry',
                          stamp: view.stamp,
                          operation: operationId(),
                        },
                      })
                    }
                  >
                    Réessayer avec le même identifiant
                  </button>
                )}
              </div>
              {!m.managed && <p>Mission déjà engagée · suivi en lecture seule.</p>}
              {m.abandoned && <p>Mission abandonnée.</p>}
              {p && <Proposal plan={p} />}
              {m.managed && !m.abandoned && !ended && (
                <>
                  {m.delivery === 'observed' && view.go && (
                    <>
                      <p>{view.go.text}</p>
                      <small>Empreinte de la demande · {view.go.seen.slice(0, 12)}</small>
                      <div className="actions">
                        <button
                          disabled={blocked || m.paused}
                          onClick={() => action('authorize', view.go?.seen)}
                        >
                          Autoriser la prise en charge Linear
                        </button>
                      </div>
                      <small>Le développement attendra la validation du plan.</small>
                    </>
                  )}
                  {m.delivery === 'observed' && ticket?.state === 'queued' && !ticket.stale && !m.paused && (
                    <>
                      {(!p ||
                        ['failed', 'interrupted', 'superseded'].includes(p.state) ||
                        p.ticketRevision !== ticket.revision ||
                        p.start !== ticket.starts + 1) && (
                        <div className="actions">
                          <button className="primary" disabled={blocked} onClick={() => action('propose')}>
                            Préparer le plan
                          </button>
                        </div>
                      )}
                      {p &&
                        p.ticketRevision === ticket.revision &&
                        p.start === ticket.starts + 1 &&
                        ['approved', 'ready'].includes(p.state) &&
                        (changing ? (
                          <>
                            <label>
                              Changements demandés
                              <textarea rows={3} value={feedback} onChange={(e) => comment(e.target.value)} />
                            </label>
                            <div className="actions">
                              <button disabled={busy} onClick={() => change(false)}>
                                Annuler
                              </button>
                              <button
                                className="primary"
                                disabled={blocked || !valid(feedback, 4096)}
                                onClick={() => action('modify', feedback)}
                              >
                                Demander une nouvelle version
                              </button>
                            </div>
                          </>
                        ) : (
                          <div className="actions">
                            {p.state === 'ready' && (
                              <button
                                className="primary"
                                disabled={blocked}
                                onClick={() => action('approve')}
                              >
                                Valider le plan · version {p.revision}
                              </button>
                            )}
                            <button disabled={blocked} onClick={() => change(true)}>
                              Modifier
                            </button>
                          </div>
                        ))}
                    </>
                  )}
                  <div className="actions">
                    {ticket && m.delivery === 'observed' && (
                      <button disabled={blocked} onClick={() => action(m.paused ? 'resume' : 'pause')}>
                        {m.paused ? 'Reprendre la mission' : 'Mettre la mission en pause'}
                      </button>
                    )}
                    {abandon ? (
                      <>
                        <button disabled={busy} onClick={() => confirmAbandon(false)}>
                          Annuler
                        </button>
                        <button disabled={blocked} onClick={() => action('abandon')}>
                          Confirmer l’abandon
                        </button>
                      </>
                    ) : (
                      <button disabled={blocked} onClick={() => confirmAbandon(true)}>
                        Abandonner
                      </button>
                    )}
                  </div>
                  <small>
                    {ticket
                      ? 'La pause retient les prochains départs. Le travail déjà lancé peut continuer.'
                      : 'Abandonner empêche tout départ. Un ticket créé dans Linear y restera.'}
                  </small>
                </>
              )}
              <Work view={view} decide={decide} inspect={inspect} />
              {!!view.history?.length && (
                <details>
                  <summary>Versions précédentes</summary>
                  {view.history.map((old) => (
                    <Proposal key={old.revision} plan={old} />
                  ))}
                  {view.history.at(-1)!.revision > 1 && (
                    <button disabled={disabled} onClick={() => detail(m.id, view.history!.at(-1)!.revision)}>
                      Versions plus anciennes
                    </button>
                  )}
                </details>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}
