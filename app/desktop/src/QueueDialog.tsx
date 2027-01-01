import { useLayoutEffect, useRef, useState } from 'react';
import { StatusLabel, type Tone } from '#components/status-label';
import { Button, type Wait } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { dated, dateLabel, hostOf, unsent, verificationRecourse } from './board';
import type { Reading, Scope } from './desktop';
import type { Detail } from './decisions';
import { exchange } from './dialogue';
import { shortName, wholeName } from './names';
import { block, ProposalDetail, refusing } from './ProposalDetail';
import { outcomeOf, restarts, type Proposal, type Verdict } from './proposals';
import { vibrate } from './phone';
import { continuesQueue, type QueueKind, type QueuePage, type QueueRow, type QueueSelection } from './queue';
import { ended, useTraversal } from './traversal';
import { Leaving, until, WaitingLine } from './waiting-line';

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

const changed = {
  stale: 'La liste a changé ou expiré depuis sa lecture. Aucune demande n’a été remplacée par une autre.',
  moved: 'Cette demande a changé pendant son ouverture. Rien n’a été ouvert.',
};

/** Why the row holds its place, with the date it rests on. Nothing is inferred beyond it. */
function reasonOf(row: QueueRow, at: number) {
  const now = new Date(at).toISOString();
  switch (row.reason) {
    case 'effectUnknown':
      return 'Aucune confirmation reçue';
    case 'deadline':
      if (row.deadline == null) return 'Échéance proche';
      return `${row.deadline <= at ? 'Échéance dépassée' : 'Échéance'} · ${dateLabel(row.deadline, now)}`;
    case 'blocked':
      return 'Un travail attend la réponse';
    case 'escalated':
      return 'Transmise pour décision';
    case 'approval':
      return row.expires == null ? 'Attend ton accord' : `Attend ton accord · expire ${dated('à', row.expires, now)}`;
  }
}

const source = (row: QueueRow, subject: string | null) =>
  [row.project ?? 'Projet non précisé', subject].filter(Boolean).join(' · ');
/** The only part that tells two rows with the same labels apart. */
const mark = (row: QueueRow) => 'Réf. ' + row.reference.slice(0, 8);

const since = (row: QueueRow, at: number) =>
  row.since == null ? 'Date inconnue' : dated('Depuis', row.since, new Date(at).toISOString());

function Entry({ board, row, at, busy, open }: { board: Reading; row: QueueRow; at: number; busy: boolean; open: () => unknown }) {
  const { tone, title } = kinds[row.kind];
  const way =
    row.route === 'decision'
      ? 'Ouvrir la décision'
      : row.kind === 'proposal' && board.desktop.proposals
        ? 'Lire et décider'
        : 'Voir le détail · lecture seule';
  return (
    <li className="border-t border-border first:border-t-0">
      <Button variant="ghost" size="row" className="scroll-my-1 focus:bg-accent" data-reference={row.reference} aria-disabled={busy} onClick={open}>
        <span className="grid min-w-0 flex-1 gap-1">
          <span className="flex flex-wrap items-baseline justify-between gap-x-3">
            <StatusLabel tone={tone} className="text-sm/5 font-medium">
              {title}
            </StatusLabel>
            <span className="text-xs/5 text-muted-foreground tabular-nums">
              {since(row, at)} · {mark(row)}
            </span>
          </span>
          <span className="text-sm/5 font-medium" title={row.subject ? wholeName(row.subject, board) : undefined}>
            {source(row, row.subject && shortName(row.subject, board))}
            {row.members > 1 && ` · ${row.members} questions`}
          </span>
          <span className="flex flex-wrap items-baseline justify-between gap-x-3 text-muted-foreground">
            <span className="text-sm/5">{reasonOf(row, at)}</span>
            <span className="text-xs/5">{way}</span>
          </span>
        </span>
      </Button>
    </li>
  );
}

/** Exact, read-only facts and where the owner can act. No link or action is made up here. */
function Exact({ scope, selection }: { scope: Scope; selection: QueueSelection }) {
  const { row, ids, at } = selection;
  const host = hostOf(scope.target);
  const when = (value: number) => dateLabel(value, new Date(at).toISOString());
  const facts = [
    ['Source', source(row, row.subject && wholeName(row.subject, scope.board))],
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
      <dl className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-2 text-sm/5">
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
          <code key={id} className="rounded-md bg-secondary px-3 py-2 text-sm select-all">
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
  /** Leaves for the repository checks, where this daemon offers them. */
  openAccess?: () => void;
  /** Leaves for the blocked agents, where this daemon offers them. */
  openBlockages?: () => void;
  close: () => void;
}

/**
 * The owner's whole queue beyond the board's cut. Only a gesture reads it: opening,
 * continuing, reloading or choosing a row. Whatever breaks the traversal erases it,
 * and nothing replaces it without a new gesture.
 */
export function Queue({ scope, connection, sending, blocked, trust, decide, openAccess, openBlockages, close }: Props) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const { list, exact, end, note, busy, asked, body, erase, ask, hold, open, extend, show, back } =
    useTraversal<QueuePage, QueueSelection & { proposal?: Proposal }>(connection, () => void first());
  const [outcome, setOutcome] = useState<ReturnType<typeof outcomeOf> & { typed?: string }>();
  const [sent, setSent] = useState<{ id: string; wait?: Wait }>();
  const told = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => told.current?.focus(), [outcome]);

  async function first() {
    if (busy || !connection) return;
    erase();
    setSent(undefined);
    const reply = await ask(() => exchange(scope, 'attention', { epoch }));
    if (!reply) return;
    if (reply.state === 'stale') return erase(changed.stale);
    if (reply.state !== 'page') return erase(ended.unread);
    open(reply);
  }

  async function next() {
    if (busy || !list?.next) return;
    const { instance, next: cursor } = list;
    const reply = await ask(() => exchange(scope, 'attention', { epoch, instance, cursor }));
    if (!reply) return;
    if (reply.state === 'stale') return erase(changed.stale);
    if (reply.state !== 'page' || !continuesQueue(list, reply))
      return erase(ended.unread);
    extend(list, reply);
  }

  async function activate(row: QueueRow) {
    if (busy || !list) return;
    setOutcome(undefined);
    if (row.route === 'decision' && sending)
      return hold('Un envoi attend sa confirmation. Ouvre une autre décision ensuite.');
    const { kind, reference, revision } = row;
    const chosen = await ask(() =>
      exchange(scope, 'attention', { epoch, instance: list.instance, row: { kind, reference, revision } }),
    );
    if (!chosen) return;
    if (chosen.state === 'stale') return erase(changed.stale);
    if (chosen.state !== 'selected') return erase(ended.unread);
    const id = chosen.ids[0];
    if (row.kind === 'proposal' && scope.board.desktop.proposals) {
      const proposal = await ask(() => exchange(scope, 'proposal', { act: 'read', id }));
      if (!proposal) return;
      if (proposal.status !== 'pending') return erase(changed.moved);
      return show({ ...chosen, proposal });
    }
    if (chosen.row.route !== 'decision' || !scope.board.desktop.decisions) return show(chosen);
    const detail = await ask(() => exchange(scope, 'decision', { epoch, id }));
    if (!detail) return;
    // The question may have moved between the two reads. Never follow it.
    if (
      detail.state !== 'open' ||
      detail.id !== id ||
      detail.revision !== chosen.editor ||
      !detail.questions.length
    )
      return erase(changed.moved);
    decide(detail);
  }

  /** One verdict, sent once. When its reply is lost, the proposal itself says what became of it. `false` when it still waits. */
  async function settle({ id }: Proposal, verdict: Verdict) {
    if (busy || !connection) return false;
    let reply = 'given' as Parameters<typeof outcomeOf>[2];
    const after = await ask(async (signal) => {
      try {
        return await until(exchange(scope, 'proposal', { id, ...verdict }), {
          says: 'Fleet n’a pas encore répondu. Tu peux aller ailleurs, elle est en route.',
          told: (wait) => signal.aborted || setSent({ id, wait }),
          async receipt() {
            const now = await exchange(scope, 'proposal', { act: 'read', id });
            if (now.status === 'pending') return undefined;
            reply = 'lost';
            return now;
          },
        });
      } catch (error) {
        if (error === 'refused' || unsent(error)) throw error;
        reply = error === 'rejected' ? 'refused' : 'lost';
        return exchange(scope, 'proposal', { act: 'read', id }).catch(() => null);
      }
    });
    if (after === undefined) return false;
    if (!after) return erase('Fleet ne répond plus. Recharge la liste pour savoir si ta décision est passée.');
    const became = outcomeOf(verdict.act, after, reply);
    // A verdict without a reply may still arrive: another one waits for a new reading.
    if (after.status === 'pending') {
      if (reply === 'lost') erase(became.text);
      else hold(became.text);
      return false;
    }
    const accepted =
      reply !== 'refused' &&
      (verdict.act === 'reject'
        ? after.status === 'rejected'
        : !['pending', 'rejected', 'expired'].includes(after.status));
    if (accepted) vibrate('confirm');
    refusing(scope, id).set(null);
    erase();
    // Settled, it opens no more: what was typed and may not have been kept has no other place.
    setOutcome({ ...became, typed: verdict.act === 'reject' && reply !== 'given' ? verdict.note : undefined });
    if (!restarts(after)) await first();
  }

  const apart = [
    blocked > 0 && plural(blocked, 'session bloquée', 'sessions bloquées'),
    trust > 0 && `${trust} accès à vérifier`,
  ].filter(Boolean);
  const exits = [
    openBlockages && { label: 'Voir les agents bloqués', open: openBlockages },
    openAccess && { label: 'Voir les accès par dépôt', open: openAccess },
  ].filter((exit) => !!exit);
  if (trust > 0 && !blocked) exits.reverse();
  // What no exit reaches keeps its terminal guidance, named as such.
  const left = [
    blocked > 0 && !openBlockages && 'Agents bloqués',
    trust > 0 && !openAccess && 'Accès à vérifier',
  ].filter(Boolean);
  const shown = list?.rows.length ?? 0;
  const reads = { since: asked, says: 'Fleet lit la liste.' };
  /** Back on the list, it is still what is waited for. */
  const verdict = busy ? sent?.wait : undefined;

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
              during="Lecture…"
              wait={verdict}
              onClick={() => {
                setOutcome(undefined);
                return first();
              }}
            >
              Recharger la liste
            </Button>
            {list?.next && (
              <Button variant="outline" aria-disabled={busy} during="Lecture…" onClick={next}>
                Afficher la suite
              </Button>
            )}
            <WaitingLine wait={list && busy ? (verdict ?? reads) : undefined} className="-order-1 my-0 basis-full" />
          </>
        )
      }
    >
      <div
        role="status"
        className="text-sm/5 empty:hidden pointer-coarse:sticky pointer-coarse:-top-4 pointer-coarse:z-10 pointer-coarse:-mt-4 pointer-coarse:bg-popover pointer-coarse:pt-4"
      >
        {outcome && (
          <p ref={told} tabIndex={-1} className="mt-0 mb-3">
            <StatusLabel tone={outcome.tone}>{outcome.text}</StatusLabel>
          </p>
        )}
        {busy && !list && <Leaving wait={reads}>Lecture de la liste…</Leaving>}
        {note && !exact?.proposal && (
          <StatusLabel as="p" tone="warning" className="mt-0 mb-3">
            {note}
          </StatusLabel>
        )}
        {end && (
          <StatusLabel as="p" tone="warning" className="m-0">
            {end}
          </StatusLabel>
        )}
      </div>
      {outcome?.typed && (
        <div className="mb-4 grid gap-1 text-sm/5">
          <p className="m-0 text-muted-foreground">Ce que tu avais écrit</p>
          <p className={`${block} select-all`}>{outcome.typed}</p>
        </div>
      )}
      {exact?.proposal ? (
        <ProposalDetail
          key={exact.proposal.id}
          scope={scope}
          proposal={exact.proposal}
          at={exact.at}
          busy={busy}
          wait={busy && sent?.id === exact.proposal.id ? sent.wait : undefined}
          problem={note}
          decide={(verdict) => exact.proposal && settle(exact.proposal, verdict)}
        />
      ) : (
        exact && <Exact scope={scope} selection={exact} />
      )}
      {list && (
        <div hidden={!!exact} className="grid gap-4">
          {shown > 0 ? (
            <ul aria-label="Demandes" aria-busy={busy} className="m-0 list-none p-0">
              {list.rows.map((row) => (
                <Entry
                  key={row.reference}
                  board={scope.board}
                  row={row}
                  at={list.at}
                  busy={busy}
                  open={() => activate(row)}
                />
              ))}
            </ul>
          ) : (
            <p className="m-0 text-sm/5">Aucune demande dans cette liste.</p>
          )}
          <section
            role="note"
            aria-label="Hors de cette liste"
            className="rounded-xl border px-4 py-3 text-xs/5 text-muted-foreground"
          >
            <p className="m-0 text-sm/5 text-foreground">
              {apart.length
                ? `Hors de cette liste · ${apart.join(' · ')}`
                : 'Hors de cette liste · agents bloqués et accès à vérifier'}
            </p>
            {exits.length > 0 ? (
              <>
                <p className="m-0">Un résumé partiel du relevé.</p>
                <div className="flex flex-wrap gap-x-4">
                  {exits.map(({ label, open }) => (
                    <Button key={label} variant="link" className="h-auto p-0 text-sm text-foreground" onClick={open}>
                      {label}
                    </Button>
                  ))}
                </div>
                {left.length > 0 && <p className="m-0">{left.join(' · ')} · {verificationRecourse(scope.target)}</p>}
              </>
            ) : (
              <p className="m-0">Un résumé partiel du relevé, sans lecture exacte. {verificationRecourse(scope.target)}</p>
            )}
          </section>
        </div>
      )}
    </Dialog>
  );
}
