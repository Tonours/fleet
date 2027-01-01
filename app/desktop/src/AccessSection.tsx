import { useState } from 'react';
import { Command } from '#components/command';
import { StatusLabel, StatusMark } from '#components/status-label';
import { Button } from '#components/ui/button';
import { continuesAccess, type AccessPage, type AccessRow, type AccessSelection } from './access';
import { dated, dateLabel, hostOf } from './board';
import type { Scope } from './desktop';
import { exchange } from './dialogue';
import { quoted } from './holds';
import { ListSection, Reads, Rest, Unchanged, type ListProps } from './ListSection';
import { ended, useTraversal } from './traversal';

const plural = (n: number, one: string, many: string) => `${n} ${n > 1 ? many : one}`;

/** No answer is an answer about trust. Each one says what happened, and nothing more. */
const absent = {
  stale: 'La liste a changé ou expiré depuis sa lecture. Aucun accès n’a été remplacé par un autre.',
  busy: 'Une autre vérification est en cours. Réessaie dans un instant.',
  timedOut: 'La vérification a pris trop de temps et s’est arrêtée. Aucun résultat partiel n’est affiché.',
};

const source = ({ project, repository: { ordinal, total } }: AccessRow) =>
  `${project ?? 'Projet non précisé'} · dépôt ${ordinal} sur ${total}`;
/** The only part that tells two rows with the same labels apart. */
const mark = (row: AccessRow) => 'Réf. ' + row.reference.slice(0, 8);

/** What the reading says of trust. What could not be verified is counted apart: it never reads as trusted. */
function Says({ list: { source, counts: { checked, notTrusted, unresolved } }, host }: { list: AccessPage; host: string }) {
  return (
    <>
      {source === 'unresolved' ? (
        <StatusLabel as="p" tone="warning">
          La configuration de Claude Code est illisible sur {host}. Aucun accès n’a été vérifié.
        </StatusLabel>
      ) : notTrusted > 0 ? (
        <p>
          <span className="text-foreground">Claude Code ne fait pas encore confiance à {notTrusted} accès.</span> Un dépôt partagé compte une fois par projet.
        </p>
      ) : checked && unresolved ? (
        <p>{plural(checked, 'accès vérifié, approuvé', 'accès vérifiés, approuvés')} dans Claude Code.</p>
      ) : checked ? (
        <p>Claude Code fait confiance {checked > 1 ? `aux ${checked} accès vérifiés` : 'au seul accès vérifié'}.</p>
      ) : (
        !unresolved && <p>Aucun dépôt à vérifier dans les projets qui utilisent Claude Code.</p>
      )}
      {unresolved > 0 && (
        <StatusLabel as="p" tone="warning">
          {unresolved > 1
            ? `${unresolved} accès n’ont pas pu être vérifiés : ni listés ni considérés comme approuvés.`
            : '1 accès n’a pas pu être vérifié : ni listé ni considéré comme approuvé.'}
        </StatusLabel>
      )}
    </>
  );
}

/** Exact, read-only facts and where the owner can look. Nothing here approves or leads anywhere. */
function Exact({ scope, selection: { row, at }, back, again }: { scope: Scope; selection: AccessSelection; back: () => void; again: () => Promise<void> }) {
  const host = hostOf(scope.target);
  const facts = [
    ['Projet', source(row)],
    ['Référence', mark(row)],
    ['Qui décide', 'Toi'],
    ['Lu à', dateLabel(at, scope.board.at)],
  ];
  return (
    <div role="group" aria-label="Détail exact" className="grid grid-cols-1 gap-3 py-2 *:m-0">
      <h3 tabIndex={-1} data-part="exact" className="font-medium text-foreground">
        Confiance non accordée
      </h3>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1">
        {facts.map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-muted-foreground">{name}</dt>
            <dd className="m-0">{value}</dd>
          </div>
        ))}
      </dl>
      <p>
        Cette fenêtre n’approuve rien.{' '}
        {row.project ? `Pour identifier le dépôt, lance sur ${host} :` : `Retrouve le projet et ses dépôts dans Fleet sur ${host}.`}
      </p>
      {row.project && (() => {
        const config = quoted(`projects/${row.project}.md`);
        return (
          <>
            {config && <Command of="Identifier le dépôt" text={`fleet config show ${config}`} />}
            <p>Les dépôts y figurent dans l’ordre de la configuration. Celui-ci est le n° {row.repository.ordinal}.</p>
          </>
        );
      })()}
      <p className="text-muted-foreground">
        La confiance se règle dans Claude Code, ouvert dans ce dépôt. L’état peut avoir changé depuis ce relevé.
      </p>
      <div className="flex flex-wrap gap-2">
        <Button variant="outline" onClick={() => { back(); return again(); }}>Vérifier à nouveau</Button>
        <Button variant="ghost" onClick={back}>Retour à la liste</Button>
      </div>
    </div>
  );
}

/**
 * The repositories Claude Code does not trust yet. Only a gesture checks them: opening the page,
 * continuing, checking again or choosing a row. Its counts answer another question than the
 * board's summary, so the two are never compared.
 */
export function Access({ scope, connection, offered, asks, led, turn, openQueue }: ListProps & { scope: Scope }) {
  const { board, target } = scope;
  const { epoch } = board.desktop.feed.cursor;
  /** The act that waits for its answer, a row by its reference. */
  const [pressed, press] = useState('first');
  const reading = useTraversal<AccessPage, AccessSelection>(connection, () => void first(), { asks });
  const { list, exact, note, busy, asked, erase, ask, hold, open, extend, show, back } = reading;

  async function first() {
    if (busy || !connection) return;
    press('first');
    const reply = await ask(async () => {
      try {
        return await exchange(scope, 'access', { epoch });
      } finally {
        if (!led) await turn.current;
      }
    });
    if (!reply) return;
    if (reply.state === 'page') return open(reply);
    if (reply.state === 'selected') return erase(ended.unread);
    if (reply.state !== 'stale' && list) return hold(absent[reply.state]);
    erase(absent[reply.state]);
  }

  async function next() {
    if (busy || !list?.next) return;
    press('next');
    const { instance, next: cursor } = list;
    const reply = await ask(() => exchange(scope, 'access', { epoch, instance, cursor }));
    if (!reply) return;
    if (reply.state === 'busy' || reply.state === 'timedOut') return hold(absent[reply.state]);
    if (reply.state === 'stale') return erase(absent.stale);
    if (reply.state !== 'page' || !continuesAccess(list, reply)) return erase(ended.unread);
    extend(list, reply);
  }

  async function activate({ reference }: AccessRow) {
    if (busy || !list) return;
    press(reference);
    const chosen = await ask(() => exchange(scope, 'access', { epoch, instance: list.instance, row: { reference } }));
    if (!chosen) return;
    if (chosen.state === 'busy' || chosen.state === 'timedOut') return hold(absent[chosen.state]);
    if (chosen.state === 'stale') return erase(absent.stale);
    if (chosen.state !== 'selected' || chosen.row.reference !== reference) return erase(ended.unread);
    show(chosen);
  }

  if (!offered) return null;
  const wait = (act: string) => busy && pressed === act && { since: asked, says: 'Fleet vérifie les accès.' };
  const checked = list?.source === 'read' && list.counts.checked;
  return (
    <ListSection
      title="Accès"
      part="access"
      words={{ reads: 'Vérification des accès…', none: 'Aucune vérification possible pour l’instant.', again: 'Vérifier à nouveau', during: 'Vérification…' }}
      reading={reading}
      wait={wait('first')}
      can={!!connection}
      first={first}
      unchanged={pressed === 'first' && note}
      led={led}
      says={list && <Says list={list} host={hostOf(target)} />}
      facts={list && (checked ? `${plural(checked, 'accès vérifié', 'accès vérifiés')} · relevé` : 'Relevé') + ` ${dated('de', list.at, board.at)}`}
      openQueue={openQueue}
      detail={exact && <Exact scope={scope} selection={exact} back={back} again={first} />}
    >
      {list && list.rows.length > 0 && (
        <ul aria-label="Accès sans confiance" aria-busy={busy}>
          {list.rows.map((row) => (
            <li key={row.reference}>
              <Button
                variant="ghost"
                size="row"
                className="scroll-my-4 items-start gap-3 border-0"
                data-item
                data-reference={row.reference}
                aria-disabled={busy}
                onClick={() => activate(row)}
              >
                <StatusMark tone="warning" className="h-lh w-4.5" />
                <span className="grid min-w-0 flex-1">
                  <span className="flex flex-wrap items-baseline gap-x-3">
                    <span className="min-w-0 grow basis-40 font-medium">{source(row)}</span>
                    <span className="fact underline decoration-muted-foreground/60 underline-offset-3">Comment faire</span>
                  </span>
                  <span className="fact">Confiance non accordée · {mark(row)}</span>
                </span>
              </Button>
              <Unchanged note={pressed === row.reference && note} />
              <Reads wait={wait(row.reference)} />
            </li>
          ))}
        </ul>
      )}
      <Unchanged note={pressed === 'next' && note} />
      {list?.next && <Rest shown={`${plural(list.rows.length, 'affiché', 'affichés')} sur ${list.counts.notTrusted}`} busy={busy} wait={wait('next')} next={next} />}
    </ListSection>
  );
}
