import { AgentOverview } from './AgentOverview';
import { ReferenceScope } from './WebLink';
import { PollClock, usePoll } from './pollClock';
import type { Reading } from './desktop';
import { RefreshCw } from 'lucide-react';
import { useMemo, useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { NativeSelect } from '#components/ui/native-select';
import type { Draft } from './decisions';
import { Workspace } from './Workspace';
import logo from '../src-tauri/icons/icon.png';
import { dateLabel, failures, present, verificationRecourse, type Failure, type Snapshot, type Target } from './board';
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
  const { priority, attention, questions, verifications, omitted, staleSources, partial, threads } = present(board);
  const stale = staleSources.map((s) => s.name);
  const reviews = board.prs?.requests?.length;
  return (
    <>
      {stale.length > 0 && (
        <StatusLabel as="p" tone="warning" className="mb-5">
          {`Données à actualiser · ${stale.join(', ')}`}
        </StatusLabel>
      )}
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

export default function App() {
  const { clock, board, target, setTarget, loading, error, retry, feed, context, generation, stop, denyPrivate } =
    useSnapshot();
  const [space, announce] = useState<string>();
  // Rebuilding the feed for a cursor reset must not throw away quota drafts.
  const drafts = useMemo(() => new Map<string, Draft>(), [target, board?.desktop?.feed.cursor.epoch]);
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
            onChange={(event) => setTarget(event.currentTarget.value as Target)}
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
            onClick={retry}
          >
            <RefreshCw className="size-4" />
          </Button>
        </div>
      </header>
      {/* It never scrolls. It reserves the gutter of the scroller below so both share their edges. */}
      <div
        data-part="status"
        className="column flex shrink-0 flex-wrap items-center justify-between gap-1 overflow-hidden pt-3 pb-1 text-xs text-muted-foreground tabular-nums [scrollbar-gutter:stable] [scrollbar-width:thin]"
      >
        <StatusLabel className="flex items-center gap-2" role="status" tone={error || board?.paused ? 'warning' : undefined}>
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
        {board && !board.desktop && <span>Aperçu limité</span>}
        {board && (
          <ReadingTime failed={!!error} />
        )}
      </div>
      <main
        ref={feed}
        tabIndex={0}
        aria-label={board?.desktop && space ? 'Fleet · ' + space : 'Activité Fleet'}
        className="column min-h-0 flex-1 has-[[data-part=composer]]:scroll-pb-44 has-[[data-part=composer]]:pb-0 overflow-y-auto pt-2.5 pb-11 wrap-anywhere focus-visible:outline-1 focus-visible:-outline-offset-1 [overflow-anchor:none] [scrollbar-gutter:stable] [scrollbar-width:thin]"
      >
        {board?.desktop ? (
          <ReferenceScope board={board as Reading}>
            {space === 'Fleet' && <AgentOverview board={board as Reading} offline={!!error} />}
            <Workspace
              drafts={drafts}
              key={target + board.desktop.feed.cursor.epoch + generation}
              board={board as Reading}
              target={target}
              disabled={!!error}
              main={feed}
              announce={announce}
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
    </PollClock>
  );
}
