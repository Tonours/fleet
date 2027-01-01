import { invoke } from '@tauri-apps/api/core';
import { ReferenceScope } from './WebLink';
import { PollClock } from './pollClock';
import type { Reading } from './desktop';
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import { Command } from '#components/command';
import { Machines } from '#components/machines';
import { Notice } from '#components/notice';
import { StatusLabel } from '#components/status-label';
import { Stopped, type Stop } from '#components/stopped';
import type { Tool } from '#components/tool-menu';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { pendingId, type Draft } from './decisions';
import { spaces } from './desktop';
import { useKeyboard } from './keyboard';
import { Readings } from './Machine';
import { phone, useMedia } from './media';
import { shortName, wholeName } from './names';
import { host, statusOf } from './phone';
import { Split } from './Split';
import { Workspace } from './Workspace';
import {
  dated,
  dateLabel,
  failures,
  guidance,
  healthOf,
  hostOf,
  inSentence,
  isSilent,
  lateLine,
  machines,
  obstacle,
  present,
  sourceFreshness,
  verificationRecourse,
  type Failure,
  type Snapshot,
  type SourceFreshness,
  type Target,
} from './board';
import { useSnapshot } from './useSnapshot';

function Board({ board, error, freshness, target }: {
  board: Snapshot;
  error: Failure | null;
  freshness: SourceFreshness;
  target: Target;
}) {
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
        <h1>{partial || error ? 'Dernier état connu' : 'Aucune décision en attente'}</h1>
      )}

      <dl className="mt-5 flex flex-wrap gap-x-6.5 gap-y-1.5 border-b border-border pb-6 text-sm">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <dt className="text-muted-foreground">Tes PR</dt>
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

      <h2>Lectures</h2>
      <Readings board={board} error={error} freshness={freshness} />
      {error && <p>{guidance(error, target)}</p>}
    </>
  );
}

const ids = Object.keys(machines) as Target[];

export default function App({ forgotten }: {
  /** This phone is paired with no computer any more. `left` is the one whose keys it could not erase. */
  forgotten: (left?: string) => void;
}) {
  const { clock, board, target, setTarget, loading, old, error, retry, feed, context, generation, stop, denyPrivate } =
    useSnapshot();
  const [space, show] = useState<string>();
  /** A workspace that takes the place of another one opens on this page when it is asked for, or was on screen. */
  const onMachine = useRef<false | 'asked' | 'shown'>(false);
  const announce = useCallback((space: string) => {
    onMachine.current = space === spaces.machine && 'shown';
    show(space);
  }, []);
  // The menu belongs to the bar, the tools to the workspace: it hands them over.
  const [offered, offer] = useState<Tool[]>([]);
  const workspaceKey = JSON.stringify([target, board?.desktop?.feed.cursor.epoch, generation]);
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
  const [every, page, ...others] = offered;
  const state = freshness?.label ?? (error ? inSentence(failures[error]) : 'connexion en cours');
  const again = useMemo<Tool>(
    () => ({ label: 'Lire à nouveau', open: refresh, detail: freshness?.detail, now: true }),
    [refresh, freshness],
  );
  const openMachine = useCallback(
    (id: Target) => {
      asked.current = false;
      setRefreshed('');
      onMachine.current = 'asked';
      setTarget(id);
    },
    [setTarget],
  );
  const [leaves, askToLeave] = useState(false);
  const [pairs, askToPair] = useState(false);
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
  const pair = useMemo<Tool[]>(
    () => (host ? [] : [{ label: 'Appairer un téléphone', open: () => askToPair(true) }]),
    [],
  );
  const last = useMemo<Tool[]>(
    () => (host ? [{ label: 'Oublier cet ordinateur', open: () => askToLeave(true) }] : []),
    [],
  );
  /** Two ways to read a machine of the same name are one: the phone of `macbook-work` itself has it once. */
  const lines = ids.filter((id) => id === target || machines[id] !== machines[target]).map((id): Tool =>
    id !== target
      ? { label: machines[id], detail: 'pas lue', open: () => openMachine(id) }
      : (page ?? { label: machines[id], detail: healthOf(board, error), open: () => {}, disabled: true }));
  // The search finds what the menu holds, the other machines too.
  const entries = useMemo<Tool[]>(
    () => [
      ...ids.filter((id) => machines[id] !== machines[target]).map((id) => ({ label: machines[id], detail: spaces.machine, open: () => openMachine(id) })),
      again,
      ...pair,
      ...last,
    ],
    [target, openMachine, again, pair, last],
  );
  const factory = !!board?.desktop && space === spaces.factory;
  const agent = !!board?.desktop && space === spaces.agent;
  const today = !!board?.desktop && (space === spaces.day || space === spaces.machine || space === spaces.settled);
  const beside = useMedia('(min-width: 75rem)');
  const thumb = useMedia(phone);
  const typing = useKeyboard();
  /** Under a finger the bar holds the works alone: the tools stand in the head of the day. */
  const [head, tools] = useState<HTMLElement | null>(null);
  const menu = (
    <Machines
      name={machines[target]}
      state={state}
      late={!!error || freshness?.tone === 'warning'}
      elsewhere={target !== 'local'}
      silent={!!board && isSilent(error)}
      first={every}
      machines={lines}
      tools={[again, ...pair, ...others, ...last]}
    />
  );
  // A list has no field: what stops Fleet is said over it. That the owner cannot write says nothing against a list.
  // The day, the page of the machine and an agent page say it themselves.
  const over = board?.desktop && space && !today && !agent && !(factory && beside) && (error || board.paused) ? stopped : undefined;
  return (
    <PollClock value={clock}>
      <header
        data-typing={typing || undefined}
        className="relative flex min-h-14 shrink-0 border-b border-border bg-surface-subtle phone:has-[nav]:order-last phone:has-[nav]:min-h-0 phone:has-[nav]:border-t phone:has-[nav]:border-b-0 data-typing:not-focus-within:sr-only"
      >
        <div id="bar" className="flex min-w-0 flex-1 items-center gap-1 pr-3.5 phone:has-[nav]:pr-[env(safe-area-inset-right)] phone:has-[nav]:pl-[env(safe-area-inset-left)]">
          <div id="spaces" className="contents" />
          {!board?.desktop && <p className="m-0 mr-auto ml-(--inset) font-medium text-foreground">Fleet</p>}
          {!(thumb && board?.desktop) && menu}
        </div>
        {/* The room of the scroll bars under it. The bar itself cuts nothing: a hint hangs from it. */}
        <span aria-hidden className="scroller invisible" />
        <span aria-live="polite" className="sr-only">
          {refreshed}
        </span>
      </header>
      {thumb && head && createPortal(menu, head)}
      <div role="status" data-part="late">
        {late && <Notice>{late}</Notice>}
        {unforgotten && <Notice>Ce téléphone n’a pas pu oublier {host}. Réessaie.</Notice>}
      </div>
      {!host && pairs && (
        <Dialog
          label="Appairer un téléphone"
          header={<h1 className="m-0 text-base font-semibold">Appairer un téléphone</h1>}
          close={() => askToPair(false)}
          dismissible
        >
          <p className="m-0">
            Lance cette commande dans un terminal sur {hostOf(target)}, puis scanne avec le téléphone le code qu’elle affiche.
          </p>
          <Command text="fleet phone pair" of="Appairer un téléphone" />
          <p className="mt-3 mb-0 text-muted-foreground">
            Le code sert une seule fois, et pendant deux minutes. Le téléphone et le terminal montrent ensuite le même nombre{'\u00a0'}: compare-les avant de confirmer dans le terminal.
          </p>
        </Dialog>
      )}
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
      <Split>
        {/* Its height is the one of its columns: what is pinned in them counts from it, not from the window. */}
        <div id="main-pane" className="relative flex min-h-0 min-w-0 flex-col [container-type:size]">
          <main
            ref={feed}
            tabIndex={0}
            aria-busy={loading}
            aria-label={factory || today ? 'Conversation avec Fleet' : board?.desktop && space ? 'Fleet · ' + space : 'Activité Fleet'}
            className="column scroller min-h-0 min-w-0 flex-1 wrap-anywhere [overflow-anchor:none]"
          >
            {board?.desktop && freshness ? (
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
                  onMachine={onMachine}
                  error={error}
                  freshness={freshness}
                  refresh={refresh}
                  offer={offer}
                  tools={tools}
                  entries={entries}
                  context={context}
                  stop={stop}
                  denyPrivate={denyPrivate}
                  retry={retry}
                />
              </ReferenceScope>
            ) : board && freshness ? (
              <div className="flex min-h-[100cqh] flex-col">
                <div data-part="board" className="max-w-(--measure) py-6">
                  <Board board={board} error={error} freshness={freshness} target={target} />
                </div>
                <footer data-part="foot" className="foot">
                  {stopped && <Stopped {...stopped} />}
                </footer>
              </div>
            ) : (
              <section data-part="empty" className="max-w-(--measure) py-6">
                <h1 className="mt-0">{error ? failures[error] : `Connexion à ${machines[target]}…`}</h1>
                {error ? (
                  <>
                    <p>Machine · {machines[target]}</p>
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
                  <p>Si l’attente dure, choisis une autre machine dans le menu.</p>
                )}
              </section>
            )}
          </main>
        </div>
      </Split>
      <div id="calls" />
    </PollClock>
  );
}
