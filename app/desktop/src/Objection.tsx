import { useCallback, useEffect, useEffectEvent, useId, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { Button, useFollowed, type Wait } from '#components/ui/button';
import { Textarea } from '#components/ui/textarea';
import { matches, targetOf } from './AgentDialogue';
import { inSentence, unsent } from './board';
import { hears, isFinished, type Member, type Scope } from './desktop';
import { cachePrefix, composing, exchange, operationId } from './dialogue';
import { draftAt, Unkept } from './draft';
import { isContested, type FullOrder, type OrderRow } from './factory';
import { refusedBeforeSending, type OrderActs } from './FactoryLine';
import { objections, weakens } from './flow';
import { saved } from './kept';
import {
  canSetAside, contradicted, fixBody, forgetsAside, objectionStamp, readAside, withAside, writeAside,
  type AsideMap, type FixDraft,
} from './settle';
import { Answer, Changed, Found, Sigil } from './OrderFlow';
import type { Orders } from './useOrders';
import { until, WaitingLine, whyNot } from './waiting-line';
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

type Choice = 'fix' | 'verify' | 'aside';

const few = (n: number) => (n === 1 ? 'Une objection' : n === 2 ? 'Deux objections' : `${n} objections`);

interface Props {
  scope: Scope;
  order: OrderRow;
  /** Full reading of the same version as `order`, or undefined while loading / stale. */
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

  const stamp = objectionStamp(order);
  const [picked, pick] = useState<{ stamp: string; value: Choice | null }>({ stamp, value: null });
  if (picked.stamp !== stamp) pick({ stamp, value: null });

  const aside = asideOf(scope);
  const asideMap = aside.use();
  const isSetAside = !!order.setAside && asideMap[order.id] === stamp;
  const fixDraft = fixDraftAt(scope, order.id);
  const draft = fixDraft.use();
  const fixSent = draft?.sent && draft.stamp === stamp ? (draft.queued ?? 'now') : undefined;
  const verifyAccepted = acts.about === 'retry' && acts.waits && !acts.wait?.since;

  /** Forget an old fix receipt once the order moves to another version or round. */
  useEffect(() => {
    if (draft?.sent && draft.stamp && draft.stamp !== stamp) fixDraft.set(null);
  }, [draft?.sent, draft?.stamp, stamp, fixDraft]);

  /** Keep focus from dropping to `document.body` if the card or its active choices leave while focused. */
  const leave = useEffectEvent(onLeave);
  const leaves = useCallback(
    (el: HTMLElement | null) => () => {
      if (el?.contains(document.activeElement)) queueMicrotask(() => document.activeElement === document.body && leave());
    },
    [],
  );

  const [fixSending, followFix] = useFollowed();
  const [fixWait, setFixWait] = useState<Wait>();
  const [fixProblem, failFix] = useState('');

  const off = contradicted(order);
  const contested = full ? full.reviews.filter(({ axis }) => full.evidence.some((piece) => piece.name === `review.${axis}` && isContested(piece))) : [];
  const heads = [...new Set(contested.map(({ head }) => head))];
  const weakTests = weakens((order.pr?.weakened ?? []).filter((what) => !what.endsWith(' (CI)')));
  const count = objections(order) || contested.length || 1;
  const roundNum = Math.max(0, ...contested.map(({ round }) => round ?? 0)) || undefined;

  const settled = mode === 'settle' ? (isSetAside ? 'aside' : fixSent ? 'fix' : verifyAccepted ? 'verify' : undefined) : undefined;
  const retryActive = acts.about === 'retry' && (acts.waits || !!acts.problem);
  const openChoice: Choice | null = mode === 'settle' && !settled && !waits && !ahead ? (retryActive ? 'verify' : picked.value) : null;

  const target =
    scope.board.desktop.agentSend && member?.generation && !isFinished(member) && hears(member)
      ? targetOf(scope, { memberId: member.id, generation: member.generation, privateRoot: member.privateRoot ?? null })
      : null;
  const paused = scope.board.paused || scope.disabled;
  const later = member?.pane?.state === 'working' && member.pane.harness.toLowerCase() !== 'claude';
  const agentName = by === 'Son agent' ? 'son agent' : by;

  const fixText = draft && !draft.sent ? draft.text : '';
  const body = fixBody(contested, fixText);
  const fixLimit = limited(body, { bytes: 8192 });
  const canSend = !!target && !offline && !recalled && !paused && !fixLimit.past;
  const canAside = canSetAside(order) && !!full && !recalled && !waits && !ahead;

  const choose = (next: Choice | null) => {
    if (next !== 'verify' && acts.about === 'retry' && acts.problem) acts.forget();
    if (next !== 'fix') failFix('');
    pick({ stamp, value: openChoice === next ? null : next });
  };

  async function sendFix() {
    if (!target || !canSend || fixSending) return;
    failFix('');
    const current = fixDraft.get();
    const same = current && !current.sent && current.operation && current.stamp === stamp && current.text === fixText;
    const operation = same ? current.operation! : operationId();
    fixDraft.set({ text: fixText, operation, stamp });
    const request = { target, epoch: scope.board.desktop.feed.cursor.epoch, operation };
    try {
      const { message } = await until(exchange(scope, 'agent-message', { ...request, message: body }), {
        says: 'Fleet transmet ta demande à l’agent. Tu peux aller ailleurs.',
        told: setFixWait,
        certain: refusedBeforeSending,
        async receipt() {
          const found = await exchange(scope, 'agent-message', request);
          return found.message ? found : undefined;
        },
      });
      if (!message || !matches(target, message) || message.operation !== operation || message.message !== body) throw new Error();
      const queued = member?.pane?.state === 'working' && member.pane.harness.toLowerCase() !== 'claude' ? 'later' : 'now';
      flushSync(() => {
        fixDraft.set({ text: '', operation, stamp, sent: true, queued });
        pick({ stamp, value: null });
      });
      onSent();
      undoRef.current?.focus({ preventScroll: true });
    } catch (error) {
      failFix(unsent(error) ?? `Pas parti : ${inSentence(whyNot(error))}. Ton message reste ici.`);
    } finally {
      setFixWait(undefined);
    }
  }

  function confirmAside() {
    if (!canAside) return;
    flushSync(() => {
      aside.set(order);
      pick({ stamp, value: null });
    });
    afterAside();
  }

  function undo() {
    flushSync(() => {
      if (isSetAside) aside.clear(order.id);
      if (fixSent) fixDraft.set(null);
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
      ? `${few(count)}${roundNum ? `, du tour ${roundNum}` : ''}`
      : settled
        ? count > 1
          ? 'Objections tranchées'
          : 'Objection tranchée'
        : `${few(count)} à trancher`;

  const retryPress = acts.during('retry', 'Demande…');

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
    >
      <h3 id={titleId}>{heading}</h3>

      {off && contradictedTexts && (
        <StatusLabel as="p" tone="destructive" className="m-0">
          Contraire à ta demande : {contradictedTexts}.
        </StatusLabel>
      )}

      {contested.length > 0 ? (
        contested.map((one) => <Found key={one.axis} {...one} notReviewed={null} refused pr={full?.pr} inCard />)
      ) : !full ? (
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

      {mode === 'settle' && contested.length > 0 && full?.answer && <Answer text={full.answer} by={by} />}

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

      {mode === 'settle' && !settled && !waits && !ahead && (
        <div ref={leaves} role="group" aria-label="Ta décision" className="order-choices">
          <div>
            <button
              ref={firstChoice}
              type="button"
              data-choice="fix"
              aria-expanded={openChoice === 'fix'}
              onClick={() => choose('fix')}
            >
              <b>Faire corriger</b> <span>dans une autre version</span>
              {openChoice !== 'fix' && fixText.trim() && <em className="ml-auto not-italic text-[0.78125rem] text-muted-foreground">brouillon</em>}
            </button>
            {openChoice === 'fix' && (
              <div className="order-choice">
                <p className="text-muted-foreground">
                  {offline || scope.disabled
                    ? `${scope.lost ?? 'Hors connexion'} : rien ne peut partir.`
                    : paused
                      ? 'Fleet est en pause : rien ne peut partir.'
                      : !target
                        ? `Impossible d’écrire à ${agentName} depuis cette fenêtre.`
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
                    fixDraft.set(value ? { text: value, stamp } : null);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !composing(e.nativeEvent)) {
                      e.preventDefault();
                      if (canSend && !fixSending) void followFix(sendFix());
                    }
                  }}
                />
                {fixDraft.refused() && <Unkept />}
                <WaitingLine wait={fixWait} problem={fixProblem} />
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="default"
                    disabled={!canSend || fixSending}
                    wait={fixWait}
                    waiting={fixSending && 'Envoi…'}
                    onClick={() => void followFix(sendFix())}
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
              onClick={() => choose('verify')}
            >
              <b>Faire vérifier</b> <span>par un autre modèle</span>
            </button>
            {openChoice === 'verify' && (
              <div className="order-choice">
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
                    onClick={() => void acts.send({ act: 'retry', id: order.id }, 'Fleet demande une relecture de plus. Tu peux aller ailleurs.')}
                  >
                    Faire vérifier
                  </Button>
                  <Button
                    variant="ghost"
                    disabled={acts.waits}
                    onClick={() => {
                      if (acts.about === 'retry' && acts.problem) acts.forget();
                      choose(null);
                    }}
                  >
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
              onClick={() => choose('aside')}
            >
              <b>{off ? 'Accepter cet écart' : 'Écarter l’objection'}</b> <span>et pouvoir fusionner</span>
            </button>
            {openChoice === 'aside' && (
              <div className="order-choice">
                <p className="text-muted-foreground">
                  {off
                    ? 'Cet écart est accepté sur cet appareil seulement, pour cette version et ce tour. La fusion sur GitHub devient accessible ici ; Fleet ne le considère pas levé avant ta fusion.'
                    : 'Cette objection est écartée sur cet appareil seulement, pour cette version et ce tour. La fusion sur GitHub devient accessible ici ; Fleet ne la considère pas levée avant ta fusion.'}
                </p>
                <p className="text-muted-foreground">
                  Si la PR est encore en brouillon sur GitHub, passe-la prête avant de fusionner.
                </p>
                {!full && <p className="text-muted-foreground">Attends que le détail de l’objection soit affiché avant d’écarter.</p>}
                {recalled && <p className="text-muted-foreground">Attends la fin de la lecture avant d’écarter.</p>}
                <div className="flex flex-wrap gap-2">
                  <Button variant="default" disabled={!canAside} onClick={confirmAside}>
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
