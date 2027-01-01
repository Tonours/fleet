import { Fragment, useId, useRef, useState, type ReactNode, type Ref, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, type Wait } from '#components/ui/button';
import { dated, dateLabel, unsent } from './board';
import type { Reading, Scope } from './desktop';
import { composing, exchange, type Attention, type Change, type Decided, type DecidedItem, type Watch } from './dialogue';
import { Followup, type ReviewWatch } from './Followup';
import { distinctNames, knows, shortName, twinsOf, whoIs, wholeName } from './names';
import { usePoll } from './pollClock';
import type { ReviewResult } from './proofs';
import { sorted } from './waiting';
import { until, WaitingLine } from './waiting-line';

/** The watches, review follow-ups and silence policy read from the Chief's conversation. */
export interface ChiefAttention {
  watches: Watch[];
  reviews: ReviewWatch[];
  quiet: boolean;
}

const few = 4;

const authors: Record<DecidedItem['by'], string> = {
  chief: '',
  coordinator: 'Son coordinateur a répondu.',
  specialist: 'Un spécialiste a répondu.',
};

/** Fleet books an alert before sending it, so only `sent` is a delivery. */
const unconfirmed = (w: Watch) => !!w.alert && w.alert !== 'sent';

function deadlineState(watch: Watch, at: string, quiet: boolean) {
  if (watch.deadline == null || watch.state !== 'active' || watch.alert === 'sent') return;
  if (watch.checked > watch.deadline || Date.parse(at) > watch.deadline) return 'passed';
  if (!quiet && !watch.alert) return 'inactive';
}

function WatchRow({
  name,
  whole,
  item,
  at,
  quiet,
  offline,
  busy,
  onStop,
}: {
  name: string;
  whole: string;
  item: Watch;
  at: string;
  quiet: boolean;
  offline: boolean;
  busy: boolean;
  onStop: () => void;
}) {
  const trouble =
    item.state === 'missing'
      ? 'Suivi à vérifier · Mission introuvable dans Fleet'
      : item.state === 'failed'
        ? 'Suivi à vérifier · Mission en échec'
        : undefined;
  const deadline = deadlineState(item, at, quiet);
  const urgent = !!trouble || deadline === 'passed' || unconfirmed(item);
  return (
    <article data-part="chief-watch" data-watch={item.conversation} className="chief-way">
      <div className="min-w-0">
        <h3 title={whole} className="m-0 text-sm/5 font-medium text-foreground">
          {name}
        </h3>
        {trouble ? (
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
        {deadline === 'passed' && (
          <StatusLabel as="p" tone="warning" className="mt-1 mb-0 text-sm/5">
            Échéance dépassée
          </StatusLabel>
        )}
        {deadline === 'inactive' && (
          <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">
            Aucune alerte avant l’échéance. Active le silence coordonné ci-dessous pour la recevoir.
          </p>
        )}
        {unconfirmed(item) && (
          <StatusLabel as="p" tone="warning" className="mt-1 mb-0 text-sm/5">
            Fleet ignore si l’alerte est partie. Vérifie l’échéance ici. Aucun renvoi automatique.
          </StatusLabel>
        )}
        {item.alert === 'sent' && <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">Alerte transmise.</p>}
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
        variant={urgent ? 'outline' : 'ghost'}
        data-watch-stop={item.conversation}
        className={urgent ? undefined : 'chief-quiet'}
        disabled={busy}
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
  reloadAttention,
  applyAttention,
  heading,
  strip,
  takeBack,
  inspect,
  consult,
  write,
  unfolded,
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
  reloadAttention: () => void;
  applyAttention: (data: Attention) => void;
  heading: Ref<HTMLHeadingElement>;
  strip?: ReactNode;
  takeBack?: (item: DecidedItem, origin?: Reading) => void;
  inspect?: ReviewResult;
  consult?: ReviewResult;
  write?: () => void;
  unfolded: RefObject<readonly string[]>;
}) {
  const { at: now } = usePoll();
  const names = useId();
  const page = useRef<HTMLElement>(null);
  const watchedHeading = useRef<HTMLHeadingElement>(null);
  const [allDecided, setAllDecided] = useState(() => unfolded.current.includes('chief-decided'));
  const [watchBusy, setWatchBusy] = useState(false);
  const [stopProblem, setStopProblem] = useState('');
  const [stopping, setStopping] = useState<{ open: boolean; conversation: string; name: string; deadline: number | null; index: number }>();
  const [policyWait, setPolicyWait] = useState<Wait>();
  const [policyProblem, setPolicyProblem] = useState('');
  const inFlight = useRef(false);
  const stoppedIndex = useRef<number | null>(null);

  const epoch = scope.board.desktop.feed.cursor.epoch;
  const offline = scope.disabled;
  const paused = scope.board.paused;
  const disabled = offline || paused || watchBusy;

  const items = decided?.items ?? [];
  const wholeDecided = allDecided || items.length <= few + 1;
  const shownDecided = wholeDecided ? items : items.slice(0, few);

  const watches = attention?.watches ?? [];
  const reviews = attention?.reviews ?? [];
  const quiet = attention?.quiet ?? false;
  const known = (w: Watch) => knows(w.thread, scope.board);
  const threadOf = (w: Watch) => (known(w) ? w.thread : shortName(w.label, scope.board));
  const nameOf = distinctNames(watches.map(threadOf), scope.board);

  async function runChange(input: Change, onWait?: (wait: Wait | undefined) => void): Promise<boolean> {
    if (inFlight.current || offline || paused) return false;
    inFlight.current = true;
    setWatchBusy(true);
    if (input.kind === 'stop') setStopProblem('');
    else setPolicyProblem('');
    try {
      const call = exchange(scope, 'watch', { epoch, change: input });
      const data = onWait ? await until(call, { says: 'Fleet enregistre le réglage.', told: onWait }) : await call;
      applyAttention(data);
      return true;
    } catch (reason) {
      if (reason === 'refused') return false;
      const rejection =
        input.kind === 'stop'
          ? 'Arrêt du suivi refusé. Relis le suivi avant de réessayer.'
          : 'Réglage refusé. Relis les alertes avant de réessayer.';
      const message =
        unsent(reason) ??
        (reason === 'rejected' ? rejection : 'Modification à vérifier. Relis cette page avant de réessayer.');
      if (input.kind === 'stop') setStopProblem(message);
      else setPolicyProblem(message);
      return false;
    } finally {
      inFlight.current = false;
      setWatchBusy(false);
      onWait?.(undefined);
    }
  }

  function focusAfterStop() {
    const idx = stoppedIndex.current;
    stoppedIndex.current = null;
    if (idx === null) return null;
    const buttons = [...(page.current?.querySelectorAll<HTMLElement>('[data-watch-stop]') ?? [])];
    return buttons[idx] ?? buttons.at(-1) ?? watchedHeading.current;
  }

  return (
    <section
      ref={page}
      aria-labelledby={names}
      data-part="chief-page"
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
    >
      {strip && <div data-part="strip">{strip}</div>}
      <header>
        <p className="fact">
          <span>Le Chief</span>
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
        <section data-section="decided" aria-labelledby={names + 'decided'}>
          <h2 id={names + 'decided'}>Tranché</h2>
          <div className="min-w-0">
            {decidedLate && (
              <StatusLabel as="p" tone="warning" className="m-0 pt-3.5 text-sm/5">
                Relevé {dated('jusqu’à', decidedLate, scope.board.at)}
              </StatusLabel>
            )}
            {decided === undefined ? (
              decidedError ? (
                <div className="chief-way">
                  <StatusLabel as="p" tone="warning" role="alert" className="m-0 text-sm/5">
                    Reprise à vérifier.
                  </StatusLabel>
                  <Button variant="outline" disabled={offline} onClick={reloadDecided}>
                    Recharger
                  </Button>
                </div>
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
                      const who = whoIs(item.thread, item.asker, decidedBoard);
                      const whoLabel = who ? (
                        <span title={wholeName(who, decidedBoard)}>
                          {distinctNames(twinsOf(who, decidedBoard), decidedBoard)(who)}
                        </span>
                      ) : item.thread ? (
                        'Un agent'
                      ) : (
                        'On demandait'
                      );
                      const extra = authors[item.by];
                      return (
                        <li key={item.id} data-decided={item.id} tabIndex={-1} className="chief-way outline-none">
                          <div className="min-w-0">
                            <div className="flex flex-wrap items-baseline gap-x-2">
                              <p id={questionId} className="m-0 text-sm/5 font-medium text-foreground whitespace-pre-wrap">
                                {item.question}
                              </p>
                              <span className="text-sm/5 text-muted-foreground">
                                {whoLabel} · <time dateTime={item.at}>{dateLabel(item.at, now)}</time>
                              </span>
                            </div>
                            <p className="mt-1 mb-0 text-sm/5 whitespace-pre-wrap text-muted-foreground">
                              {item.answer}
                            </p>
                            {item.why && (
                              <p className="mt-1 mb-0 text-sm/5 whitespace-pre-wrap text-muted-foreground">
                                {item.why}
                              </p>
                            )}
                            {extra && <p className="fact mt-1">{extra}</p>}
                          </div>
                          {takeBack && (who || item.thread) && (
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

        <section data-section="watched" aria-labelledby={names + 'watched'}>
          <h2 ref={watchedHeading} id={names + 'watched'} tabIndex={-1} className="outline-none">
            Surveillé
          </h2>
          <div className="min-w-0">
            {stopProblem && (
              <StatusLabel as="p" tone="warning" role="alert" className="m-0 pt-3.5 text-sm/5">
                {stopProblem}
              </StatusLabel>
            )}
            {attention === undefined ? (
              attentionError ? (
                <div className="chief-way">
                  <StatusLabel as="p" tone="warning" role="alert" className="m-0 text-sm/5">
                    Lecture des suivis à vérifier.
                  </StatusLabel>
                  <Button variant="outline" disabled={offline} onClick={reloadAttention}>
                    Recharger
                  </Button>
                </div>
              ) : (
                <p className="chief-empty">{offline ? 'Indisponible hors connexion.' : 'Lecture des suivis…'}</p>
              )
            ) : (
              <>
                {attentionError && (
                  <div className="chief-way">
                    <StatusLabel as="p" tone="warning" role="alert" className="m-0 text-sm/5">
                      Lecture à vérifier. Les suivis affichés peuvent être anciens.
                    </StatusLabel>
                    <Button variant="outline" disabled={offline} onClick={reloadAttention}>
                      Recharger
                    </Button>
                  </div>
                )}
                {watches.map((item, index) => {
                  const watchName = nameOf(threadOf(item));
                  return (
                    <WatchRow
                      key={item.conversation}
                      name={watchName}
                      whole={wholeName(known(item) ? item.thread : item.label, scope.board)}
                      item={item}
                      at={now}
                      quiet={quiet}
                      offline={offline}
                      busy={disabled}
                      onStop={() => {
                        setStopProblem('');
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
                {watches.length === 0 && reviews.length === 0 && (
                  <p className="chief-empty">Aucun suivi en cours.</p>
                )}
              </>
            )}
          </div>
        </section>

        <section data-section="alerts" aria-labelledby={names + 'alerts'}>
          <h2 id={names + 'alerts'}>Te prévient</h2>
          <div className="min-w-0">
            {attention === undefined ? (
              attentionError ? (
                <div className="chief-way">
                  <StatusLabel as="p" tone="warning" role="alert" className="m-0 text-sm/5">
                    Lecture des alertes à vérifier.
                  </StatusLabel>
                  <Button variant="outline" disabled={offline} onClick={reloadAttention}>
                    Recharger
                  </Button>
                </div>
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
                    <WaitingLine wait={policyWait} problem={policyProblem || undefined} className="mt-2 mb-0" />
                  </div>
                  <label className="chief-toggle">
                    <input
                      type="checkbox"
                      aria-labelledby={names + 'silence'}
                      className="size-4 accent-foreground"
                      checked={quiet}
                      disabled={disabled}
                      onChange={() => void runChange({ kind: 'policy', quiet: !quiet }, setPolicyWait)}
                    />
                    <span>{quiet ? 'Activé' : 'Désactivé'}</span>
                  </label>
                </div>
                <div className="chief-way chief-thin">
                  <div className="min-w-0">
                    <h3 className="m-0 text-sm/5 font-medium text-foreground">Tout de suite</h3>
                    <p className="mt-1 mb-0 text-sm/5 text-muted-foreground">
                      Alertes d’exploitation, budget, effets inconnus, relectures en échec, réponses directes et échéances à risque.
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
          problem={stopProblem}
          back={() => {
            if (stoppedIndex.current !== null) return focusAfterStop();
            return page.current?.querySelector<HTMLElement>(`[data-watch-stop="${CSS.escape(stopping.conversation)}"]`) ?? watchedHeading.current;
          }}
          confirm={async () => {
            stoppedIndex.current = stopping.index;
            const ok = await runChange({ kind: 'stop', conversation: stopping.conversation });
            if (!ok) {
              stoppedIndex.current = null;
              return false;
            }
            return true;
          }}
        >
          <p>
            Fleet ne vérifiera plus la fin de cette mission et ne te la signalera plus.
            {stopping.deadline != null && ' Son échéance et son alerte sont aussi abandonnées.'}
          </p>
          <p className="mt-2">La mission continue. Aucun suivi ne reprend tout seul.</p>
        </AlertDialog>
      )}
    </section>
  );
}
