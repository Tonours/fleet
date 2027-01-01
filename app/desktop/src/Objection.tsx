import { useCallback, useEffect, useEffectEvent, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { flushSync } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { Button, firstClick, useFalls, usePast, type Wait } from '#components/ui/button';
import { Textarea } from '#components/ui/textarea';
import { inSentence, unsent } from './board';
import type { Member, Scope } from './desktop';
import { cachePrefix, composing, launches, operationId } from './dialogue';
import { draftAt, Unkept } from './draft';
import { isContested, type FullOrder, type OrderRow } from './factory';
import type { OrderActs } from './FactoryLine';
import { few, objections, weakens } from './flow';
import { agentOf, deliverAgentMessage } from './Holding';
import { saved } from './kept';
import { vibrate } from './phone';
import { Answer, Changed, Found, Sigil } from './OrderFlow';
import {
  canSetAside, contradicted, fixBody, fixWent, forgetsAside, objectionStamp, readAside, withAside, writeAside,
  type AsideMap, type FixDraft,
} from './settle';
import type { Orders } from './useOrders';
import { WaitingLine, whyNot } from './waiting-line';
import { limited } from './writing';

type AsideStore = ReturnType<typeof createAsideStore>;
const stores = new Map<string, AsideStore>();

function createAsideStore(key: string) {
  const store = saved<AsideMap>(key, readAside, writeAside);
  return {
    use: store.use,
    get: store.get,
    refused: store.refused,
    set(order: OrderRow) {
      if (!canSetAside(order)) return;
      const stamp = objectionStamp(order);
      store.change((now) => (now[order.id] === stamp ? now : { ...now, [order.id]: stamp }));
    },
    clear(id: string) {
      store.change((now) => {
        if (!(id in now)) return now;
        const next = { ...now };
        delete next[id];
        return next;
      });
    },
    prune(rows: readonly OrderRow[]) {
      const current = store.get();
      const stale = rows.filter((row) => row.id in current && forgetsAside(row, current[row.id])).map(({ id }) => id);
      if (!stale.length) return;
      store.change((now) => {
        let changed = false;
        const next = { ...now };
        for (const id of stale) {
          const row = rows.find((one) => one.id === id);
          if (row && id in next && forgetsAside(row, next[id])) {
            delete next[id];
            changed = true;
          }
        }
        return changed ? next : now;
      });
    },
  };
}

/** Per-host store of objections set aside on this device. */
export function asideOf(scope: Scope) {
  const key = `${cachePrefix(scope)}orders:aside`;
  let own = stores.get(key);
  if (!own) {
    own = createAsideStore(key);
    stores.set(key, own);
  }
  return own;
}

/** Wraps `useOrders` so `stateOf`, list, day, tabs and sheet share the same set-aside state, and forgets invalidated entries. */
export function useWithAside(scope: Scope, orders: Orders): Orders {
  const store = asideOf(scope);
  const map = store.use();
  useEffect(() => {
    const rows = [...(orders.page?.open ?? []), ...orders.closed];
    if (rows.length) store.prune(rows);
  }, [store, orders.page, orders.closed]);
  const page = useMemo(
    () => (orders.page ? { ...orders.page, open: orders.page.open.map((row) => withAside(row, map)) } : undefined),
    [orders.page, map],
  );
  return useMemo(() => ({ ...orders, page }), [orders, page]);
}

export const fixDraftAt = (scope: Scope, id: string) =>
  draftAt<FixDraft>(`${cachePrefix(scope)}order:${id}:objection:fix:draft`);

/** In-flight or failed fix sends outlive the card (e.g. when opening and closing « Échange »), keyed by order, round and agent. */
interface FixSend {
  key: string;
  orderKey: string;
  stamp: string;
  to: string;
  operation: string;
  sending: boolean;
  wait?: Wait;
  problem: string;
}
const fixSends = new Map<string, FixSend>();
let fixSendsList: readonly FixSend[] = [];
const fixWatchers = new Set<() => void>();
const watchFix = (fn: () => void) => {
  fixWatchers.add(fn);
  return () => void fixWatchers.delete(fn);
};
const getFixSends = () => fixSendsList;
const setFixSend = (key: string, next?: FixSend) => {
  if (next) fixSends.set(key, next);
  else fixSends.delete(key);
  fixSendsList = [...fixSends.values()];
  for (const fn of fixWatchers) fn();
};
/** Latest observed `(stamp, to)` per order so late async replies from earlier mounts never clobber a newer round or agent. */
const liveOrders = new Map<string, { stamp: string; to?: string }>();

function EarlierFix({ send, sameStamp }: { send: FixSend; sameStamp: boolean }) {
  const check = send.wait?.check;
  const long = usePast(check && send.wait?.since, 15_000);
  const canCheck = !!check && (long || send.wait?.doubt !== undefined);
  return (
    <div className="order-choice" data-part="earlier-fix">
      <p className="text-muted-foreground">
        {sameStamp
          ? 'Une demande à l’agent précédent attend encore sa réponse.'
          : 'Une demande d’un tour précédent attend encore sa réponse.'}
      </p>
      <WaitingLine wait={send.wait} />
      {canCheck && (
        <div>
          <Button variant="outline" wait={send.wait}>
            Vérifier l’envoi
          </Button>
        </div>
      )}
    </div>
  );
}

type Choice = 'fix' | 'verify' | 'aside';

interface Props {
  scope: Scope;
  order: OrderRow;
  /** Full reading of the exact same version and review round as `order`, or undefined while loading / stale. */
  full?: FullOrder;
  /** Reading `full` failed. */
  lost?: boolean;
  mode: 'settle' | 'checking';
  member?: Member;
  by: string;
  acts: OrderActs;
  offline: boolean;
  recalled: boolean;
  waits: boolean;
  newer?: number;
  toLatest: () => void;
  ahead: boolean;
  afterAside: () => void;
  onLeave: () => void;
  onSent: () => void;
}

/**
 * The card of a contested objection beside the agent's words: grave findings, what changed, the agent's unverified
 * answer, and three ways out (none chosen in advance, two presses at least before anything leaves).
 */
export function Objection({
  scope, order, full, lost, mode, member, by, acts, offline, recalled, waits, newer, toLatest, ahead, afterAside, onLeave, onSent,
}: Props) {
  const titleId = useId();
  const card = useRef<HTMLElement>(null);
  const firstChoice = useRef<HTMLButtonElement>(null);
  const undoRef = useRef<HTMLButtonElement>(null);
  const pin = useRef<{ el: HTMLElement; top: number } | null>(null);
  const onSentRef = useRef(onSent);
  useEffect(() => void (onSentRef.current = onSent));

  const stamp = objectionStamp(order);
  const [picked, pick] = useState<{ stamp: string; value: Choice | null }>({ stamp, value: null });
  if (picked.stamp !== stamp) pick({ stamp, value: null });

  const target = agentOf(scope, member);
  const to = target ? JSON.stringify(target) : undefined;
  const orderKey = `${cachePrefix(scope)}${order.id}`;
  const sendKey = to ? `${orderKey}|${stamp}|${to}` : undefined;
  useLayoutEffect(() => {
    liveOrders.set(orderKey, { stamp, to });
  }, [orderKey, stamp, to]);

  const aside = asideOf(scope);
  const asideMap = aside.use();
  const isSetAside = !!order.setAside && asideMap[order.id] === stamp;
  const fixDraft = fixDraftAt(scope, order.id);
  const draft = fixDraft.use();
  const fixSent = fixWent(draft, stamp, to) && draft?.sent ? (draft.queued ?? 'now') : undefined;

  const allSends = useSyncExternalStore(watchFix, getFixSends);
  const fixState = sendKey ? allSends.find((one) => one.key === sendKey) : undefined;
  const earlierSends = allSends.filter((one) => one.orderKey === orderKey && one.sending && one.key !== sendKey);
  const fixSending = !!fixState?.sending;
  const fixWait = fixState?.wait;
  const fixProblem = fixState?.problem ?? '';

  const verifyAccepted = acts.about === 'retry' && acts.done;

  /** Forget an old fix receipt or stale non-sending error once the order moves to another version, round or agent. */
  useEffect(() => {
    if (draft?.sent && draft.stamp && draft.stamp !== stamp) fixDraft.set(null);
  }, [draft?.sent, draft?.stamp, stamp, fixDraft]);
  useEffect(() => {
    for (const one of allSends) {
      if (one.orderKey === orderKey && !one.sending && one.key !== sendKey) setFixSend(one.key, undefined);
    }
  }, [allSends, orderKey, sendKey]);

  /** Keep focus from dropping to `document.body` if the card or its active choices leave while focused. */
  const leave = useEffectEvent(onLeave);
  const leaves = useCallback(
    (el: HTMLElement | null) => () => {
      if (el?.contains(document.activeElement)) queueMicrotask(() => document.activeElement === document.body && leave());
    },
    [],
  );

  const off = contradicted(order);
  const matchesStamp = !!full && objectionStamp(full) === stamp;
  const contested = matchesStamp ? full.reviews.filter(({ axis }) => full.evidence.some((piece) => piece.name === `review.${axis}` && isContested(piece))) : [];
  const hasDetail = matchesStamp && contested.length > 0;
  const heads = [...new Set(contested.map(({ head }) => head))];
  const weakTests = weakens((order.pr?.weakened ?? []).filter((what) => !what.endsWith(' (CI)')));
  const count = objections(order) || contested.length || 1;
  const roundNum = Math.max(0, ...contested.map(({ round }) => round ?? 0)) || undefined;

  const settled = mode === 'settle' ? (isSetAside ? 'aside' : fixSent ? 'fix' : verifyAccepted ? 'verify' : undefined) : undefined;
  const retryActive = acts.about === 'retry' && (acts.waits || !!acts.problem) && !verifyAccepted;
  const fixActive = fixSending || !!fixProblem || !!fixWait;
  /** A failure that shows opens « Faire corriger » for good so the first letter never closes the box. */
  if (mode === 'settle' && !settled && !waits && !ahead && !retryActive && fixProblem && picked.value !== 'fix') {
    pick({ stamp, value: 'fix' });
  }
  const openChoice: Choice | null =
    mode === 'settle' && !settled && !waits && !ahead
      ? retryActive
        ? 'verify'
        : fixActive
          ? 'fix'
          : picked.value
      : null;

  /** Keep a pressed choice row still on screen when switching away from an open choice above it. */
  useLayoutEffect(() => {
    const held = pin.current;
    if (!held) return;
    pin.current = null;
    const scroller = held.el.closest<HTMLElement>('.scroller');
    if (!scroller || !held.el.isConnected) return;
    const delta = held.el.getBoundingClientRect().top - held.top;
    if (Math.abs(delta) > 0.5) scroller.scrollTop += delta;
  }, [openChoice]);

  /** Pointer presses within 300 ms and keyboard confirms within 400 ms cannot trigger a choice that just opened. */
  const falls = useFalls(openChoice);
  const [awakeChoice, setAwakeChoice] = useState<Choice | null>(null);
  useEffect(() => {
    setAwakeChoice(null);
    if (!openChoice) return;
    const timer = setTimeout(() => setAwakeChoice(openChoice), 400);
    return () => clearTimeout(timer);
  }, [openChoice]);
  const awake = openChoice !== null && awakeChoice === openChoice;

  const paused = scope.board.paused || scope.disabled;
  const later = member?.pane?.state === 'working' && member.pane.harness.toLowerCase() !== 'claude';
  const agentName = by === 'Son agent' ? 'son agent' : by;

  const fixText = draft && !draft.sent && (!draft.stamp || draft.stamp === stamp) ? draft.text : '';
  const body = fixBody(contested, fixText);
  const fixLimit = limited(body, { bytes: 8192 });
  const canSend = !!target && hasDetail && !offline && !recalled && !paused && !fixLimit.past;
  const canAside = canSetAside(order) && hasDetail && !recalled && !waits && !ahead;

  const choose = (next: Choice | null, row?: HTMLElement) => {
    if (row) pin.current = { el: row, top: row.getBoundingClientRect().top };
    const nextValue = openChoice === next ? null : next;
    if (nextValue !== 'verify' && acts.about === 'retry' && acts.problem) acts.forget();
    if (nextValue !== 'fix' && sendKey && fixProblem && !fixSending) setFixSend(sendKey, undefined);
    pick({ stamp, value: nextValue });
  };

  async function sendFix() {
    if (!target || !to || !sendKey || !canSend || fixSends.get(sendKey)?.sending) return;
    const sentKey = sendKey;
    const sentStamp = stamp;
    const sentTo = to;
    const current = fixDraft.get();
    const sentText = fixText;
    const same = fixWent(current, sentStamp, sentTo) && !current?.sent && current?.text === sentText;
    const operation = same ? current!.operation! : operationId();
    liveOrders.set(orderKey, { stamp: sentStamp, to: sentTo });
    fixDraft.set({ text: sentText, operation, to: sentTo, stamp: sentStamp });
    setFixSend(sentKey, { key: sentKey, orderKey, stamp: sentStamp, to: sentTo, operation, sending: true, problem: '' });
    try {
      await deliverAgentMessage({
        scope,
        target,
        operation,
        message: body,
        says: 'Fleet transmet ta demande à l’agent. Tu peux aller ailleurs.',
        told: (wait) => setFixSend(sentKey, { key: sentKey, orderKey, stamp: sentStamp, to: sentTo, operation, sending: true, wait, problem: '' }),
      });
      vibrate('confirm');
      const queued = member?.pane?.state === 'working' && member.pane.harness.toLowerCase() !== 'claude' ? 'later' : 'now';
      const nowOrder = liveOrders.get(orderKey);
      const stillSame = nowOrder?.stamp === sentStamp && nowOrder?.to === sentTo;
      const latest = fixDraft.get();
      const draftOurs = stillSame && !!latest && latest.operation === operation && latest.stamp === sentStamp && latest.to === sentTo;
      const connected = !!card.current?.isConnected && stillSame;
      const inside = connected && (card.current!.contains(document.activeElement) || document.activeElement === document.body);
      flushSync(() => {
        setFixSend(sentKey, undefined);
        if (draftOurs) {
          const keepText = !latest.sent && latest.text !== sentText ? latest.text : '';
          fixDraft.set({ text: keepText, operation, to: sentTo, stamp: sentStamp, sent: true, queued });
        }
        if (connected) pick({ stamp: sentStamp, value: null });
      });
      onSentRef.current();
      if (inside) undoRef.current?.focus({ preventScroll: true });
    } catch (error) {
      const nowOrder = liveOrders.get(orderKey);
      const stillSame = nowOrder?.stamp === sentStamp && nowOrder?.to === sentTo;
      if (stillSame) {
        setFixSend(sentKey, {
          key: sentKey,
          orderKey,
          stamp: sentStamp,
          to: sentTo,
          operation,
          sending: false,
          problem: unsent(error) ?? `Pas parti : ${inSentence(whyNot(error))}. Ton message reste ici.`,
        });
      } else {
        setFixSend(sentKey, undefined);
      }
    }
  }

  function confirmAside() {
    if (!canAside) return;
    const inside = !!card.current?.contains(document.activeElement);
    flushSync(() => {
      aside.set(order);
      pick({ stamp, value: null });
    });
    if (inside) afterAside();
  }

  function undo() {
    flushSync(() => {
      if (isSetAside) aside.clear(order.id);
      if (fixSent) fixDraft.set(draft?.text ? { text: draft.text, stamp } : null);
      pick({ stamp, value: null });
    });
    firstChoice.current?.focus({ preventScroll: true });
  }

  const contradictedTexts = (order.expectations ?? [])
    .filter(({ state }) => state === 'contradicted')
    .map(({ text }) => text.replace(/[.\s]+$/, ''))
    .join('\u00a0; ');

  const heading =
    mode === 'checking'
      ? `${few(count, 'objection', 'objections')}${roundNum ? `, du tour ${roundNum}` : ''}`
      : settled
        ? count > 1
          ? 'Objections tranchées'
          : 'Objection tranchée'
        : `${few(count, 'objection', 'objections')} à trancher`;

  const retryPress = acts.during('retry', 'Demande…');
  const guardChoice = {
    'data-awake': awake ? '' : undefined,
    onClickCapture: (e: React.MouseEvent<HTMLDivElement>) => {
      if ((e.target as Element).closest('button') && falls(e)) {
        e.preventDefault();
        e.stopPropagation();
      }
    },
    onKeyDownCapture: (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (!/^(Enter| )$/.test(e.key) || composing(e.nativeEvent)) return;
      if (!(e.target as Element).closest('button')) return;
      if (e.repeat || !awake) {
        e.preventDefault();
        e.stopPropagation();
      }
    },
  };
  const noRepeatKey = (e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (e.repeat && /^(Enter| )$/.test(e.key)) e.preventDefault();
  };

  return (
    <section
      ref={(el) => {
        card.current = el;
        return leaves(el);
      }}
      data-part="objection"
      data-settled={settled ? 'true' : undefined}
      tabIndex={-1}
      aria-labelledby={titleId}
      className="order-slip"
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || e.defaultPrevented || composing(e.nativeEvent) || !openChoice) return;
        if ((openChoice === 'verify' && acts.waits) || (openChoice === 'fix' && fixSending)) return;
        e.preventDefault();
        e.stopPropagation();
        const was = openChoice;
        choose(null);
        queueMicrotask(() => card.current?.querySelector<HTMLButtonElement>(`[data-choice="${was}"]`)?.focus({ preventScroll: true }));
      }}
    >
      <h3 id={titleId}>{heading}</h3>

      {off && contradictedTexts && (
        <StatusLabel as="p" tone="destructive" className="m-0">
          Contraire à ta demande : {contradictedTexts}.
        </StatusLabel>
      )}

      {contested.length > 0 ? (
        contested.map((one) => <Found key={one.axis} {...one} notReviewed={null} refused pr={full?.pr} inCard />)
      ) : !matchesStamp ? (
        <p className="text-muted-foreground">
          {lost ? 'Le détail de l’objection n’a pas pu être lu.' : 'Lecture de l’objection…'}
        </p>
      ) : null}

      {weakTests.map(({ does }) => (
        <p key={does} className="m-0">
          La PR {does}.
        </p>
      ))}

      {heads.map((head) => (
        <Changed key={head} head={head} pr={full?.pr} />
      ))}

      {mode === 'settle' && hasDetail && full?.answer && <Answer text={full.answer} by={by} />}

      {mode === 'checking' && (
        <p className="text-muted-foreground">
          {by} y répond dès que les contrôles sont passés. Tu tranches ensuite.
        </p>
      )}

      {mode === 'settle' && settled && (
        <div className="order-verdict">
          <Sigil tone={settled === 'aside' ? 'success' : 'running'} />
          <b>
            {settled === 'aside'
              ? off
                ? 'Écart accepté ici'
                : 'Écartée ici'
              : settled === 'fix'
                ? `${by} la corrige`
                : 'Un autre modèle la vérifie'}
          </b>
          {(settled === 'aside' || settled === 'fix') && (
            <Button
              ref={undoRef}
              variant="link"
              data-part="reopen"
              className="ml-auto border-0 p-0 text-[0.78125rem]/4.5 font-normal phone:min-h-11"
              onClick={undo}
            >
              Revenir dessus
            </Button>
          )}
          {settled === 'fix' && (
            <p className="w-full text-[0.78125rem]/4.5 text-muted-foreground">
              {fixSent === 'later'
                ? `Reçu par Fleet. ${by} le prendra à la fin de son tour.`
                : `Reçu par Fleet. ${by} le prend tout de suite.`}
            </p>
          )}
          {settled === 'aside' && aside.refused() && (
            <StatusLabel as="p" role="alert" tone="warning" className="w-full">
              Ce choix reste seulement dans cette fenêtre.
            </StatusLabel>
          )}
        </div>
      )}

      {mode === 'settle' && !settled && waits && (
        <div className="order-choice">
          <p className="text-muted-foreground">Une nouvelle version est arrivée. Lis-la avant de trancher.</p>
          <div>
            <Button variant="outline" onClick={toLatest}>
              {newer ? `Lire la version ${newer}` : 'Lire le nouveau commit'}
            </Button>
          </div>
        </div>
      )}

      {mode === 'settle' && !settled && !waits && ahead && (
        <div className="order-choice">
          <p className="text-muted-foreground">Fleet n’a pas encore contrôlé ce commit. Tu pourras trancher quand ce sera fait.</p>
        </div>
      )}

      {mode === 'settle' && earlierSends.map((one) => (
        <EarlierFix key={one.key} send={one} sameStamp={one.stamp === stamp} />
      ))}

      {mode === 'settle' && !settled && !waits && !ahead && (
        <div ref={leaves} role="group" aria-label="Ta décision" className="order-choices">
          <div>
            <button
              ref={firstChoice}
              type="button"
              data-choice="fix"
              aria-expanded={openChoice === 'fix'}
              onKeyDown={noRepeatKey}
              onClick={firstClick((e) => choose('fix', e.currentTarget as HTMLElement))}
            >
              <b>Faire corriger</b> <span>dans une autre version</span>
              {openChoice !== 'fix' && fixText.trim() && <em className="ml-auto not-italic text-[0.78125rem] text-muted-foreground">brouillon</em>}
            </button>
            {openChoice === 'fix' && (
              <div className="order-choice" {...guardChoice}>
                <p className="text-muted-foreground">
                  {offline || scope.disabled
                    ? `${scope.lost ?? 'Hors connexion'} : rien ne peut partir.`
                    : paused
                      ? 'Fleet est en pause : rien ne peut partir.'
                      : !target
                        ? `Impossible d’écrire à ${agentName} depuis cette fenêtre.`
                        : !hasDetail
                          ? 'Attends que le détail de l’objection soit affiché avant d’envoyer.'
                          : later
                            ? `${by} travaille encore : il recevra ta demande à la fin de son tour et préparera une autre version.`
                            : `${by} reçoit ta demande tout de suite et prépare une autre version.`}
                </p>
                <Textarea
                  rows={2}
                  aria-label="Précision pour la correction"
                  placeholder="Ajouter une précision… (facultatif)"
                  readOnly={fixSending}
                  limit={fixLimit}
                  value={fixText}
                  onChange={(e) => {
                    const value = e.currentTarget.value;
                    if (sendKey && fixProblem && !fixSending) setFixSend(sendKey, undefined);
                    fixDraft.set(value ? { text: value, stamp } : null);
                  }}
                  onKeyDown={(e) => {
                    if (launches(e.nativeEvent)) {
                      e.preventDefault();
                      if (!e.repeat && awake && canSend && !fixSending) void sendFix();
                    }
                  }}
                />
                {hasDetail && (
                  <details className="order-preview">
                    <summary>Voir le message complet</summary>
                    <pre>{body}</pre>
                  </details>
                )}
                {fixDraft.refused() && <Unkept />}
                <WaitingLine wait={fixWait} problem={fixProblem} />
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="default"
                    disabled={!canSend || fixSending}
                    wait={fixWait}
                    waiting={fixSending && 'Envoi…'}
                    onClick={firstClick(() => void sendFix())}
                  >
                    {fixLimit.past ? 'Message trop long' : `Envoyer à ${agentName}`}
                  </Button>
                  <Button variant="ghost" disabled={fixSending} onClick={() => choose(null)}>
                    Annuler
                  </Button>
                </div>
              </div>
            )}
          </div>

          <div>
            <button
              type="button"
              data-choice="verify"
              aria-expanded={openChoice === 'verify'}
              onKeyDown={noRepeatKey}
              onClick={firstClick((e) => choose('verify', e.currentTarget as HTMLElement))}
            >
              <b>Faire vérifier</b> <span>par un autre modèle</span>
            </button>
            {openChoice === 'verify' && (
              <div className="order-choice" {...guardChoice}>
                <p className="text-muted-foreground">
                  {!acts.canRetry
                    ? 'Cette version de Fleet ne permet pas de demander une relecture ici.'
                    : 'Lance une relecture de plus, sur la version actuelle, par un autre modèle que celui de son agent.'}
                </p>
                <WaitingLine
                  wait={acts.about === 'retry' ? acts.wait : undefined}
                  problem={acts.about === 'retry' ? acts.problem : undefined}
                />
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="default"
                    atOnce
                    {...retryPress}
                    disabled={!acts.canRetry || retryPress.disabled}
                    onClick={firstClick(
                      () =>
                        void acts
                          .send({ act: 'retry', id: order.id }, 'Fleet demande une relecture de plus. Tu peux aller ailleurs.')
                          .then((ok) => ok && vibrate('confirm')),
                    )}
                  >
                    Faire vérifier
                  </Button>
                  <Button variant="ghost" disabled={acts.waits} onClick={() => choose(null)}>
                    Annuler
                  </Button>
                </div>
              </div>
            )}
          </div>

          <div>
            <button
              type="button"
              data-choice="aside"
              aria-expanded={openChoice === 'aside'}
              onKeyDown={noRepeatKey}
              onClick={firstClick((e) => choose('aside', e.currentTarget as HTMLElement))}
            >
              <b>{off ? 'Accepter cet écart' : 'Écarter l’objection'}</b> <span>et pouvoir fusionner</span>
            </button>
            {openChoice === 'aside' && (
              <div className="order-choice" {...guardChoice}>
                <p className="text-muted-foreground">
                  {off
                    ? 'Cet écart est accepté sur cet appareil seulement, pour cette version et ce tour.'
                    : 'Cette objection est écartée sur cet appareil seulement, pour cette version et ce tour.'}{' '}
                  Fleet ne sort pas cette PR du brouillon tant que l’objection tient. La fusion se fait sur GitHub.
                </p>
                {!hasDetail && <p className="text-muted-foreground">Attends que le détail de l’objection soit affiché avant d’écarter.</p>}
                {recalled && <p className="text-muted-foreground">Attends la fin de la lecture avant d’écarter.</p>}
                <div className="flex flex-wrap gap-2">
                  <Button variant="default" disabled={!canAside} onClick={firstClick(confirmAside)}>
                    {off ? 'Accepter cet écart' : 'Écarter l’objection'}
                  </Button>
                  <Button variant="ghost" onClick={() => choose(null)}>
                    Annuler
                  </Button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}
    </section>
  );
}
