import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import {
  continuesBlockages,
  seen,
  type BlockageGap,
  type BlockagePage,
  type SeenBlockage,
} from './blockages';
import { dated, hostOf, lasted } from './board';
import type { Reading, Scope } from './desktop';
import { exchange } from './dialogue';
import { shortName, wholeName } from './names';
import { ended, useTraversal } from './traversal';
import { Leaving, WaitingLine } from './waiting-line';

const plural = (n: number, one: string, many: string) => `${n} ${n > 1 ? many : one}`;

/** No answer is an answer about the agents. Each one says what happened, and nothing more. */
const absent = {
  stale: 'Les sessions ont changé ou le relevé a expiré. Aucun agent n’a été remplacé par un autre.',
  busy: 'Un autre relevé est en cours. Réessaie dans un instant.',
};

/** What keeps a session without a state. A trust dialog comes first: the owner can see it. */
const gaps: [BlockageGap, (n: number) => string][] = [
  ['dialog', (n) => `${n} sur une demande de confiance de Claude Code`],
  ['foreign', (n) => `${n} hors du terminal géré par Fleet`],
  ['transition', (n) => `${n} en ouverture ou en fermeture`],
  ['identity', (n) => `${n} sans processus identifié`],
  ['background', (n) => `${n} avec un autre programme au premier plan`],
  ['pane', (n) => `${n} au terminal introuvable ou en double`],
  ['unknown', (n) => `${n} dans un état inconnu de Fleet`],
  ['unreadable', (n) => plural(n, 'illisible', 'illisibles')],
  ['timeout', (n) => `${n} sans réponse à temps`],
  ['skipped', (n) => plural(n, 'non lue, faute de temps', 'non lues, faute de temps')],
];

const nameOf = ({ agent, rank: { ordinal, total } }: SeenBlockage, board: Reading) =>
  (agent ? shortName(agent, board) : 'Agent sans nom lisible') + (total > 1 ? ` · session ${ordinal} sur ${total}` : '');
/** One host gives the same word to both: Fleet does not choose between them. */
const states = {
  blocked: { row: 'Bloqué', one: 'session bloquée', many: 'sessions bloquées' },
  blockedOrError: { row: 'Bloqué ou en erreur', one: 'session bloquée ou en erreur', many: 'sessions bloquées ou en erreur' },
};

/** Text only: nothing here opens, selects or answers an agent. */
function Entry({ row, board }: { row: SeenBlockage; board: Reading }) {
  return (
    <li
      tabIndex={-1}
      data-reference={row.reference}
      className="grid scroll-my-1 gap-1 border-t border-border px-2 py-2 first:border-t-0 focus:bg-secondary focus-visible:-outline-offset-2"
    >
      <span className="flex flex-wrap items-baseline justify-between gap-x-3">
        <span className="text-sm/5 font-medium" title={row.agent ? wholeName(row.agent, board) : undefined}>
          {nameOf(row, board)}
        </span>
        <span className="text-xs/5 text-muted-foreground tabular-nums">
          Vu {dated('à', row.seenAt, board.at)} · Réf. {row.reference.slice(0, 8)}
        </span>
      </span>
      <span className="flex flex-wrap items-baseline justify-between gap-x-3">
        <StatusLabel tone="warning" className="text-sm/5">
          {states[row.state].row}
        </StatusLabel>
        <span className="text-xs/5 text-muted-foreground tabular-nums">
          {row.openedAt == null ? 'Ouverture de la session inconnue' : `Session ouverte ${dated('à', row.openedAt, board.at)}`}
        </span>
      </span>
    </li>
  );
}

interface Props {
  scope: Scope;
  /** The daemon run and the link it was read through, or null while the link is down. */
  connection: string | null;
  /** Back to the owner's queue, when it led here. It reads a new first page. */
  openQueue?: () => void;
  close: () => void;
}

/**
 * The agents the host showed as blocked at one time. Only a gesture observes them: opening,
 * continuing or reloading. It proves neither since when nor why, so it offers no action, and
 * its counts are never compared with the board's summary.
 */
export function Blockages({ scope, connection, openQueue, close }: Props) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const { list, end, note, busy, asked, body, erase, ask, hold, open, extend } = useTraversal<
    BlockagePage<SeenBlockage>,
    never
  >(connection, () => void first());

  async function first() {
    if (busy || !connection) return;
    erase();
    const reply = await ask(() => exchange(scope, 'blockages', { epoch }));
    if (!reply) return;
    if (reply.state === 'page') return open(seen(reply));
    erase(absent[reply.state]);
  }

  async function next() {
    if (busy || !list?.next) return;
    const { instance, next: cursor } = list;
    const reply = await ask(() => exchange(scope, 'blockages', { epoch, instance, cursor }));
    if (!reply) return;
    if (reply.state === 'busy') return hold(absent.busy);
    if (reply.state === 'stale') return erase(absent.stale);
    if (reply.state !== 'page' || !continuesBlockages(list, reply)) return erase(ended.unread);
    extend(list, seen(reply));
  }

  const host = hostOf(scope.target);
  const shown = list?.rows.length ?? 0;
  const words = states[list?.rows[0]?.state ?? 'blocked'];
  const until = list?.observedAt ?? 0;
  const reads = { since: asked, says: 'Fleet relève l’état des agents.' };
  const since = list?.rows[0]?.seenAt ?? until;

  return (
    <Dialog
      label="Agents bloqués"
      close={close}
      body={body}
      className="w-[min(94vw,44rem)]"
      header={
        <>
          <h2 className="m-0 text-sm/5 font-semibold">Agents bloqués</h2>
          {list && (
            <p className="m-0 text-xs/5 text-muted-foreground">
              <span>
                {[
                  plural(list.counts.blocked, words.one, words.many),
                  plural(list.counts.clear, 'non bloquée', 'non bloquées'),
                  `${list.counts.unresolved} sans état établi`,
                ].join(' · ')}
              </span>
              <br />
              <span>
                Relevé {lasted(since, until, scope.board.at)} ·{' '}
                {plural(list.counts.open, 'session ouverte', 'sessions ouvertes')} sur {host}
              </span>
            </p>
          )}
        </>
      }
      footer={
        <>
          <div role="status" className="w-full text-sm/5 empty:hidden">
            {note && (
              <StatusLabel as="p" tone="warning" className="m-0">
                {note}
              </StatusLabel>
            )}
          </div>
          {list && shown > 0 && (
            <p className="m-0 mr-auto text-sm/5">
              {plural(shown, words.one + ' affichée', words.many + ' affichées')}
              {list.omitted > 0 ? ` sur ${shown + list.omitted}` : ' · fin de la liste'}
            </p>
          )}
          {openQueue && (
            <Button variant="ghost" onClick={openQueue}>
              Retour aux demandes
            </Button>
          )}
          <Button
            variant="outline"
            data-part="reload"
            aria-disabled={busy || !connection}
            during="Relevé…"
            onClick={first}
          >
            Relever à nouveau
          </Button>
          {list?.next && (
            <Button variant="outline" aria-disabled={busy} during="Lecture…" onClick={next}>
              Afficher la suite
            </Button>
          )}
          <WaitingLine wait={list && busy ? reads : undefined} className="-order-1 my-0 basis-full" />
        </>
      }
    >
      <div role="status" className="text-sm/5 empty:hidden">
        {busy && !list && <Leaving wait={reads}>Relevé des agents…</Leaving>}
        {end && (
          <StatusLabel as="p" tone="warning" className="m-0">
            {end}
          </StatusLabel>
        )}
      </div>
      {list && (
        <div className="grid gap-4">
          {list.counts.open === 0 && <p className="m-0 text-sm/5">Aucune session ouverte.</p>}
          {list.counts.open > 0 && !list.partial && (
            <p className="m-0 text-sm/5">Aucun agent bloqué vu au relevé {dated('de', until, scope.board.at)}.</p>
          )}
          {list.omitted > 0 && !list.next && (
            <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
              {list.omitted > 1
                ? `Relevé interrompu faute de temps : les ${list.omitted} autres sessions ne peuvent pas être affichées.`
                : 'Relevé interrompu faute de temps : la dernière session ne peut pas être affichée.'}
            </StatusLabel>
          )}
          {list.counts.unresolved > 0 && (
            <div className="grid gap-1 text-sm/5">
              <StatusLabel as="p" tone="warning" className="m-0">
                {list.counts.unresolved > 1
                  ? `${list.counts.unresolved} sessions sans état établi. Un blocage reste possible.`
                  : '1 session sans état établi. Un blocage reste possible.'}
              </StatusLabel>
              <ul
                aria-label="Sessions sans état établi"
                className="m-0 flex list-none flex-wrap gap-x-3 gap-y-1 p-0 text-sm/5 text-muted-foreground"
              >
                {gaps.map(
                  ([gap, says]) =>
                    list.counts.reasons[gap] > 0 && <li key={gap}>{says(list.counts.reasons[gap])}</li>,
                )}
              </ul>
            </div>
          )}
          {shown > 0 && (
            // No row holds a control: the list itself lets the keyboard scroll it.
            <ul tabIndex={0} aria-label={words.many[0].toUpperCase() + words.many.slice(1)} aria-busy={busy} className="m-0 list-none p-0">
              {list.rows.map((row) => (
                <Entry key={row.reference} row={row} board={scope.board} />
              ))}
            </ul>
          )}
          <p className="m-0 text-sm/5 text-muted-foreground">
            Un relevé daté, distinct du résumé de l’accueil.
            {shown > 0 && ' Ce relevé ne dit ni depuis quand, ni ce que l’agent attend.'}
          </p>
        </div>
      )}
    </Dialog>
  );
}
