import { Fragment, useId, useMemo, useRef, useState, type MouseEvent, type ReactNode, type Ref, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { StatusLabel, StatusMark } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, useFalls, type Wait } from '#components/ui/button';
import { dated, dateLabel } from './board';
import { useHand } from './Day';
import { AskedBy, authors as decidedAuthors } from './Decided';
import type { Reading, Scope } from './desktop';
import { composing, type Change, type Decided, type DecidedItem, type Watch } from './dialogue';
import { Followup } from './Followup';
import { whoIs } from './names';
import { usePoll } from './pollClock';
import type { ReviewResult } from './proofs';
import {
  deadlineState,
  StopWatchCopy,
  unconfirmed,
  watchNames,
  watchTrouble,
  type ChiefAttention,
  type WatchNotice,
} from './Tracking';
import { sorted } from './waiting';
import { WaitingLine } from './waiting-line';

export type { ChiefAttention };

const few = 4;

function ReloadLine({ message, disabled, onReload }: { message: string; disabled: boolean; onReload: () => void }) {
  return (
    <div className="chief-way">
      <StatusLabel as="p" tone="warning" role="alert" className="m-0 text-sm/5">
        {message}
      </StatusLabel>
      <Button variant="outline" disabled={disabled} onClick={onReload}>
        Recharger
      </Button>
    </div>
  );
}

function WatchRow({
  name,
  whole,
  item,
  at,
  quiet,
  offline,
  busy,
  left,
  onStop,
}: {
  name: string;
  whole: string;
  item: Watch;
  at: string;
  quiet: boolean;
  offline: boolean;
  busy: boolean;
  left?: boolean;
  onStop: () => void;
}) {
  const trouble = watchTrouble(item);
  const deadline = deadlineState(item, at, quiet);
  return (
    <article
      data-part="chief-watch"
      data-watch={item.conversation}
      data-left={left || undefined}
      className="chief-way"
    >
      <div className="min-w-0">
        <h3 title={whole} className="m-0 text-sm/5 font-medium text-foreground">
          {name}
        </h3>
        {left ? (
          <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">Suivi terminé.</p>
        ) : trouble ? (
          <StatusLabel as="p" tone="warning" className="mt-1 mb-0 text-sm/5">
            {trouble}
          </StatusLabel>
        ) : item.state === 'complete' ? (
          <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">Mission terminée.</p>
        ) : offline ? (
          <StatusLabel as="p" tone="warning" className="mt-1 mb-0 text-sm/5">
            Suivi actif au dernier état reçu.
          </StatusLabel>
        ) : (
          <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">
            Vérifie la fin de la mission et la signale ici.
          </p>
        )}
        {!left && deadline === 'passed' && (
          <StatusLabel as="p" tone="warning" className="mt-1 mb-0 text-sm/5">
            Échéance dépassée
          </StatusLabel>
        )}
        {!left && deadline === 'inactive' && (
          <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">
            Aucune alerte avant l’échéance. Active le silence coordonné ci-dessous pour la recevoir.
          </p>
        )}
        {!left && unconfirmed(item) && (
          <StatusLabel as="p" tone="warning" className="mt-1 mb-0 text-sm/5">
            Fleet ignore si l’alerte est partie. Vérifie l’échéance ici. Aucun renvoi automatique.
          </StatusLabel>
        )}
        {!left && item.alert === 'sent' && <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">Alerte transmise.</p>}
        <p className="fact mt-1">
          Dernière vérification <time>{dateLabel(item.checked, at)}</time>
          {trouble && (
            <>
              {' '}
              · Dernier succès <time>{dateLabel(item.success, at)}</time>
            </>
          )}
          {item.deadline != null && (
            <>
              {' '}
              · Échéance <time>{dateLabel(item.deadline, at)}</time>
              {item.source && ` · ${item.source}`}
              {item.action && ` · Action prévue · ${item.action}`}
            </>
          )}
        </p>
      </div>
      <Button
        variant="outline"
        data-watch-stop={item.conversation}
        aria-label={`Arrêter le suivi de ${name}`}
        disabled={busy || left}
        onClick={onStop}
      >
        Arrêter…
      </Button>
    </article>
  );
}

/**
 * « Ce qu’il fait pour toi »: what the Chief decided for the owner, what it watches, and how it alerts them.
 * Keeps the truth of the daemon: taking a decision back opens a draft and never sends by itself, stopping a watch asks
 * first, and reminders cannot be postponed.
 */
export function ChiefPage({
  scope,
  decided,
  decidedBoard,
  decidedLate,
  decidedError,
  reloadDecided,
  attention,
  attentionError,
  watchBusy,
  sending,
  watchNotice,
  reloadAttention,
  changeWatch,
  heading,
  strip,
  takeBack,
  inspect,
  consult,
  write,
  unfolded,
  shown = true,
  hidden,
}: {
  scope: Scope;
  /** Undefined while loading, null when this daemon does not report decided items. */
  decided: Decided | null | undefined;
  decidedBoard: Reading;
  decidedLate?: string;
  decidedError: boolean;
  reloadDecided: () => void;
  attention: ChiefAttention | undefined;
  attentionError: boolean;
  watchBusy: boolean;
  /** A message to the Chief is on its way: what is changed here waits for its end. */
  sending: boolean;
  watchNotice?: WatchNotice;
  reloadAttention: () => void;
  changeWatch: (input: Change, onWait?: (wait: Wait | undefined) => void) => Promise<boolean>;
  heading?: Ref<HTMLHeadingElement>;
  strip?: ReactNode;
  takeBack?: (item: DecidedItem, origin?: Reading) => void;
  inspect?: ReviewResult;
  consult?: ReviewResult;
  write?: () => void;
  unfolded: RefObject<readonly string[]>;
  shown?: boolean;
  hidden?: boolean;
}) {
  const { at: now } = usePoll();
  const names = useId();
  const page = useRef<HTMLElement>(null);
  const watchedHeading = useRef<HTMLHeadingElement>(null);
  const [allDecided, setAllDecided] = useState(() => unfolded.current.includes('chief-decided'));
  const [stopping, setStopping] = useState<{ open: boolean; conversation: string; name: string; deadline: number | null; index: number }>();
  const [policyWait, setPolicyWait] = useState<Wait>();
  const [policyBusy, setPolicyBusy] = useState(false);
  const stoppedIndex = useRef<number | null>(null);
  const ownStop = useRef<string | null>(null);

  const offline = scope.disabled;
  const paused = scope.board.paused;
  const disabled = offline || paused || watchBusy || sending;

  // Daemon returns decided items oldest-first (questions.rs:683); show the newest first.
  const settled = useMemo(() => [...(decided?.items ?? [])].reverse(), [decided?.items]);
  /** Under a hand the list stays as it was: a decision that comes over it would put another question under the pointer. */
  const reader = useHand(!decided);
  const kept = useRef(settled);
  if (!reader.on) kept.current = settled;
  const items = kept.current;
  const settles = useFalls(items.map(({ id }) => id).join());
  const wholeDecided = allDecided || items.length <= few + 1;
  const shownDecided = wholeDecided ? items : items.slice(0, few);

  const watches = attention?.watches ?? [];
  const reviews = attention?.reviews ?? [];
  const quiet = attention?.quiet ?? false;

  // Hold watched rows in place under a hand so a departing watch never pulls another row or the silence toggle under it.
  const hand = useHand(attention === undefined);
  const heldRef = useRef<readonly Watch[] | null>(null);
  const lastWatchesRef = useRef<readonly Watch[]>([]);
  let displayed: { item: Watch; left?: boolean }[];
  if (!hand.on) {
    heldRef.current = null;
    displayed = watches.map((item) => ({ item }));
  } else {
    const base = (heldRef.current ?? lastWatchesRef.current).filter((w) => w.conversation !== ownStop.current);
    const live = new Map(watches.map((w) => [w.conversation, w]));
    const next = base.map((w) => (live.has(w.conversation) ? { item: live.get(w.conversation)! } : { item: w, left: true }));
    heldRef.current = next.map(({ item }) => item);
    displayed = next;
  }
  if (attention !== undefined) lastWatchesRef.current = watches;

  // 300 ms arrival guard whenever watches or reviews change layout after initial load (not from the owner's own stop).
  const loadedAttention = useRef(false);
  const layoutRef = useRef('');
  const shiftCount = useRef(0);
  const layoutKey = `${displayed.map((d) => d.item.conversation).join(',')}|${reviews.map((r) => r.request).join(',')}`;
  if (attention !== undefined) {
    if (!loadedAttention.current) {
      loadedAttention.current = true;
      layoutRef.current = layoutKey;
    } else if (layoutRef.current !== layoutKey) {
      const onlyOwnStop =
        !!ownStop.current &&
        layoutRef.current
          .split('|')[0]
          .split(',')
          .filter((id) => id && id !== ownStop.current)
          .join(',') === displayed.map((d) => d.item.conversation).join(',');
      if (!onlyOwnStop && layoutRef.current !== '|') shiftCount.current++;
      layoutRef.current = layoutKey;
    }
  }
  const falls = useFalls(shiftCount.current);
  function dropIfShifted(e: MouseEvent) {
    if (shiftCount.current === 0 || !falls(e)) return;
    e.preventDefault();
    e.stopPropagation();
  }

  const { nameOf, wholeOf } = watchNames(
    displayed.map(({ item }) => item),
    scope.board,
  );

  function focusAfterStop() {
    const idx = stoppedIndex.current;
    stoppedIndex.current = null;
    if (idx === null) return null;
    const buttons = [...(page.current?.querySelectorAll<HTMLElement>('[data-watch-stop]:not(:disabled)') ?? [])];
    return buttons[idx] ?? buttons.at(-1) ?? watchedHeading.current;
  }

  const stopDialogProblem = watchNotice?.kind === 'stop' && watchNotice.refused ? watchNotice.message : '';
  const stopInlineNotice = watchNotice?.kind === 'stop' && !watchNotice.refused ? watchNotice.message : '';
  const policyProblem = watchNotice?.kind === 'policy' ? watchNotice.message : undefined;
  const decidedStamp = decidedLate ?? (offline && decided ? decidedBoard.at : undefined);
  const heldDecided = new Set(items.map(({ id }) => id));
  const moreDecided = reader.on ? settled.filter(({ id }) => !heldDecided.has(id)).length : 0;
  const heldWatches = new Set(displayed.map(({ item }) => item.conversation));
  const moreWatches = hand.on ? watches.filter(({ conversation }) => !heldWatches.has(conversation)).length : 0;
  const came = [
    moreDecided > 0 && `${moreDecided} ${moreDecided > 1 ? 'décisions' : 'décision'}`,
    moreWatches > 0 && `${moreWatches} ${moreWatches > 1 ? 'suivis' : 'suivi'}`,
  ]
    .filter(Boolean)
    .join(' et ');

  return (
    <section
      ref={page}
      aria-labelledby={names}
      data-part="chief-page"
      data-kept-hidden={hidden || undefined}
      inert={!shown || undefined}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
    >
      {strip && <div data-part="strip">{strip}</div>}
      <header>
        <p className="fact">
          <span className="flex flex-wrap gap-x-4">
            <span>Le Chief</span>
            {came && (
              <button
                type="button"
                data-part="more"
                className="-mx-2 -my-0.75 inline-flex min-h-6 cursor-pointer items-center gap-1.5 rounded-sm px-2 font-medium text-foreground hover:bg-secondary phone:-my-3.25 phone:min-h-11"
                onClick={({ currentTarget }) => {
                  currentTarget.focus({ preventScroll: true });
                  reader.release();
                  hand.release();
                }}
              >
                <StatusMark tone="attention" className="size-3.5" />
                {came} de plus
              </button>
            )}
          </span>
        </p>
        <h1
          ref={heading}
          id={names}
          tabIndex={-1}
          className="outline-none"
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || !write || composing(e.nativeEvent)) return;
            e.preventDefault();
            write();
          }}
        >
          Ce qu’il fait pour toi
        </h1>
      </header>

      <div data-part="chief-sections">
        <section
          data-section="decided"
          aria-labelledby={names + 'decided'}
          {...reader.list}
          onClickCapture={(e) => settles(e) && e.stopPropagation()}
        >
          <h2 id={names + 'decided'}>Tranché</h2>
          <div className="min-w-0">
            {decidedStamp && (
              <StatusLabel as="p" tone="warning" className="m-0 pt-3.5 text-sm/5">
                Relevé {dated('jusqu’à', decidedStamp, now)}
              </StatusLabel>
            )}
            {decided === undefined ? (
              decidedError ? (
                <ReloadLine message="Reprise à vérifier." disabled={offline} onReload={reloadDecided} />
              ) : (
                <p className="chief-empty">{offline ? 'Indisponible hors connexion.' : 'Lecture…'}</p>
              )
            ) : decided === null ? (
              <p className="chief-empty">Ce Fleet ne détaille pas les questions tranchées.</p>
            ) : (
              <>
                {shownDecided.length > 0 ? (
                  <ul className="m-0 list-none p-0">
                    {shownDecided.map((item) => {
                      const questionId = names + 'q:' + encodeURIComponent(item.id);
                      const canTakeBack = !!takeBack && (!!whoIs(item.thread, item.asker, decidedBoard) || !!item.thread);
                      return (
                        <li key={item.id} data-decided={item.id} tabIndex={-1} className="chief-way outline-none">
                          <div className="min-w-0">
                            <p id={questionId} className="m-0 text-sm/5 font-medium text-foreground whitespace-pre-wrap">
                              {item.question}
                            </p>
                            <p className="mt-1 mb-0 text-sm/5 whitespace-pre-wrap text-muted-foreground">
                              {item.answer}
                            </p>
                            {item.why && (
                              <p className="mt-1 mb-0 text-sm/5 whitespace-pre-wrap text-muted-foreground">
                                {item.why}
                              </p>
                            )}
                            <p className="fact mt-1">
                              <AskedBy
                                item={item}
                                question={questionId}
                                board={decidedBoard}
                                when={(at) => dateLabel(at, now)}
                              >
                                {decidedAuthors[item.by]}
                              </AskedBy>
                            </p>
                          </div>
                          {canTakeBack && (
                            <Button
                              variant="outline"
                              aria-describedby={questionId}
                              onClick={() => takeBack(item, decidedBoard)}
                            >
                              Revenir dessus
                            </Button>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                ) : decided.proposals === 0 ? (
                  <p className="chief-empty">Aucune question tranchée depuis ta dernière lecture.</p>
                ) : null}
                {!wholeDecided && (
                  <Button
                    variant="link"
                    className="border-0 px-0 py-2 font-normal no-underline"
                    onClick={({ currentTarget }) => {
                      const list = currentTarget.previousElementSibling;
                      flushSync(() => {
                        unfolded.current = [...unfolded.current, 'chief-decided'];
                        setAllDecided(true);
                      });
                      (list?.children[few] as HTMLElement | undefined)?.focus({ preventScroll: true });
                    }}
                  >
                    {items.length - few} autres
                  </Button>
                )}
                {decided.proposals > 0 && (
                  <p className="chief-empty">
                    {items.length > 0
                      ? `J’ai aussi trié ${sorted(decided)}.`
                      : `J’ai trié ${sorted(decided)} pour toi.`}
                  </p>
                )}
              </>
            )}
          </div>
        </section>

        <section
          data-section="watched"
          aria-labelledby={names + 'watched'}
          {...hand.list}
          onClickCapture={dropIfShifted}
        >
          <h2 ref={watchedHeading} id={names + 'watched'} tabIndex={-1} className="outline-none">
            Surveillé
          </h2>
          <div className="min-w-0">
            {stopInlineNotice && (
              <StatusLabel as="p" tone="warning" role="alert" className="m-0 pt-3.5 text-sm/5">
                {stopInlineNotice}
              </StatusLabel>
            )}
            {attention === undefined ? (
              attentionError ? (
                <ReloadLine message="Lecture des suivis à vérifier." disabled={offline} onReload={reloadAttention} />
              ) : (
                <p className="chief-empty">{offline ? 'Indisponible hors connexion.' : 'Lecture des suivis…'}</p>
              )
            ) : (
              <>
                {attentionError && (
                  <ReloadLine
                    message="Lecture à vérifier. Les suivis affichés peuvent être anciens."
                    disabled={offline}
                    onReload={reloadAttention}
                  />
                )}
                {displayed.map(({ item, left }, index) => {
                  const watchName = nameOf(item);
                  return (
                    <WatchRow
                      key={item.conversation}
                      name={watchName}
                      whole={wholeOf(item)}
                      item={item}
                      at={now}
                      quiet={quiet}
                      offline={offline}
                      busy={disabled}
                      left={left}
                      onStop={() => {
                        setStopping({
                          open: true,
                          conversation: item.conversation,
                          name: watchName,
                          deadline: item.deadline,
                          index,
                        });
                      }}
                    />
                  );
                })}
                {reviews.map((w) => (
                  <div key={w.request} className="chief-way chief-followup">
                    <Followup watch={w} at={now} inspect={inspect} consult={consult} />
                  </div>
                ))}
                {displayed.length === 0 && reviews.length === 0 && (
                  <p className="chief-empty">Aucun suivi en cours.</p>
                )}
              </>
            )}
          </div>
        </section>

        <section data-section="alerts" aria-labelledby={names + 'alerts'} onClickCapture={dropIfShifted}>
          <h2 id={names + 'alerts'} tabIndex={-1} className="outline-none">
            Te prévient
          </h2>
          <div className="min-w-0">
            {attention === undefined ? (
              attentionError ? (
                <ReloadLine message="Lecture des alertes à vérifier." disabled={offline} onReload={reloadAttention} />
              ) : (
                <p className="chief-empty">{offline ? 'Indisponible hors connexion.' : 'Lecture des alertes…'}</p>
              )
            ) : (
              <Fragment>
                <div className="chief-way">
                  <div className="min-w-0">
                    <h3 id={names + 'silence'} className="m-0 text-sm/5 font-medium text-foreground">
                      Silence coordonné avec Herdr et Slack
                    </h3>
                    <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">
                      {quiet
                        ? 'Questions ordinaires, rappels, propositions et nouvelles de PR retenus, sur le téléphone aussi. Les alertes d’échéance sont actives.'
                        : 'Active-le après mise à jour du mod Herdr. Les alertes d’échéance ont besoin de ce silence. En le désactivant, tu peux recevoir les demandes encore ouvertes.'}
                    </p>
                    <WaitingLine wait={policyWait} problem={policyProblem} className="mt-2 mb-0" />
                  </div>
                  <Button
                    variant="outline"
                    role="checkbox"
                    aria-checked={quiet}
                    aria-label={`Silence coordonné avec Herdr et Slack, ${quiet ? 'activé' : 'désactivé'}`}
                    disabled={offline || paused || sending || (watchBusy && !policyBusy)}
                    waiting={policyBusy && 'Enregistrement…'}
                    onClick={() => {
                      setPolicyBusy(true);
                      void changeWatch({ kind: 'policy', quiet: !quiet }, setPolicyWait).finally(() => setPolicyBusy(false));
                    }}
                  >
                    {quiet ? 'Activé' : 'Désactivé'}
                  </Button>
                </div>
                <div className="chief-way chief-thin">
                  <div className="min-w-0">
                    <h3 className="m-0 text-sm/5 font-medium text-foreground">Tout de suite</h3>
                    <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">
                      {quiet
                        ? 'Alertes d’exploitation, budget, effets inconnus, relectures en échec, réponses directes et échéances à risque.'
                        : 'Alertes d’exploitation, budget, effets inconnus, relectures en échec et réponses directes. Les alertes d’échéance demandent le silence coordonné.'}
                    </p>
                  </div>
                </div>
              </Fragment>
            )}
          </div>
        </section>
      </div>
      {stopping && (
        <AlertDialog
          open={stopping.open}
          toggled={(open) => !open && setStopping((was) => (was ? { ...was, open: false } : undefined))}
          title={`Arrêter le suivi de « ${stopping.name} » ?`}
          action="Arrêter le suivi"
          disabled={disabled || !watches.some((w) => w.conversation === stopping.conversation)}
          during="Arrêt…"
          problem={stopDialogProblem}
          back={() => {
            if (stoppedIndex.current !== null) return focusAfterStop();
            return (
              page.current?.querySelector<HTMLElement>(`[data-watch-stop="${CSS.escape(stopping.conversation)}"]`) ??
              watchedHeading.current
            );
          }}
          confirm={async () => {
            ownStop.current = stopping.conversation;
            stoppedIndex.current = stopping.index;
            hand.release();
            const done = await changeWatch({ kind: 'stop', conversation: stopping.conversation });
            ownStop.current = null;
            if (!done) {
              stoppedIndex.current = null;
              return false;
            }
            return true;
          }}
        >
          <StopWatchCopy deadline={stopping.deadline} />
        </AlertDialog>
      )}
    </section>
  );
}
