import { useState } from 'react';
import { StatusLabel, StatusMark } from '#components/status-label';
import {
  continuesBlockages,
  seen,
  type BlockageGap,
  type BlockagePage,
  type SeenBlockage,
} from './blockages';
import { dated, lasted } from './board';
import type { Reading, Scope } from './desktop';
import { exchange } from './dialogue';
import { ListSection, Rest, Unchanged, type ListProps } from './ListSection';
import { shortName, wholeName } from './names';
import { ended, useTraversal } from './traversal';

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
  blocked: { row: 'Vu bloqué', one: 'session bloquée', many: 'sessions bloquées' },
  blockedOrError: { row: 'Vu bloqué ou en erreur', one: 'session bloquée ou en erreur', many: 'sessions bloquées ou en erreur' },
};

const capital = (words: string) => words[0].toUpperCase() + words.slice(1);

/** How many sessions were read, and what the reading took. */
function told({ counts, rows, observedAt }: BlockagePage<SeenBlockage>, now: string) {
  const read = `relevé ${lasted(rows[0]?.seenAt ?? observedAt, observedAt, now)}`;
  return counts.open ? `${plural(counts.open, 'session ouverte', 'sessions ouvertes')} · ${read}` : capital(read);
}

/** Only a reading of every session may say that nobody waits. What it could not tell is counted. */
function Says({ list: { counts, partial, omitted, next }, words }: { list: BlockagePage<SeenBlockage>; words: (typeof states)[keyof typeof states] }) {
  return (
    <>
      {!counts.open && <p>Aucune session ouverte.</p>}
      {counts.open > 0 && !partial && <p>Aucun agent n’attend dans un terminal. Toutes les sessions ont été lues.</p>}
      {counts.blocked > 0 && (
        <p>
          <span className="text-foreground">{plural(counts.blocked, words.one, words.many)}.</span> Ce relevé ne dit ni depuis quand, ni ce que l’agent attend. Ouvre son terminal sur cette machine, puis relève à nouveau les sessions.
        </p>
      )}
      {omitted > 0 && !next && (
        <StatusLabel as="p" tone="warning">
          {omitted > 1
            ? `Relevé interrompu faute de temps : les ${omitted} autres sessions ne peuvent pas être affichées.`
            : 'Relevé interrompu faute de temps : la dernière session ne peut pas être affichée.'}
        </StatusLabel>
      )}
      {counts.unresolved > 0 && (
        <>
          <StatusLabel as="p" tone="warning">
            {plural(counts.unresolved, 'session', 'sessions')} sans état établi. Un blocage reste possible.
          </StatusLabel>
          <ul aria-label="Sessions sans état établi" className="flex flex-wrap gap-x-3">
            {gaps.map(([gap, says]) => counts.reasons[gap] > 0 && <li key={gap}>{says(counts.reasons[gap])}</li>)}
          </ul>
        </>
      )}
    </>
  );
}

/** Text only: nothing here opens, selects or answers an agent. */
function Entry({ row, board }: { row: SeenBlockage; board: Reading }) {
  return (
    <li tabIndex={-1} data-reference={row.reference} className="grid scroll-my-4 grid-cols-[1.125rem_minmax(0,1fr)] gap-x-3 py-2">
      <StatusMark tone={row.state === 'blocked' ? 'attention' : 'warning'} className="h-lh w-4.5" />
      <span className="grid">
        <span className="font-medium" title={row.agent ? wholeName(row.agent, board) : undefined}>
          {nameOf(row, board)}
        </span>
        <span className="fact flex flex-wrap gap-x-3">
          <span>
            {states[row.state].row} {dated('à', row.seenAt, board.at)}
          </span>
          <span>
            {row.openedAt == null ? 'Ouverture de la session inconnue' : `Session ouverte ${dated('à', row.openedAt, board.at)}`} · Réf.{' '}
            {row.reference.slice(0, 8)}
          </span>
        </span>
      </span>
    </li>
  );
}

/**
 * The agents the host showed as blocked at one time. Only a gesture observes them: opening the page,
 * continuing or reading again. It proves neither since when nor why, so it offers no action, and
 * its counts are never compared with the board's summary.
 */
export function Blockages({ scope, connection, offered, asks, led, turn, openQueue }: ListProps & { scope: Scope }) {
  const { board } = scope;
  const { epoch } = board.desktop.feed.cursor;
  const [pressed, press] = useState<'first' | 'next'>('first');
  const reading = useTraversal<BlockagePage<SeenBlockage>, never>(connection, () => void (turn.current = first()), { asks });
  const { list, note, busy, asked, erase, ask, hold, open, extend } = reading;

  async function first() {
    if (busy || !connection) return;
    press('first');
    const reply = await ask(() => exchange(scope, 'blockages', { epoch }));
    if (!reply) return;
    if (reply.state === 'page') return open(seen(reply));
    if (reply.state === 'busy' && list) return hold(absent.busy);
    erase(absent[reply.state]);
  }

  async function next() {
    if (busy || !list?.next) return;
    press('next');
    const { instance, next: cursor } = list;
    const reply = await ask(() => exchange(scope, 'blockages', { epoch, instance, cursor }));
    if (!reply) return;
    if (reply.state === 'busy') return hold(absent.busy);
    if (reply.state === 'stale') return erase(absent.stale);
    if (reply.state !== 'page' || !continuesBlockages(list, reply)) return erase(ended.unread);
    extend(list, seen(reply));
  }

  if (!offered) return null;
  const wait = (act: typeof pressed) => busy && pressed === act && { since: asked, says: 'Fleet relève l’état des agents.' };
  const words = states[list?.rows[0]?.state ?? 'blocked'];
  return (
    <ListSection
      title="Terminaux"
      part="blockages"
      words={{ reads: 'Relevé des agents…', none: 'Aucun relevé possible pour l’instant.', again: 'Relever à nouveau', during: 'Relevé…' }}
      reading={reading}
      wait={wait('first')}
      can={!!connection}
      first={first}
      unchanged={pressed === 'first' && note}
      led={led}
      says={list && <Says list={list} words={words} />}
      facts={list && told(list, board.at)}
      openQueue={openQueue}
    >
      {list && list.rows.length > 0 && (
        <ul aria-label={capital(words.many)} aria-busy={busy}>
          {list.rows.map((row) => (
            <Entry key={row.reference} row={row} board={board} />
          ))}
        </ul>
      )}
      <Unchanged note={pressed === 'next' && note} />
      {list?.next && <Rest shown={`${plural(list.rows.length, 'affichée', 'affichées')} sur ${list.counts.blocked}`} busy={busy} wait={wait('next')} next={next} />}
    </ListSection>
  );
}
