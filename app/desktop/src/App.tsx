import { RefreshCw } from 'lucide-react';
import { useMemo } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { NativeSelect } from '#components/ui/native-select';
import type { Draft } from './decisions';
import { Workspace } from './Workspace';
import logo from '../src-tauri/icons/icon.png';
import { dateLabel, failures, present, type Failure, type Snapshot, type Target } from './board';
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

function Board({ board, disconnected }: { board: Snapshot; disconnected: boolean }) {
  const { priority, attention, threads } = present(board);
  const stale = board.sources.filter((source) => source.stale).map((s) => s.name);
  const reviews = board.prs?.requests?.length;
  return (
    <>
      {stale.length > 0 && (
        <StatusLabel as="p" tone="warning" className="mb-5">
          {`Données à actualiser · ${stale.join(', ')}`}
        </StatusLabel>
      )}
      {priority ? (
        <section className="priority">
          <StatusLabel as="p" tone="attention">
            À examiner · {priority.label}
          </StatusLabel>
          <h1>{priority.text}</h1>
          {attention > 1 && (
            <p>
              {attention - 1} autre{attention > 2 ? 's' : ''} en attente
            </p>
          )}
        </section>
      ) : (
        <h1>{stale.length || disconnected ? 'Dernier état connu' : 'Aucune décision en attente'}</h1>
      )}

      <dl>
        <div>
          <dt>Mes PR</dt>
          <dd>{board.prs?.total ?? 'Indisponible'}</dd>
        </div>
        <div>
          <dt>Reviews demandées</dt>
          <dd>
            {reviews === undefined ? (
              'Indisponible'
            ) : reviews >= 50 ? (
              <>
                {`${reviews}+ `}
                <span>· liste limitée aux 50 plus anciennes</span>
              </>
            ) : (
              <>
                {`${reviews} `}
                <span>parmi les 50 plus anciennes</span>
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
        <article key={thread.id}>
          <div className="subject">
            <h3>
              {thread.project} <span>/</span> {thread.slug}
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

export default function App() {
  const { board, target, setTarget, loading, error, retry, feed, context, generation, stop, denyPrivate } =
    useSnapshot();
  // Rebuilding the feed for a cursor reset must not throw away quota drafts.
  const drafts = useMemo(() => new Map<string, Draft>(), [target, board?.desktop?.feed.cursor.epoch]);
  return (
    <>
      <header>
        <div className="brand">
          <img src={logo} alt="" width="22" height="22" /> Fleet
        </div>
        <div id="spaces" />
        <div className="connection">
          <NativeSelect
            className="w-auto"
            aria-label="Source Fleet"
            value={target}
            onChange={(event) => setTarget(event.currentTarget.value as Target)}
          >
            <option value="local">Ce poste</option>
            <option value="macbook-work">macbook-work</option>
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
      <div className="status" data-part="status">
        <StatusLabel role="status" tone={error || board?.paused ? 'warning' : undefined}>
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
        {board && !board.desktop && <span>Aperçu limité</span>}
        {board && (
          <time
            dateTime={board.at}
          >{`${error ? 'Dernière lecture' : 'Relevé du'} ${dateLabel(board.at)}`}</time>
        )}
      </div>
      <main ref={feed} tabIndex={0} aria-label="Activité Fleet">
        {board?.desktop ? (
          <Workspace
            drafts={drafts}
            key={target + board.desktop.feed.cursor.epoch + generation}
            board={{ ...board, desktop: board.desktop }}
            target={target}
            disabled={!!error}
            main={feed}
            context={context}
            stop={stop}
            denyPrivate={denyPrivate}
            retry={retry}
          />
        ) : board ? (
          <Board board={board} disconnected={!!error} />
        ) : (
          error && (
            <section data-part="empty" className="empty">
              <h1>{target === 'local' ? 'Ce poste' : 'macbook-work'}</h1>
              <p>{guidance(error, target)}</p>
              <Button variant="default" className="mt-4.5" aria-disabled={loading} onClick={retry}>
                Réessayer
              </Button>
            </section>
          )
        )}
      </main>
    </>
  );
}
