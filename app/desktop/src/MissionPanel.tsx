import { localStore } from './localKeys';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { CopyButton } from '#components/copy-button';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { cachePrefix, exchange, operationId } from './dialogue';
import { dateLabel, unsent } from './board';
import { label as stateLabel, type Scope } from './desktop';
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

const row = 'mt-3 mb-4 flex flex-wrap items-end gap-2';
const entry = 'mt-3 block min-w-0 flex-[1_1_11rem] text-sm text-muted-foreground';
const title = 'mt-4 mb-1 text-base font-semibold text-foreground';
const heading = 'mt-6 mb-1 text-sm font-semibold text-foreground';
const prose = 'my-2 text-sm/5 whitespace-pre-wrap text-foreground';

/** A title taken from the first sentence. It is never cut inside a word. */
function suggest(problem: string) {
  let title = problem.trim().split(/[.?!\n]/)[0];
  while (title && !valid(title, 240)) title = title.slice(0, Math.max(0, title.lastIndexOf(' ')));
  return title;
}

function Content({ plan: p, at }: { plan: Plan; at: string }) {
  const c = p.content;
  return (
    <>
      {p.feedback && <p>Modification demandée · {p.feedback}</p>}
      {c && (
        <>
          <p className={prose}>{c.result}</p>
          <dl className="grid gap-3">
            {[
              ['Périmètre', c.scope],
              ['Risques', c.risks],
              ['Tests prévus', c.checks],
              ['À vérifier', c.unknowns],
            ].map(([field, text]) => (
              <div key={field}>
                <dt className="text-xs text-muted-foreground">{field}</dt>
                <dd className={prose}>{text}</dd>
              </div>
            ))}
          </dl>
          <Disclosure summary="Plan complet">
            <p className={prose}>{c.detail}</p>
            <small className="block">
              {p.repo} · {p.branch} · {p.destination ?? 'Coordination Fleet'}
              <br />
              Empreinte · {p.fingerprint}
            </small>
          </Disclosure>
          <small>
            Plan préparé sans inspection du dépôt.
            {p.approved && ' Validé par le propriétaire · ' + dateLabel(p.approved, at)}
          </small>
        </>
      )}
    </>
  );
}

function Proposal({ plan: p, at }: { plan: Plan; at: string }) {
  return (
    <article>
      <h3 className={heading}>
        Plan · version {p.revision}{' '}
        <span className="ml-1 font-normal text-muted-foreground">{label(p.state)}</span>
      </h3>
      <Content plan={p} at={at} />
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
      {!!(view.workers?.length || view.queued?.length) && <h3 className={heading}>Activité des agents</h3>}
      {view.workers?.map((w) => (
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 py-2" key={w.thread}>
          <strong>{label(w.role)}</strong> {w.label} · {w.state ? label(w.state) : 'Historique incomplet'}
          {w.decision && decide && (
            <Button variant="outline" onClick={() => decide(w.decision!)}>
              Décider
            </Button>
          )}
        </div>
      ))}
      {view.queued?.map((name) => (
        <p key={name}>
          {name} · {view.mission?.paused ? 'Retenu par la pause' : 'En attente d’une place'}
        </p>
      ))}
      {prs.size > 0 && <h3 className={heading}>PR liées</h3>}
      {[...prs.values()].map((pr) => (
        <div key={pr.url} data-part="pull" className="mb-2">
          <p>
            #{pr.number} · {stateLabel(pr.state)} · {pr.url}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            {inspect && /^https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/pull\/\d+$/.test(pr.url) && (
              <Button
                variant="outline"
                onClick={() => inspect({ repo: pr.url.split('/').slice(3, 5).join('/'), number: pr.number })}
              >
                Voir le résultat
              </Button>
            )}
            <CopyButton value={pr.url} label="Copier le lien" />
          </div>
        </div>
      ))}
    </>
  );
}

/** The fields of an idea. The title belongs to the heading above them. */
function IdeaPreview({ idea, team }: { idea: Idea; team?: Team }) {
  return (
    <>
      {team && (
        <p>
          {team.key} · {team.project} · {team.state} · assigné à ton compte Linear
        </p>
      )}
      {keys.slice(1).map((k) => (
        <p key={k} className={prose}>
          <strong>{fields[k]}</strong>
          <br />
          {idea[k]}
        </p>
      ))}
    </>
  );
}

export function Planning({
  scope,
  decide,
  inspect,
  opened,
  asked,
}: {
  scope: Scope;
  decide?: Decide;
  opened: (open: boolean) => void;
  /** A ticket to import, chosen from the message being written. Each click makes a new object. */
  asked?: { ticket: string };
} & Inspect) {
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
  const closed = mode === 'closed';
  useLayoutEffect(() => {
    opened(!closed);
    return () => opened(false);
  }, [closed]);
  const m = view?.mission;
  const ticket = view?.ticket;
  const p = view?.plan;
  const disabled = busy || scope.disabled;
  const blocked = disabled || scope.board.paused || !!pending;
  const selected = teams.find((t) => t.token === idea.team);

  function save(next: Idea) {
    edit(next);
    try {
      localStore.setItem(draftKey, JSON.stringify(next));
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
        localStore.setItem(receipt, JSON.stringify(command));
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
        localStore.removeItem(receipt);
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
      const kept = unsent(error);
      if (kept ? writing && command !== pending : error === 'rejected' || error === 'refused') settle();
      if (alive.current)
        warn(
          kept ??
            (error === 'rejected'
              ? 'Demande refusée. Vérifie le ticket et les champs.'
              : 'Échange interrompu. Vérifie le résultat avant de poursuivre.'),
        );
    } finally {
      running.current = false;
      if (alive.current) wait(false);
    }
  }

  const importTicket = (id: string) =>
    send({ ticket: { epoch, action: 'import', id, operation: operationId() } });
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
  const toggle = useRef<HTMLButtonElement>(null);
  const served = useRef(asked);
  useEffect(() => {
    if (!asked || served.current === asked) return;
    served.current = asked;
    enter(asked.ticket);
    show('list');
    toggle.current?.focus();
    // An operation still to be checked goes first. The field keeps the ticket for later.
    if (!blocked) void importTicket(asked.ticket);
  }, [asked]);
  const receiptId = pending && ('ticket' in pending ? pending.ticket : pending.plan).operation;
  // Authorizing comes first: until then the plan actions stay secondary.
  const rest = m?.delivery === 'observed' && view?.go ? 'outline' : 'default';
  const ended = ticket && ['done', 'stopped', 'stopping', 'failed', 'skipped'].includes(ticket.state);
  return (
    <section aria-label="Missions Linear" className="mt-2 mb-4 wrap-anywhere">
      <Button
        ref={toggle}
        variant="outline"
        disabled={closed && busy}
        aria-expanded={!closed}
        onClick={() => (closed ? list() : show('closed'))}
      >
        {closed ? 'Confier ou retrouver une mission' : 'Fermer les missions'}
      </Button>
      {!closed && (
        <>
          {problem && (
            <StatusLabel as="p" tone="warning" role="alert">
              {problem}
            </StatusLabel>
          )}
          {busy && (
            <small className="ml-2" role="status">
              Lecture en cours…
            </small>
          )}
          {pending && (
            <div className={row}>
              <strong>Opération à vérifier</strong>
              <Button
                variant="outline"
                disabled={disabled}
                onClick={() => send({ ticket: { epoch, action: 'operation', operation: receiptId } })}
              >
                Vérifier le résultat
              </Button>
              {absent && (
                <Button
                  variant="outline"
                  disabled={disabled || scope.board.paused}
                  onClick={() => send(pending)}
                >
                  Réessayer la même opération
                </Button>
              )}
            </div>
          )}
          {mode !== 'list' && (
            <Button variant="ghost" className="mt-3" disabled={disabled} onClick={list}>
              ← Toutes les missions
            </Button>
          )}
          {mode === 'list' && (
            <>
              <form
                className={row}
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!blocked && ref.trim()) void importTicket(ref.trim());
                }}
              >
                <label className={entry}>
                  Lien ou identifiant Linear
                  <Input
                    className="mt-1"
                    placeholder="ENG-42"
                    value={ref}
                    onChange={(e) => enter(e.target.value)}
                  />
                </label>
                <Button type="submit" variant="default" disabled={blocked || !ref.trim()}>
                  Retrouver le ticket
                </Button>
                <Button
                  variant="outline"
                  disabled={disabled}
                  onClick={() => send({ ticket: { epoch, action: 'teams' } })}
                >
                  Partir d’une idée
                </Button>
              </form>
              {view?.missions?.map((entry) => (
                <Button
                  variant="ghost"
                  size="row"
                  key={entry.id}
                  disabled={disabled}
                  onClick={() => detail(entry.id)}
                >
                  {entry.identifier ?? 'Création à vérifier'} · {entry.title ?? 'Voir la mission'}
                </Button>
              ))}
              {view?.missions?.length === 100 && (
                <small>100 missions les plus récentes. Recherche les autres par leur identifiant.</small>
              )}
            </>
          )}
          {mode === 'idea' && (
            <>
              <label className={entry}>
                Équipe et projet
                <NativeSelect
                  className="mt-1"
                  value={selected?.token ?? ''}
                  onChange={(e) => save({ ...idea, team: e.target.value })}
                >
                  <option value="">Choisir une destination</option>
                  {teams.map((t) => (
                    <option value={t.token} key={t.token}>
                      {t.key} · {t.project} · {t.state}
                    </option>
                  ))}
                </NativeSelect>
              </label>
              {keys.map((k) => (
                <label key={k} className={entry}>
                  {fields[k]}
                  <Textarea
                    className="mt-1"
                    rows={k === 'title' ? Math.min(4, 1 + Math.floor(idea.title.length / 60)) : 2}
                    value={idea[k]}
                    onChange={(e) => save({ ...idea, [k]: e.target.value })}
                    onBlur={() => {
                      if (k === 'problem' && !idea.title.trim() && idea.problem.trim()) {
                        const found = suggest(idea.problem);
                        if (found) save({ ...idea, title: found });
                      }
                    }}
                  />
                </label>
              ))}
              <small>Titre limité à 240 octets, autres champs à 4 096 octets chacun.</small>
              {unsaved && (
                <StatusLabel as="p" tone="warning" role="alert">
                  Brouillon en mémoire uniquement. Reste dans cet espace.
                </StatusLabel>
              )}
              <div className={row}>
                <Button
                  variant="default"
                  disabled={!selected || !keys.every((k) => valid(idea[k], k === 'title' ? 240 : 4096))}
                  onClick={() => show('preview')}
                >
                  Relire le ticket
                </Button>
              </div>
            </>
          )}
          {mode === 'preview' && (
            <>
              <h2 className={title}>{idea.title}</h2>
              <IdeaPreview idea={idea} team={selected} />
              <div className={row}>
                <Button variant="ghost" onClick={() => show('idea')} disabled={busy}>
                  Annuler
                </Button>
                <Button
                  variant="default"
                  disabled={blocked}
                  onClick={() =>
                    send({ ticket: { epoch, action: 'create', operation: operationId(), idea } })
                  }
                >
                  Créer le ticket
                </Button>
              </div>
            </>
          )}
          {mode === 'detail' && m && view && (
            <>
              <h2 className={title}>
                {ticket?.identifier ?? m.identifier} {ticket?.title ?? m.creation?.title}
              </h2>
              {ticket && (
                <>
                  <p>
                    {ticket.team} · {ticket.project} · {label(ticket.state)}
                    {m.paused && !m.abandoned ? ' · En pause' : ''}
                  </p>
                  <small className="block">
                    {ticket.url} · {dateLabel(ticket.updated, scope.board.at)}
                  </small>
                  <div className="my-2">
                    <CopyButton value={ticket.url} label="Copier le lien" />
                  </div>
                  {ticket.stale && (
                    <StatusLabel as="p" tone="warning">
                      Données du ticket à actualiser.
                    </StatusLabel>
                  )}
                  {ticket.note && <p>{ticket.note}</p>}
                </>
              )}
              {m.observed && m.status && (
                <p>
                  Linear · {m.status} · relevé · {dateLabel(m.observed, scope.board.at)}
                </p>
              )}
              {!ticket && m.delivery === 'observed' && !m.abandoned && (
                <StatusLabel as="p" tone="warning">
                  {problems.unsupported}
                </StatusLabel>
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
              <div className={row}>
                <Button variant="ghost" disabled={disabled} onClick={() => detail(m.id)}>
                  Recharger la mission
                </Button>
                <Button
                  variant="ghost"
                  disabled={blocked}
                  onClick={() =>
                    send({ ticket: { epoch, id: m.id, action: 'check', operation: operationId() } })
                  }
                >
                  Vérifier dans Linear
                </Button>
                {m.delivery === 'notFound' && m.creation && !ticket && !m.abandoned && (
                  <Button
                    variant="outline"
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
                  </Button>
                )}
              </div>
              {!m.managed && <p>Mission déjà engagée · suivi en lecture seule.</p>}
              {m.abandoned && <p>Mission abandonnée.</p>}
              {p?.state === 'approved' ? (
                // Once approved, the work comes first. The plan stays one click away.
                <>
                  <Work view={view} decide={decide} inspect={inspect} />
                  <Disclosure
                    data-part="plan"
                    className="mt-3"
                    summary={`Plan validé · version ${p.revision}`}
                  >
                    <Content plan={p} at={scope.board.at} />
                  </Disclosure>
                </>
              ) : (
                p && <Proposal plan={p} at={scope.board.at} />
              )}
              {m.managed && !m.abandoned && !ended && (
                <>
                  {m.delivery === 'observed' && view.go && (
                    <>
                      <p>{view.go.text}</p>
                      <small>Empreinte de la demande · {view.go.seen.slice(0, 12)}</small>
                      <div className={row}>
                        <Button
                          variant="default"
                          disabled={blocked || m.paused}
                          onClick={() => action('authorize', view.go?.seen)}
                        >
                          Autoriser la prise en charge Linear
                        </Button>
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
                        <div className={row}>
                          <Button variant={rest} disabled={blocked} onClick={() => action('propose')}>
                            Préparer le plan
                          </Button>
                        </div>
                      )}
                      {p &&
                        p.ticketRevision === ticket.revision &&
                        p.start === ticket.starts + 1 &&
                        ['approved', 'ready'].includes(p.state) &&
                        (changing ? (
                          <>
                            <label className={entry}>
                              Changements demandés
                              <Textarea
                                className="mt-1"
                                rows={3}
                                value={feedback}
                                onChange={(e) => comment(e.target.value)}
                              />
                            </label>
                            <div className={row}>
                              <Button variant="ghost" disabled={busy} onClick={() => change(false)}>
                                Annuler
                              </Button>
                              <Button
                                variant={rest}
                                disabled={blocked || !valid(feedback, 4096)}
                                onClick={() => action('modify', feedback)}
                              >
                                Demander une nouvelle version
                              </Button>
                            </div>
                          </>
                        ) : (
                          <div className={row}>
                            {p.state === 'ready' && (
                              <Button variant={rest} disabled={blocked} onClick={() => action('approve')}>
                                Valider le plan · version {p.revision}
                              </Button>
                            )}
                            <Button variant="outline" disabled={blocked} onClick={() => change(true)}>
                              Modifier
                            </Button>
                          </div>
                        ))}
                    </>
                  )}
                  <div className={row}>
                    {ticket && m.delivery === 'observed' && (
                      <Button
                        variant="outline"
                        disabled={blocked}
                        onClick={() => action(m.paused ? 'resume' : 'pause')}
                      >
                        {m.paused ? 'Reprendre la mission' : 'Mettre la mission en pause'}
                      </Button>
                    )}
                    <AlertDialog
                      trigger={
                        <Button variant="ghost" disabled={blocked}>
                          Abandonner
                        </Button>
                      }
                      title={`Abandonner « ${ticket?.identifier ?? m.creation?.title ?? m.identifier} » ?`}
                      action="Confirmer l’abandon"
                      disabled={blocked}
                      toggled={confirmAbandon}
                      confirm={() => action('abandon')}
                    >
                      <p>
                        Fleet ne lancera plus aucun travail pour cette mission. Cet abandon est définitif.
                        {!ticket && ' Un ticket créé dans Linear y restera.'}
                      </p>
                      {!!view.workers?.length && (
                        <p className="mt-2">
                          Les agents en cours seront arrêtés et leur décision en attente retirée.
                        </p>
                      )}
                    </AlertDialog>
                  </div>
                  <small>
                    {ticket
                      ? 'La pause retient les prochains départs. Le travail déjà lancé peut continuer.'
                      : 'Abandonner empêche tout départ. Un ticket créé dans Linear y restera.'}
                  </small>
                </>
              )}
              {p?.state !== 'approved' && <Work view={view} decide={decide} inspect={inspect} />}
              {!!view.history?.length && (
                <Disclosure summary="Versions précédentes">
                  {view.history.map((old) => (
                    <Proposal key={old.revision} plan={old} at={scope.board.at} />
                  ))}
                  {view.history.at(-1)!.revision > 1 && (
                    <Button
                      variant="outline"
                      disabled={disabled}
                      onClick={() => detail(m.id, view.history!.at(-1)!.revision)}
                    >
                      Versions plus anciennes
                    </Button>
                  )}
                </Disclosure>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}
