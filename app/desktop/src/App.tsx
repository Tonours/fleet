import { ReferenceScope } from './WebLink';
import { PollClock, usePoll } from './pollClock';
import type { Reading } from './desktop';
import { RefreshCw } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { NativeSelect } from '#components/ui/native-select';
import { pendingId, type Draft } from './decisions';
import { Workspace } from './Workspace';
import logo from '../src-tauri/icons/icon.png';
import {
  dateLabel,
  failures,
  observed,
  present,
  sourceFreshness,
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
      return 'Fleet n’autorise pas cette lecture. Vérifie les droits du client.';
    case 'incompatible':
      return 'Le daemon doit prendre en charge le protocole 1 et la lecture du tableau.';
    case 'unavailable':
      return 'Fleet répond mais le relevé n’est pas disponible. Nouvelle tentative automatique.';
    case 'tooLarge':
      return 'La réponse dépasse la limite de 16 Mio. Consulte le tableau avec le CLI Fleet.';
    case 'invalid':
      return 'Le relevé reçu est incomplet ou illisible. Vérifie la version du daemon.';
    default:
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

      <dl className="mt-5 flex flex-wrap gap-x-6.5 gap-y-1.5 border-b border-border pb-6 text-[0.8125rem]">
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
            <h3>
              {thread.project} <span className="mx-0.5 font-normal text-muted-foreground">/</span>{' '}
              {thread.slug}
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

const names: Record<Target, string> = { local: 'Ce poste', 'macbook-work': 'macbook-work' };

function ReadingTime({ failed }: { failed: boolean }) {
  const { at } = usePoll();
  return <time dateTime={at}>{`${failed ? 'Dernière lecture' : 'Relevé'} · ${dateLabel(at)}`}</time>;
}

function DiagnosticsDialog({
  board,
  target,
  error,
  freshness,
  hasLocalDraft,
  loading,
  retry,
  close,
}: {
  board: Snapshot;
  target: Target;
  error: Failure | null;
  freshness: SourceFreshness;
  hasLocalDraft: boolean;
  loading: boolean;
  retry: () => void;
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
      header={<h1 className="m-0 text-[0.9375rem]/5 font-semibold">Diagnostic</h1>}
      footer={
        <Button variant="outline" aria-disabled={loading} onClick={retry}>
          Actualiser
        </Button>
      }
      close={close}
      className="w-[min(94vw,32rem)]"
    >
      <div className="space-y-4 text-sm">
        <section>
          <h2 className="m-0 mb-1.5 text-xs font-semibold text-muted-foreground">Connexion Fleet</h2>
          <div className="rounded-xl bg-surface-subtle p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <StatusLabel
                tone={error || board.paused ? 'warning' : 'success'}
                className="text-sm font-medium"
              >
                {connectionText}
              </StatusLabel>
              <span className="text-xs text-muted-foreground">Source · {names[target]}</span>
            </div>
            <p className="mt-1.5 mb-0 text-xs text-muted-foreground">
              {error ? 'Dernière lecture · ' : 'Relevé · '}
              {dateLabel(at)}
            </p>
            {error && <p className="mt-1.5 mb-0 text-xs text-foreground">{guidance(error, target)}</p>}
            {board.paused && !error && (
              <p className="mt-1.5 mb-0 text-xs text-foreground">
                Fleet est en pause. Vérifie la date de chaque source.
              </p>
            )}
            {hasLocalDraft && (
              <p className="mt-1.5 mb-0 text-xs font-medium text-foreground">
                Brouillon local conservé dans cette fenêtre.
              </p>
            )}
          </div>
        </section>

        <section>
          <h2 className="m-0 mb-1.5 text-xs font-semibold text-muted-foreground">Fraîcheur des sources</h2>
          {board.sources.length > 0 ? (
            <ul className="m-0 list-none divide-y divide-border rounded-xl bg-surface-subtle px-3 py-1">
              {board.sources.map((source) => (
                <li key={source.name} className="flex flex-wrap items-baseline justify-between gap-2 py-2">
                  <div className="min-w-0">
                    <span className="font-medium text-foreground">{source.name}</span>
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
          <h2 className="m-0 mb-1.5 text-xs font-semibold text-muted-foreground">Portée du relevé</h2>
          <div className="rounded-xl bg-surface-subtle p-3 text-sm text-foreground">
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
                Dernier relevé conservé localement pendant l’interruption de connexion.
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

export default function App() {
  const { clock, board, target, setTarget, loading, error, retry, feed, context, generation, stop, denyPrivate } =
    useSnapshot();
  const [space, announce] = useState<string>();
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
    retry();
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
  const freshness = useMemo(
    () => board ? sourceFreshness(board, { error, pending }) : null,
    [board, error, pending],
  );
  const canInspectDiagnostics =
    !!board &&
    (!!board.desktop ||
      !!error ||
      board.paused ||
      freshness?.kind === 'stale' ||
      (freshness?.kind === 'partial' && present(board).partial));
  return (
    <PollClock value={clock}>
      <header className="@container flex min-[70rem]:min-h-[3.875rem] flex-wrap items-center gap-x-2 border-b border-border bg-surface-subtle px-[clamp(0.625rem,2.5vw,1.375rem)]">
        <div className="mr-auto flex shrink-0 items-center gap-2 text-sm font-semibold tracking-tight @min-[67rem]:text-[1.0625rem] @min-[67rem]:tracking-[-0.035em]">
          <img src={logo} alt="" width="20" height="20" className="rounded-md @min-[67rem]:size-6" />
          <span className="sr-only @min-[18rem]:not-sr-only">Fleet</span>
        </div>
        <div id="spaces" className="contents" />
        <div className="flex items-center gap-1 py-2">
          <NativeSelect
            className="w-auto max-w-[65vw] @min-[15rem]:max-w-[30vw]"
            aria-label="Source Fleet"
            value={target}
            onChange={(event) => {
              asked.current = false;
              setRefreshed('');
              setTarget(event.currentTarget.value as Target);
            }}
          >
            {(Object.keys(names) as Target[]).map((id) => (
              <option key={id} value={id}>
                {names[id]}
              </option>
            ))}
          </NativeSelect>
          <Button
            variant="ghost"
            size="icon"
            aria-label="Actualiser"
            title="Actualiser"
            aria-disabled={loading}
            onClick={refresh}
          >
            <RefreshCw className="size-4" />
          </Button>
        </div>
      </header>
      {/* It never scrolls. It reserves the gutter of the scroller below so both share their edges. */}
      <div
        data-part="status"
        className="column flex shrink-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 overflow-hidden pt-3 pb-1 text-xs text-muted-foreground tabular-nums [scrollbar-gutter:stable] [scrollbar-width:thin]"
      >
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
          <StatusLabel
            className="flex items-center gap-2"
            role="status"
            tone={error || board?.paused ? 'warning' : undefined}
          >
            {!error && board?.desktop?.dialogue && !board.paused && (
              <span aria-hidden className="size-1.5 rounded-full bg-success" />
            )}
            {error
              ? failures[error]
              : board?.paused
                ? 'Fleet en pause'
                : board
                  ? board.desktop?.dialogue
                    ? 'Connecté'
                    : 'Lecture seule'
                  : 'Connexion…'}
          </StatusLabel>
          {board && error && <span>Nouvel essai automatique</span>}
          <span aria-live="polite" className="sr-only">
            {refreshed}
          </span>
          {board && (error || board.paused) && hasLocalDraft && (
            <span data-part="draft-preserved" className="font-medium text-foreground">
              Brouillon local conservé
            </span>
          )}
          {board && !board.desktop && <span>Aperçu limité</span>}
        </div>
        <div id="fleet-priority" className="flex min-w-0 flex-1 justify-center empty:hidden" />
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          {board && freshness && (
            <span data-part="freshness" className="inline-flex items-center">
              {canInspectDiagnostics ? (
                <button
                  type="button"
                  data-part="diagnostics-trigger"
                  aria-haspopup="dialog"
                  onClick={() => setDiagnosticsOpen(true)}
                  className="inline-flex cursor-pointer items-center gap-1.5 rounded-md px-1.5 py-0.5 text-xs hover:bg-secondary hover:text-foreground focus-visible:-outline-offset-2"
                >
                  <StatusLabel tone={freshness.tone} className="inline-flex items-center">
                    {freshness.label}
                  </StatusLabel>
                  <span aria-hidden className="text-muted-foreground">
                    ·
                  </span>
                  <span className="text-muted-foreground">Diagnostic</span>
                </button>
              ) : (
                <StatusLabel tone={freshness.tone}>{freshness.label}</StatusLabel>
              )}
            </span>
          )}
          {board && <ReadingTime failed={!!error} />}
        </div>
      </div>
      {diagnosticsOpen && board && freshness && (
        <DiagnosticsDialog
          board={board}
          target={target}
          error={error}
          freshness={freshness}
          hasLocalDraft={hasLocalDraft}
          loading={loading}
          retry={retry}
          close={() => setDiagnosticsOpen(false)}
        />
      )}
      <div data-part="split" className="relative flex min-h-0 flex-1">
      {/* The width of main gives its percentage insets, not the width of the row. */}
      <div className="@container flex min-w-0 flex-1 flex-col">
      <main
        ref={feed}
        tabIndex={0}
        aria-label={board?.desktop && space ? 'Fleet · ' + space : 'Activité Fleet'}
        className="column min-h-0 min-w-0 flex-1 [@media(min-height:30rem)]:has-[section:not([hidden])_[data-sticky]:not(:focus-within)]:scroll-pb-[calc(var(--composer,10.75rem)+0.25rem)] has-[section:not([hidden])_[data-part=composer]]:pb-0 overflow-y-auto pt-2.5 pb-11 wrap-anywhere focus-visible:outline-1 focus-visible:-outline-offset-1 [overflow-anchor:none] [scrollbar-gutter:stable] [scrollbar-width:thin]"
      >
        {board?.desktop ? (
          <ReferenceScope board={board as Reading}>
            <Workspace
              drafts={drafts}
              key={workspaceKey}
              board={board as Reading}
              target={target}
              disabled={!!error}
              main={feed}
              announce={announce}
              onDraftStateChange={reportDraft}
              context={context}
              stop={stop}
              denyPrivate={denyPrivate}
              retry={retry}
            />
          </ReferenceScope>
        ) : board ? (
          <Board board={board} disconnected={!!error} target={target} />
        ) : (
          <section data-part="empty" className="mt-12 max-w-[46ch]">
            <h1>{error ? failures[error] : `Connexion à ${names[target]}…`}</h1>
            {error ? (
              <>
                <p>Source · {names[target]}</p>
                <p className="mt-2">{guidance(error, target)}</p>
                <Button variant="default" className="mt-4.5" aria-disabled={loading} onClick={retry}>
                  Réessayer
                </Button>
              </>
            ) : (
              <p>Si l’attente dure, choisis une autre source dans le menu.</p>
            )}
          </section>
        )}
      </main>
      </div>
      <div id="side-pane" className="contents" />
      </div>
    </PollClock>
  );
}
