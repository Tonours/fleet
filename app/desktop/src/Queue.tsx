import { useLayoutEffect, useRef, useState } from 'react';
import { StatusLabel, type Tone } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { dateLabel, failureOf, failures, verificationRecourse } from './board';
import type { Scope } from './desktop';
import type { Detail } from './decisions';
import { exchange } from './dialogue';
import { continuesQueue, type QueueKind, type QueuePage, type QueueRow, type QueueSelection } from './queue';

const plural = (n: number, one: string, many: string) => `${n} ${n > 1 ? many : one}`;

const kinds: Record<QueueKind, { tone: Tone; title: string; count: (n: number) => string }> = {
  unknown: {
    tone: 'warning',
    title: 'Effet incertain',
    count: (n) => plural(n, 'effet incertain', 'effets incertains'),
  },
  question: { tone: 'attention', title: 'Question', count: (n) => plural(n, 'question', 'questions') },
  proposal: { tone: 'attention', title: 'Proposition', count: (n) => plural(n, 'proposition', 'propositions') },
};

const ended = {
  lost: 'Fleet a redémarré ou la connexion a changé. La liste est effacée.',
  stale: 'La liste a changé ou expiré depuis sa lecture. Aucune demande n’a été remplacée par une autre.',
  moved: 'Cette demande a changé pendant son ouverture. Rien n’a été ouvert.',
  unread: 'Réponse de Fleet illisible. La liste est effacée.',
};

/** Why the row holds its place, with the date it rests on. Nothing is inferred beyond it. */
function reasonOf(row: QueueRow, at: number) {
  const moment = (value: number) => dateLabel(value, new Date(at).toISOString());
  switch (row.reason) {
    case 'effectUnknown':
      return 'Aucune confirmation reçue';
    case 'deadline':
      if (row.deadline == null) return 'Échéance proche';
      return `${row.deadline <= at ? 'Échéance dépassée' : 'Échéance'} · ${moment(row.deadline)}`;
    case 'blocked':
      return 'Un travail attend la réponse';
    case 'escalated':
      return 'Transmise pour décision';
    case 'approval':
      return row.expires == null ? 'Attend ton accord' : `Attend ton accord · expire ${moment(row.expires)}`;
  }
}

const source = (row: QueueRow) =>
  [row.project ?? 'Projet non précisé', row.subject].filter(Boolean).join(' · ');
/** The only part that tells two rows with the same labels apart. */
const mark = (row: QueueRow) => 'Réf. ' + row.reference.slice(0, 8);

const since = (row: QueueRow, at: number) =>
  row.since == null ? 'Date inconnue' : `Depuis ${dateLabel(row.since, new Date(at).toISOString())}`;

function Entry({ row, at, busy, open }: { row: QueueRow; at: number; busy: boolean; open: () => void }) {
  const { tone, title } = kinds[row.kind];
  return (
    <li className="border-t border-border first:border-t-0">
      <Button variant="ghost" size="row" className="scroll-my-1 focus:bg-accent" data-reference={row.reference} aria-disabled={busy} onClick={open}>
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className="flex flex-wrap items-baseline justify-between gap-x-3">
            <StatusLabel tone={tone} className="text-sm/5 font-medium">
              {title}
            </StatusLabel>
            <span className="text-xs/5 text-muted-foreground tabular-nums">
              {since(row, at)} · {mark(row)}
            </span>
          </span>
          <span className="text-sm/5 font-medium">
            {source(row)}
            {row.members > 1 && ` · ${row.members} questions`}
          </span>
          <span className="flex flex-wrap items-baseline justify-between gap-x-3 text-muted-foreground">
            <span className="text-sm/5">{reasonOf(row, at)}</span>
            <span className="text-xs/5">
              {row.route === 'decision' ? 'Ouvrir la décision' : 'Voir le détail · lecture seule'}
            </span>
          </span>
        </span>
      </Button>
    </li>
  );
}

/** Exact, read-only facts and where the owner can act. No link or action is made up here. */
function Exact({ scope, selection }: { scope: Scope; selection: QueueSelection }) {
  const { row, ids, at } = selection;
  const host = scope.target === 'local' ? 'ce poste' : scope.target;
  const when = (value: number) => dateLabel(value, new Date(at).toISOString());
  const facts = [
    ['Source', source(row)],
    ['Référence', mark(row)],
    ['Qui décide', 'Toi'],
    ['Raison', reasonOf(row, at)],
    ['Depuis', row.since == null ? 'Date inconnue' : when(row.since)],
    ['Lu à', when(at)],
  ];
  const option = row.kind === 'question' ? '--question' : '--proposal';
  // A group has one id for the editor only: the command line does not know it.
  const known = ids.filter((id) => !id.startsWith('group:'));
  return (
    <section aria-label="Détail exact" className="grid gap-4">
      <h2 tabIndex={-1} data-part="exact" className="m-0 text-base/6 font-semibold">
        {kinds[row.kind].title}
      </h2>
      <dl className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1.5 text-sm/5">
        {facts.map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-muted-foreground">{name}</dt>
            <dd className="m-0">{value}</dd>
          </div>
        ))}
      </dl>
      <div className="grid gap-2 text-sm/5">
        <p className="m-0">
          {known.length
            ? `Cette fenêtre ne décide rien. Pour lire la demande, lance sur ${host} :`
            : `L’éditeur de décision n’est pas disponible ici. Ouvre Fleet sur ${host}.`}
        </p>
        {known.map((id) => (
          <code key={id} className="rounded-md bg-secondary px-2.5 py-1.5 text-[0.8125rem]/5 select-all">
            {`fleet context ${option} ${id}`}
          </code>
        ))}
        {known.length > 0 && (
          <p className="m-0 text-muted-foreground">
            La commande relit l’état actuel. Il peut différer de ce relevé.
          </p>
        )}
      </div>
    </section>
  );
}

interface Props {
  scope: Scope;
  /** The daemon run and the link it was read through, or null while the link is down. */
  connection: string | null;
  /** A decision is being sent: it keeps its place until it is confirmed. */
  sending: boolean;
  /** Counted on the board alone, its cut included. */
  blocked: number;
  trust: number;
  decide: (detail: Detail) => void;
  close: () => void;
}

/**
 * The owner's whole queue beyond the board's cut. Only a gesture reads it: opening,
 * continuing, reloading or choosing a row. Whatever breaks the traversal erases it,
 * and nothing replaces it without a new gesture.
 */
export function Queue({ scope, connection, sending, blocked, trust, decide, close }: Props) {
  const [list, setList] = useState<QueuePage>();
  const [exact, setExact] = useState<QueueSelection>();
  const [end, setEnd] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [held, setHeld] = useState(false);
  const [seen, setSeen] = useState(connection);
  const body = useRef<HTMLDivElement>(null);
  const request = useRef(0);
  const focus = useRef<string>(undefined);
  const epoch = scope.board.desktop.feed.cursor.epoch;

  function erase(reason: string) {
    setList(undefined);
    setExact(undefined);
    setHeld(false);
    setBusy(false);
    setEnd(reason);
  }
  // Erased in the same render: no frame shows the rows of another daemon run.
  if (seen !== connection) {
    setSeen(connection);
    erase(ended.lost);
  }
  // A read belongs to the run and the window that asked for it.
  useLayoutEffect(
    () => () => {
      request.current++;
    },
    [connection],
  );

  /** The answer to the latest gesture, or nothing once another one or an erasure took over. */
  async function ask<T>(read: () => Promise<T>): Promise<T | undefined> {
    const mine = ++request.current;
    setBusy(true);
    setHeld(false);
    try {
      const reply = await read();
      if (mine === request.current) return reply;
    } catch (error) {
      if (mine === request.current)
        erase(`${error === 'rejected' ? 'Lecture refusée par Fleet' : failures[failureOf(error)]}. La liste est effacée.`);
    }
    return undefined;
  }

  async function first() {
    if (busy || !connection) return;
    setEnd(undefined);
    setList(undefined);
    const reply = await ask(() => exchange(scope, 'attention', { epoch }));
    if (!reply) return;
    if (reply.state === 'stale') return erase(ended.stale);
    if (reply.state !== 'page') return erase(ended.unread);
    setList(reply);
    setBusy(false);
  }

  async function next() {
    if (busy || !list?.next) return;
    const { instance, next: cursor } = list;
    const reply = await ask(() => exchange(scope, 'attention', { epoch, instance, cursor }));
    if (!reply) return;
    if (reply.state === 'stale') return erase(ended.stale);
    if (reply.state !== 'page' || !continuesQueue(list, reply))
      return erase(ended.unread);
    focus.current = `[data-reference="${reply.rows[0].reference}"]`;
    setList({ ...reply, rows: [...list.rows, ...reply.rows] });
    setBusy(false);
  }

  async function activate(row: QueueRow) {
    if (busy || !list) return;
    if (row.route === 'decision' && sending) return setHeld(true);
    const { kind, reference, revision } = row;
    const chosen = await ask(() =>
      exchange(scope, 'attention', { epoch, instance: list.instance, row: { kind, reference, revision } }),
    );
    if (!chosen) return;
    if (chosen.state === 'stale') return erase(ended.stale);
    if (chosen.state !== 'selected') return erase(ended.unread);
    if (chosen.row.route !== 'decision' || !scope.board.desktop.decisions) {
      focus.current = '[data-part=exact]';
      setExact(chosen);
      setBusy(false);
      return;
    }
    const id = chosen.ids[0];
    const detail = await ask(() => exchange(scope, 'decision', { epoch, id }));
    if (!detail) return;
    // The question may have moved between the two reads. Never follow it.
    if (
      detail.state !== 'open' ||
      detail.id !== id ||
      detail.revision !== chosen.editor ||
      !detail.questions.length
    )
      return erase(ended.moved);
    decide(detail);
  }

  function back() {
    if (exact) focus.current = `[data-reference="${exact.row.reference}"]`;
    setExact(undefined);
  }

  // Opening the window is the gesture that asks for the first page.
  useLayoutEffect(() => void first(), []);
  useLayoutEffect(() => {
    if (end) focus.current = '[data-part=reload]';
  }, [end]);
  useLayoutEffect(() => {
    if (!focus.current) return;
    const target = body.current
      ?.closest('[role=dialog]')
      ?.querySelector<HTMLElement>(focus.current);
    focus.current = undefined;
    target?.focus();
  });

  const apart = [
    blocked > 0 && plural(blocked, 'agent bloqué', 'agents bloqués'),
    trust > 0 && `${trust} accès à vérifier`,
  ].filter(Boolean);
  const shown = list?.rows.length ?? 0;

  return (
    <Dialog
      label="Toutes les demandes"
      close={close}
      body={body}
      className="w-[min(94vw,44rem)]"
      header={
        <>
          <h2 className="m-0 text-sm/5 font-semibold">Toutes les demandes</h2>
          {list && (
            <p className="m-0 text-xs/5 text-muted-foreground">
              {(Object.keys(kinds) as QueueKind[]).map((kind) => kinds[kind].count(list.totals[kind].total)).join(' · ')}
              <br />
              Sans les agents bloqués ni les accès à vérifier
            </p>
          )}
        </>
      }
      footer={
        exact ? (
          <Button variant="outline" onClick={back}>
            Retour à la liste
          </Button>
        ) : (
          <>
            {list && (
              <p className="m-0 mr-auto text-sm/5">
                {list.omitted > 0
                  ? `${plural(shown, 'demande affichée', 'demandes affichées')} sur ${shown + list.omitted}`
                  : `${plural(shown, 'demande affichée', 'demandes affichées')} · fin de la liste`}
              </p>
            )}
            <Button
              variant="outline"
              data-part="reload"
              aria-disabled={busy || !connection}
              onClick={() => void first()}
            >
              Recharger la liste
            </Button>
            {list?.next && (
              <Button variant="outline" aria-disabled={busy} onClick={() => void next()}>
                Afficher la suite
              </Button>
            )}
          </>
        )
      }
    >
      <div role="status" className="text-sm/5 empty:hidden">
        {busy && !list && 'Lecture de la liste…'}
        {held && (
          <StatusLabel as="p" tone="warning" className="mt-0 mb-3">
            Un envoi attend sa confirmation. Ouvre une autre décision ensuite.
          </StatusLabel>
        )}
        {end && (
          <StatusLabel as="p" tone="warning" className="m-0">
            {end}
          </StatusLabel>
        )}
      </div>
      {exact && <Exact scope={scope} selection={exact} />}
      {list && (
        <div hidden={!!exact} className="grid gap-4">
          {shown > 0 ? (
            <ul aria-label="Demandes" aria-busy={busy} className="m-0 list-none p-0">
              {list.rows.map((row) => (
                <Entry
                  key={row.reference}
                  row={row}
                  at={list.at}
                  busy={busy}
                  open={() => void activate(row)}
                />
              ))}
            </ul>
          ) : (
            <p className="m-0 text-sm/5">Aucune demande dans cette liste.</p>
          )}
          <section
            role="note"
            aria-label="Hors de cette liste"
            className="rounded-xl bg-surface-subtle px-3.5 py-2.5 text-xs/5 text-muted-foreground"
          >
            <p className="m-0 text-sm/5 text-foreground">
              {apart.length
                ? `Hors de cette liste · ${apart.join(' · ')}`
                : 'Hors de cette liste · agents bloqués et accès à vérifier'}
            </p>
            <p className="m-0">Un résumé partiel du relevé, sans lecture exacte. {verificationRecourse(scope.target)}</p>
          </section>
        </div>
      )}
    </Dialog>
  );
}
