import { invoke } from '@tauri-apps/api/core';
import { ReferenceScope } from './WebLink';
import { PollClock, usePoll } from './pollClock';
import type { Reading } from './desktop';
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import { Notice } from '#components/notice';
import { SourceMenu } from '#components/source-menu';
import { StatusLabel } from '#components/status-label';
import { Stopped, type Stop } from '#components/stopped';
import type { Tool } from '#components/tool-menu';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { pendingId, type Draft } from './decisions';
import { spaces } from './desktop';
import { useKeyboard } from './keyboard';
import { phone, useMedia } from './media';
import { shortName, wholeName } from './names';
import { host, statusOf } from './phone';
import { Split } from './Split';
import { Workspace } from './Workspace';
import {
  dated,
  dateLabel,
  failures,
  inSentence,
  lateLine,
  observed,
  obstacle,
  present,
  sourceFreshness,
  sourceName,
  verificationRecourse,
  type Failure,
  type Snapshot,
  type SourceFreshness,
  type Target,
} from './board';
import { useSnapshot } from './useSnapshot';

function guidance(error: Failure, target: Target) {
  switch (error) {
    case 'refused':
      return host
        ? `${host} n’accepte plus ce téléphone. S’il y a été révoqué, choisis « Oublier cet ordinateur » dans le menu, puis appaire-le à nouveau.`
        : 'Fleet n’autorise pas cette lecture. Vérifie les droits du client.';
    case 'invalidated':
      return 'Les empreintes de ce téléphone ont changé. Oublie cet ordinateur, puis appaire-le à nouveau.';
    case 'locked':
      return 'Déverrouille-le. Nouvelle tentative automatique.';
    case 'incompatible':
      return 'Le daemon doit prendre en charge le protocole 1 et la lecture du tableau.';
    case 'unavailable':
      return 'Fleet répond mais le relevé n’est pas disponible. Nouvelle tentative automatique.';
    case 'tooLarge':
      return 'La réponse dépasse la limite de 16 Mio. Consulte le tableau avec le CLI Fleet.';
    case 'invalid':
      return 'Le relevé reçu est incomplet ou illisible. Vérifie la version du daemon.';
    default:
      if (host)
        return `${host} doit être allumé${target === 'local' ? '' : ` et joindre ${target}`}, et Tailscale actif sur ce téléphone.`;
      return target === 'local'
        ? 'Vérifie que le daemon Fleet est lancé sur ce poste ou choisis le Mac dans le menu.'
        : 'Vérifie la connexion SSH à macbook-work et le daemon sur le Mac.';
  }
}

function Board({ board, disconnected, target }: { board: Snapshot; disconnected: boolean; target: Target }) {
  const { priority, attention, questions, verifications, omitted, partial, threads } = present(board);
  const reviews = board.prs?.requests?.length;
  return (
    <>
      {priority ? (
        <section>
          <StatusLabel as="p" tone={questions.length > 0 ? 'attention' : 'warning'}>
            À examiner · {priority.label}
          </StatusLabel>
          <h1>{priority.text}</h1>
          {attention > 1 && (
            <p>
              {attention - 1} autre{attention > 2 ? 's' : ''} en attente
            </p>
          )}
          {questions.length === 0 && (verifications.length > 0 || omitted.total > 0) && (
            <>
              {omitted.total > 0 && <p>Hors de ce relevé · {omitted.breakdown.join(' · ')}.</p>}
              <p>{verificationRecourse(target)}</p>
            </>
          )}
        </section>
      ) : (
        <h1>{partial || disconnected ? 'Dernier état connu' : 'Aucune décision en attente'}</h1>
      )}

      <dl className="mt-5 flex flex-wrap gap-x-6.5 gap-y-1.5 border-b border-border pb-6 text-sm">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <dt className="text-muted-foreground">Mes PR</dt>
          <dd className="font-semibold">{board.prs?.total ?? 'Indisponible'}</dd>
        </div>
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <dt className="text-muted-foreground">Reviews demandées</dt>
          <dd className="font-semibold">
            {reviews === undefined ? (
              'Indisponible'
            ) : reviews >= 50 ? (
              <>
                {`${reviews}+ `}
                <span className="font-normal text-muted-foreground">
                  · liste limitée aux 50 plus anciennes
                </span>
              </>
            ) : (
              <>
                {`${reviews} `}
                <span className="font-normal text-muted-foreground">parmi les 50 plus anciennes</span>
              </>
            )}
          </dd>
        </div>
      </dl>
      {board.prs && board.prs.read < board.prs.total && (
        <p>{`${board.prs.read} PR lues sur ${board.prs.total}.`}</p>
      )}

      <h2>Dernières nouvelles</h2>
      {threads.map((thread) => (
        <article key={thread.id} className="mb-6.5">
          <div className="mb-1 flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
            <h3 title={wholeName(thread.slug, board)}>
              {thread.project} <span className="mx-0.5 font-normal text-muted-foreground">/</span>{' '}
              {shortName(thread.slug, board)}
            </h3>
            <time dateTime={thread.date}>{dateLabel(thread.date, board.at)}</time>
          </div>
          <p>{thread.note ? `${thread.state} · ${thread.note}` : thread.state}</p>
        </article>
      ))}
      {!threads.length && <p>Aucune activité dans ce relevé.</p>}
      {board.threads.more > 0 && <p>{`${board.threads.more} autres sujets hors du relevé.`}</p>}
    </>
  );
}

const names: Record<Target, string> = {
  get local() {
    return host ?? 'Ce poste';
  },
  'macbook-work': 'macbook-work',
};


function DiagnosticsDialog({
  board,
  target,
  error,
  freshness,
  hasLocalDraft,
  retry,
  close,
}: {
  board: Snapshot;
  target: Target;
  error: Failure | null;
  freshness: SourceFreshness;
  hasLocalDraft: boolean;
  retry: () => unknown;
  close: () => void;
}) {
  const { at } = usePoll();
  const historical = !!error || board.paused;
  const connectionText = error
    ? failures[error]
    : board.paused
      ? 'Fleet en pause'
      : board.desktop?.dialogue
        ? 'Connecté'
        : 'Lecture seule';

  return (
    <Dialog
      label="Diagnostic"
      header={<h1 className="m-0 text-base font-semibold">Diagnostic</h1>}
      footer={
        <Button variant="outline" during="Lecture…" onClick={retry}>
          Actualiser
        </Button>
      }
      close={close}
      className="w-[min(94vw,32rem)]"
    >
      <div className="space-y-4 text-sm">
        <section>
          <h2 className="m-0 mb-2 text-xs font-semibold text-muted-foreground">Connexion Fleet</h2>
          <div className="rounded-xl border p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <StatusLabel
                tone={error || board.paused ? 'warning' : 'success'}
                className="text-sm font-medium"
              >
                {connectionText}
              </StatusLabel>
              <span className="text-xs text-muted-foreground">Source · {names[target]}</span>
            </div>
            <p className="mt-2 mb-0 text-xs text-muted-foreground">
              {error ? 'Dernière lecture · ' : 'Relevé · '}
              {dateLabel(at)}
            </p>
            {error && <p className="mt-2 mb-0 text-xs text-foreground">{guidance(error, target)}</p>}
            {board.paused && !error && (
              <p className="mt-2 mb-0 text-xs text-foreground">
                Fleet est en pause. Vérifie la date de chaque source.
              </p>
            )}
            {hasLocalDraft && (
              <p className="mt-2 mb-0 text-xs font-medium text-foreground">
                Brouillon local conservé dans cette fenêtre.
              </p>
            )}
          </div>
        </section>

        <section>
          <h2 className="m-0 mb-2 text-xs font-semibold text-muted-foreground">Fraîcheur des sources</h2>
          {board.sources.length > 0 ? (
            <ul className="m-0 list-none divide-y divide-border rounded-xl border px-3 py-1">
              {board.sources.map((source) => (
                <li key={source.name} className="flex flex-wrap items-baseline justify-between gap-2 py-2">
                  <div className="min-w-0">
                    <span className="font-medium text-foreground">{sourceName(source)}</span>
                    <span className="ml-2 text-xs text-muted-foreground">
                      {source.readAt && observed(source)
                        ? `Dernier succès · ${dateLabel(source.readAt, board.at)}`
                        : 'Aucune lecture datée'}
                    </span>
                  </div>
                  <StatusLabel
                    tone={source.stale || !observed(source) ? 'warning' : historical ? 'muted' : 'success'}
                    className="text-sm font-medium"
                  >
                    {source.stale ? 'À actualiser' : !observed(source) ? 'Lecture non confirmée' : historical ? 'Dernier état connu' : 'À jour'}
                  </StatusLabel>
                </li>
              ))}
            </ul>
          ) : (
            <p className="m-0 text-xs text-muted-foreground">Aucune source déclarée dans ce relevé.</p>
          )}
        </section>

        <section>
          <h2 className="m-0 mb-2 text-xs font-semibold text-muted-foreground">Portée du relevé</h2>
          <div className="rounded-xl border p-3 text-sm text-foreground">
            {freshness.confirmedIdle ? (
              <p className="m-0 text-foreground">
                Repos confirmé · toutes les sources sont à jour et aucune décision ni vérification n’est en attente.
              </p>
            ) : freshness.partialReasons.length > 0 ? (
              <ul className="m-0 list-disc space-y-1 pl-4">
                {freshness.partialReasons.map((reason) => (
                  <li key={reason}>{reason}</li>
                ))}
              </ul>
            ) : error ? (
              <p className="m-0 text-foreground">
                Dernier relevé, gardé ici en attendant le suivant.
              </p>
            ) : board.paused ? (
              <p className="m-0 text-foreground">État relevé pendant la pause.</p>
            ) : (
              <p className="m-0 text-foreground">Relevé complet.</p>
            )}
          </div>
        </section>
      </div>
    </Dialog>
  );
}

export default function App({ forgotten }: {
  /** This phone is paired with no computer any more. `left` is the one whose keys it could not erase. */
  forgotten: (left?: string) => void;
}) {
  const { clock, board, target, setTarget, loading, old, error, retry, feed, context, generation, stop, denyPrivate } =
    useSnapshot();
  const [space, announce] = useState<string>();
  // The menu belongs to the bar, the tools to the workspace: it hands them over.
  const [offered, offer] = useState<Tool[]>([]);
  const workspaceKey = JSON.stringify([target, board?.desktop?.feed.cursor.epoch, generation]);
  const [draftOwner, setDraftOwner] = useState<string>();
  const hasLocalDraft = draftOwner === workspaceKey;
  const reportDraft = useCallback((present: boolean) => {
    setDraftOwner(present ? workspaceKey : undefined);
  }, [workspaceKey]);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);
  // Only a refresh someone asked for is said. The regular reads stay silent.
  const asked = useRef(false);
  const [refreshed, setRefreshed] = useState('');
  const refresh = useCallback(() => {
    asked.current = true;
    setRefreshed('');
    return retry();
  }, [retry]);
  useEffect(() => {
    if (loading) return;
    setRefreshed(!asked.current ? '' : !error ? 'Relevé actualisé' : board ? 'Nouvel essai automatique' : '');
    asked.current = false;
  }, [loading, error]);
  // Rebuilding the feed for a cursor reset must not throw away quota drafts.
  const drafts = useMemo(() => new Map<string, Draft>(), [target, board?.desktop?.feed.cursor.epoch]);
  useEffect(() => {
    setDiagnosticsOpen(false);
  }, [target, board?.desktop?.feed.cursor.epoch]);
  // The snapshot can drop an answered question before its receipt has been checked.
  const pending = !!board?.desktop?.decisions && !!pendingId({ target, board: board as Reading });
  // The last reading that worked. A clock-only one does not draw the board again.
  const { at } = clock.read();
  // The hour of a reading takes its date once the day has passed; a clock-only poll redraws only when the day changes.
  const day = useSyncExternalStore(clock.subscribe, () => new Date().toDateString());
  const freshness = useMemo(
    () => (board ? sourceFreshness(board, { error, at, pending }) : null),
    [board, error, at, pending, day],
  );
  const cause = board ? obstacle(board, target, error, at) : '';
  const paused = !!board?.paused;
  const stopped = useMemo<Stop | undefined>(() => {
    if (!cause) return;
    if (error) return { cause, retry: refresh, run: error === 'tooLarge' ? { to: 'Pour lire la suite', command: 'fleet topo' } : undefined };
    return { cause, run: paused ? { to: 'Pour reprendre', command: 'fleet resume' } : undefined };
  }, [cause, error, paused, refresh]);
  const late = !board
    ? ''
    : old
      ? `Relevé ${dated('de', at, new Date().toISOString())}. Nouvelle lecture en cours…`
      : lateLine(board);
  const [every, ...others] = offered;
  const state = freshness?.label ?? (error ? inSentence(failures[error]) : 'connexion en cours');
  const own = useMemo<Tool[]>(
    () => [
      { label: 'Actualiser', open: refresh, detail: freshness?.detail, now: true },
      { label: 'Diagnostic', open: () => setDiagnosticsOpen(true), disabled: !freshness },
    ],
    [refresh, freshness],
  );
  const choose = useCallback(
    (id: Target) => {
      asked.current = false;
      setRefreshed('');
      setTarget(id);
    },
    [setTarget],
  );
  const [leaves, askToLeave] = useState(false);
  const [unforgotten, setUnforgotten] = useState(false);
  async function forget() {
    setUnforgotten(false);
    try {
      await invoke('phone_forget');
      forgotten();
    } catch {
      /** It drops the computer first, then its keys. Without the first one it reads nothing any more. */
      const now = await invoke('phone_status').then(statusOf).catch(() => null);
      if (now?.paired === false) forgotten(host);
      else setUnforgotten(true);
    }
  }
  const last = useMemo<Tool[]>(
    () => (host ? [{ label: 'Oublier cet ordinateur', open: () => askToLeave(true) }] : []),
    [],
  );
  // The search finds what the menu holds, the other sources too.
  const entries = useMemo<Tool[]>(
    () => [
      ...own,
      ...last,
      ...(Object.keys(names) as Target[])
        .filter((id) => id !== target)
        .map((id) => ({ label: names[id], detail: 'Source Fleet', open: () => choose(id) })),
    ],
    [own, last, target, choose],
  );
  // Fleet has up to three columns. The desks of the other spaces have their own.
  const columns = !!board?.desktop && space === spaces.chief;
  const factory = !!board?.desktop && space === spaces.factory;
  const today = !!board?.desktop && space === spaces.day;
  const beside = useMedia('(min-width: 75rem)');
  const thumb = useMedia(phone);
  const typing = useKeyboard();
  /** Under a finger the bar holds the works alone: the tools stand in the head of the day. */
  const [head, tools] = useState<HTMLElement | null>(null);
  const source = (
    <SourceMenu
      names={names}
      target={target}
      choose={choose}
      state={state}
      late={!!error || freshness?.tone === 'warning'}
      elsewhere={target !== 'local'}
      first={every}
      tools={[...own, ...others, ...last]}
    />
  );
  // A list has no field: what stops Fleet is said over it. That the owner cannot write says nothing against a list.
  // The day says it itself, over its title.
  const over = board?.desktop && space && !columns && !today && !(factory && beside) && (error || board.paused) ? stopped : undefined;
  return (
    <PollClock value={clock}>
      <header
        data-typing={typing || undefined}
        className="relative flex min-h-14 shrink-0 border-b border-border bg-surface-subtle phone:has-[nav]:order-last phone:has-[nav]:min-h-0 phone:has-[nav]:border-t phone:has-[nav]:border-b-0 data-typing:not-focus-within:sr-only"
      >
        <div id="bar" className="flex min-w-0 flex-1 items-center gap-1 pr-3.5 phone:has-[nav]:pr-[env(safe-area-inset-right)] phone:has-[nav]:pl-[env(safe-area-inset-left)]">
          <div id="spaces" className="contents" />
          {!board?.desktop && <p className="m-0 mr-auto ml-(--inset) font-medium text-foreground">Fleet</p>}
          {!(thumb && board?.desktop) && source}
        </div>
        {/* The room of the scroll bars under it. The bar itself cuts nothing: a hint hangs from it. */}
        <span aria-hidden className="scroller invisible" />
        <span aria-live="polite" className="sr-only">
          {refreshed}
        </span>
      </header>
      {thumb && head && createPortal(source, head)}
      <div role="status" data-part="late">
        {late && <Notice>{late}</Notice>}
        {unforgotten && <Notice>Ce téléphone n’a pas pu oublier {host}. Réessaie.</Notice>}
      </div>
      {host && (
        <AlertDialog
          open={leaves}
          toggled={askToLeave}
          title={`Oublier ${host} ?`}
          action="Oublier"
          confirm={() => void forget()}
        >
          <p className="m-0">Ce téléphone ne lira plus Fleet. Pour l’appairer à nouveau, il faudra un nouveau code.</p>
          <p className="mt-3 mb-0">
            {host} garde sa clé tant que tu ne la retires pas. Lances-y <code className="text-foreground">fleet phone list</code>, puis{' '}
            <code className="text-foreground">fleet phone revoke</code> avec l’identifiant de ce téléphone.
          </p>
        </AlertDialog>
      )}
      {over && (
        <div className="notice border-b border-border px-(--inset) py-2.5">
          <Stopped {...over} />
        </div>
      )}
      <div role="status" id="notices" />
      {diagnosticsOpen && board && freshness && (
        <DiagnosticsDialog
          board={board}
          target={target}
          error={error}
          freshness={freshness}
          hasLocalDraft={hasLocalDraft}
          retry={retry}
          close={() => setDiagnosticsOpen(false)}
        />
      )}
      <Split columns={columns}>
        {/* Its height is the one of its columns: what is pinned in them counts from it, not from the window. */}
        <div id="main-pane" className="relative flex min-h-0 min-w-0 flex-col [container-type:size]">
          <main
            ref={feed}
            tabIndex={0}
            aria-busy={loading}
            aria-label={factory || today ? 'Conversation avec Fleet' : board?.desktop && space ? 'Fleet · ' + space : 'Activité Fleet'}
            className="column scroller min-h-0 min-w-0 flex-1 wrap-anywhere [overflow-anchor:none]"
          >
            {board?.desktop ? (
              <ReferenceScope board={board as Reading}>
                <Workspace
                  drafts={drafts}
                  key={workspaceKey}
                  board={board as Reading}
                  target={target}
                  disabled={!!error}
                  lost={error && failures[error]}
                  day={day}
                  stopped={stopped}
                  main={feed}
                  announce={announce}
                  offer={offer}
                  tools={tools}
                  entries={entries}
                  onDraftStateChange={reportDraft}
                  context={context}
                  stop={stop}
                  denyPrivate={denyPrivate}
                  retry={retry}
                />
              </ReferenceScope>
            ) : board ? (
              <div className="flex min-h-[100cqh] flex-col">
                <div data-part="board" className="max-w-(--measure) py-6">
                  <Board board={board} disconnected={!!error} target={target} />
                </div>
                <footer data-part="foot" className="foot">
                  {stopped && <Stopped {...stopped} />}
                </footer>
              </div>
            ) : (
              <section data-part="empty" className="max-w-(--measure) py-6">
                <h1 className="mt-0">{error ? failures[error] : `Connexion à ${names[target]}…`}</h1>
                {error ? (
                  <>
                    <p>Source · {names[target]}</p>
                    <p className="mt-2">{guidance(error, target)}</p>
                    {error === 'invalidated' ? (
                      <Button variant="default" className="mt-4" onClick={() => askToLeave(true)}>
                        Oublier cet ordinateur
                      </Button>
                    ) : (
                      <Button variant="default" className="mt-4" during="Nouvel essai…" onClick={retry}>
                        Réessayer
                      </Button>
                    )}
                  </>
                ) : (
                  <p>Si l’attente dure, choisis une autre source dans le menu.</p>
                )}
              </section>
            )}
          </main>
        </div>
      </Split>
    </PollClock>
  );
}
