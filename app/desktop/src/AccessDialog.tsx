import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { continuesAccess, type AccessPage, type AccessRow, type AccessSelection } from './access';
import { dated, dateLabel, hostOf } from './board';
import type { Scope } from './desktop';
import { exchange } from './dialogue';
import { ended, useTraversal } from './traversal';
import { Leaving, WaitingLine } from './waiting-line';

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
/** The day shows as soon as the board's own reading is from another one. */
const whenIn = (scope: Scope) => (at: number) => dateLabel(at, scope.board.at);

/** What a reading without any row to open says, host by host. */
function outcome({ source, counts: { checked, notTrusted, unresolved } }: AccessPage, host: string) {
  if (source === 'unresolved')
    return `La configuration de Claude Code est illisible sur ${host}. Aucun accès n’a été vérifié.`;
  if (notTrusted) return undefined;
  if (!checked) return unresolved ? undefined : 'Aucun dépôt à vérifier dans les projets qui utilisent Claude Code.';
  if (unresolved) return `${plural(checked, 'accès vérifié, approuvé', 'accès vérifiés, approuvés')} dans Claude Code.`;
  return `Claude Code fait confiance ${checked > 1 ? `aux ${checked} accès vérifiés` : 'au seul accès vérifié'}.`;
}

function Entry({ row, read, busy, open }: { row: AccessRow; read: string; busy: boolean; open: () => unknown }) {
  return (
    <li className="border-t border-border first:border-t-0">
      <Button variant="ghost" size="row" className="scroll-my-1 py-3 focus:bg-accent" data-reference={row.reference} aria-disabled={busy} onClick={open}>
        <span className="grid min-w-0 flex-1 gap-1">
          <span className="flex flex-wrap items-baseline justify-between gap-x-3">
            <span className="text-base/6 font-medium">{source(row)}</span>
            <span className="text-xs/5 text-muted-foreground tabular-nums">
              Lu {read} · {mark(row)}
            </span>
          </span>
          <span className="flex flex-wrap items-baseline justify-between gap-x-3">
            <StatusLabel tone="warning" className="text-sm/5">
              Confiance non accordée
            </StatusLabel>
            <span className="text-sm/5 text-muted-foreground">Voir le détail · lecture seule</span>
          </span>
        </span>
      </Button>
    </li>
  );
}

/** Exact, read-only facts and where the owner can look. Nothing here approves or leads anywhere. */
function Exact({ scope, selection: { row, at } }: { scope: Scope; selection: AccessSelection }) {
  const host = hostOf(scope.target);
  const facts = [
    ['Projet', source(row)],
    ['Référence', mark(row)],
    ['Qui décide', 'Toi'],
    ['Lu à', whenIn(scope)(at)],
  ];
  return (
    <section aria-label="Détail exact" className="grid gap-4">
      <h2 tabIndex={-1} data-part="exact" className="m-0 text-base/6 font-semibold">
        Confiance non accordée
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
          Cette fenêtre n’approuve rien.{' '}
          {row.project
            ? `Pour identifier le dépôt, lance sur ${host} :`
            : `Retrouve le projet et ses dépôts dans Fleet sur ${host}.`}
        </p>
        {row.project && (
          <>
            <code className="rounded-md bg-secondary px-3 py-2 text-sm select-all">
              {`fleet config show projects/${row.project}.md`}
            </code>
            <p className="m-0">
              Les dépôts y figurent dans l’ordre de la configuration. Celui-ci est le n° {row.repository.ordinal}.
            </p>
          </>
        )}
        <p className="m-0 text-muted-foreground">
          La confiance se règle dans Claude Code, ouvert dans ce dépôt. L’état peut avoir changé depuis ce relevé.
        </p>
      </div>
    </section>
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
 * The repositories Claude Code does not trust yet. Only a gesture checks them: opening,
 * continuing, reloading or choosing a row. Its counts answer another question than the
 * board's summary, so the two are never compared.
 */
export function Access({ scope, connection, openQueue, close }: Props) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const { list, exact, end, note, busy, asked, body, erase, ask, hold, open, extend, show, back } =
    useTraversal<AccessPage, AccessSelection>(connection, () => void first());

  async function first() {
    if (busy || !connection) return;
    erase();
    const reply = await ask(() => exchange(scope, 'access', { epoch }));
    if (!reply) return;
    if (reply.state === 'page') return open(reply);
    erase(reply.state === 'selected' ? ended.unread : absent[reply.state]);
  }

  async function next() {
    if (busy || !list?.next) return;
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
    const chosen = await ask(() => exchange(scope, 'access', { epoch, instance: list.instance, row: { reference } }));
    if (!chosen) return;
    if (chosen.state === 'busy' || chosen.state === 'timedOut') return hold(absent[chosen.state]);
    if (chosen.state === 'stale') return erase(absent.stale);
    if (chosen.state !== 'selected' || chosen.row.reference !== reference) return erase(ended.unread);
    show(chosen);
  }

  const host = hostOf(scope.target);
  const shown = list?.rows.length ?? 0;
  const says = list && outcome(list, host);
  const unresolved = list?.counts.unresolved ?? 0;
  const read = list ? dated('de', list.at, scope.board.at) : '';
  const reads = { since: asked, says: 'Fleet vérifie les accès.' };

  return (
    <Dialog
      label="Accès par dépôt"
      close={close}
      body={body}
      className="w-[min(94vw,50rem)]"
      header={
        <>
          <h2 className="m-0 text-base font-semibold text-foreground">Accès par dépôt</h2>
          {list && (
            <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">
              <span>
                {list.source === 'read' &&
                  `${plural(list.counts.checked, 'accès vérifié', 'accès vérifiés')} · ${list.counts.notTrusted} sans confiance · `}
                {plural(unresolved, 'non vérifié', 'non vérifiés')}
              </span>
              <br />
              <span>Relevé {read} · Claude Code sur {host}</span>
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
            <div role="status" className="w-full text-sm/5 empty:hidden">
              {note && (
                <StatusLabel as="p" tone="warning" className="m-0">
                  {note}
                </StatusLabel>
              )}
            </div>
            {shown > 0 && list && (
              <p className="m-0 mr-auto text-sm/5">
                {list.omitted > 0
                  ? `${shown} accès ${shown > 1 ? 'affichés' : 'affiché'} sur ${shown + list.omitted}`
                  : `${shown} accès ${shown > 1 ? 'affichés' : 'affiché'} · fin de la liste`}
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
              during="Vérification…"
              onClick={first}
            >
              Vérifier à nouveau
            </Button>
            {list?.next && (
              <Button variant="outline" aria-disabled={busy} during="Lecture…" onClick={next}>
                Afficher la suite
              </Button>
            )}
            <WaitingLine wait={list && busy ? reads : undefined} className="-order-1 my-0 basis-full" />
          </>
        )
      }
    >
      <div role="status" className="text-sm/5 empty:hidden">
        {busy && !list && <Leaving wait={reads}>Vérification des accès…</Leaving>}
        {end && (
          <StatusLabel as="p" tone="warning" className="m-0">
            {end}
          </StatusLabel>
        )}
      </div>
      {exact && <Exact scope={scope} selection={exact} />}
      {list && (
        <div hidden={!!exact} className="grid gap-4">
          {(says || unresolved > 0) && (
            <div className="grid gap-1 text-sm/5">
              {says && <p className="m-0">{says}</p>}
              {unresolved > 0 && (
                <StatusLabel as="p" tone="warning" className="m-0">
                  {unresolved > 1
                    ? `${unresolved} accès n’ont pas pu être vérifiés : ni listés ni considérés comme approuvés.`
                    : '1 accès n’a pas pu être vérifié : ni listé ni considéré comme approuvé.'}
                </StatusLabel>
              )}
            </div>
          )}
          {shown > 0 && (
            <ul aria-label="Accès sans confiance" aria-busy={busy} className="m-0 list-none p-0">
              {list.rows.map((row) => (
                <Entry key={row.reference} row={row} read={read} busy={busy} open={() => activate(row)} />
              ))}
            </ul>
          )}
          <p className="m-0 text-xs/5 text-muted-foreground">
            Un dépôt partagé compte une fois par projet. Les agents bloqués n’en font pas partie.
          </p>
        </div>
      )}
    </Dialog>
  );
}
