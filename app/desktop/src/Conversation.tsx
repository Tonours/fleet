import { Reply } from './Markdown';
import { missionTitle } from './Titles';
import { ArrowUp, Brain, Check, CircleAlert, Loader2, MessageCircle, Terminal, X } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import { cn } from '#lib/utils';
import {
  cachePrefix,
  clearDrafts,
  exchange,
  operationId,
  type Change,
  type LiveStep,
  type Message,
  type Page,
  type Subject,
  type Watch,
} from './dialogue';
import { dateLabel, momentLabel } from './board';
import { linearTicket } from './planning';
import type { Scope } from './desktop';
import { Followup } from './Followup';

export type ChatReference = { label: string; canonical: string };

type Props = {
  inspect?: import('./proofs').ReviewResult;
  consult?: import('./proofs').ReviewResult;
  clearDecisions: () => void;
  scope: Scope;
  subject?: Subject;
  /** Sending is the main filled CTA only when no actionable decision is pinned above it (ADR 0046). */
  main: boolean;
  open: (topic?: Subject) => void;
  /** The palette led here: show a pending message without checking it, until a person asks. */
  deferred: boolean;
  settle: () => void;
  /** What stands between the tracking and the messages. It knows which conversations are already listed. */
  around: (listed: string[]) => ReactNode;
  /** Import a Linear ticket as a mission. The message stays where it is. */
  take?: (ticket: string) => void;
  /** Optional PR / review / escalation reference attached from another surface. */
  reference?: ChatReference | null;
  onClearReference?: () => void;
  /** Unified Chief-of-Staff home mode: hides legacy mission history noise. */
  chiefHome?: boolean;
};

const said = 'm-0 text-[0.9375rem]/[1.65] whitespace-pre-wrap text-foreground';

/** T3 Code–style live thinking & tool execution steps timeline. */
function TurnSteps({ steps, active }: { steps: LiveStep[]; active: boolean }) {
  if (!steps.length) return null;
  const rows = (
    <div data-part="turn-steps" className="space-y-1.5 py-1">
      {steps.map((step) => {
        const isThinking = step.kind === 'thinking';
        const isRunning = step.status === 'running';
        const isError = step.status === 'error';
        return (
          <div
            key={step.id}
            data-step-kind={step.kind}
            data-step-status={step.status}
            className="rounded-lg border border-border/80 bg-surface-subtle/60 px-3 py-2 text-xs"
          >
            <div className="flex items-center gap-2 text-muted-foreground">
              {isRunning ? (
                <Loader2 aria-hidden className="size-3.5 shrink-0 animate-spin text-foreground" />
              ) : isError ? (
                <CircleAlert aria-hidden className="size-3.5 shrink-0 text-destructive" />
              ) : isThinking ? (
                <Brain aria-hidden className="size-3.5 shrink-0" />
              ) : (
                <Check aria-hidden className="size-3.5 shrink-0 text-success" />
              )}
              {!isThinking && !isRunning && <Terminal aria-hidden className="size-3 shrink-0 opacity-70" />}
              <span
                className={cn(
                  'min-w-0 truncate',
                  isThinking ? 'font-medium text-foreground' : 'font-mono text-[0.75rem] text-foreground',
                )}
              >
                {isThinking && isRunning ? 'Réflexion en cours…' : step.title}
              </span>
            </div>
            {step.detail && (
              <p
                className={cn(
                  'mt-1.5 mb-0 max-h-40 overflow-y-auto whitespace-pre-wrap wrap-anywhere text-[0.75rem]/5 text-muted-foreground',
                  !isThinking && 'font-mono text-[0.6875rem]/4',
                )}
              >
                {step.detail}
              </p>
            )}
          </div>
        );
      })}
    </div>
  );
  if (active) return <div className="mb-3">{rows}</div>;
  const tools = steps.filter((s) => s.kind === 'tool').length;
  const thoughts = steps.filter((s) => s.kind === 'thinking').length;
  const parts = [
    thoughts > 0 && `${thoughts} réflexion${thoughts > 1 ? 's' : ''}`,
    tools > 0 && `${tools} action${tools > 1 ? 's' : ''}`,
  ].filter(Boolean);
  return (
    <div className="mb-2.5">
      <Disclosure
        className="border-0 py-0 text-xs text-muted-foreground"
        summary={`Étapes · ${parts.join(' · ') || `${steps.length}`}`}
      >
        {rows}
      </Disclosure>
    </div>
  );
}

function WatchLine({
  item,
  at,
  stop,
  busy,
  quiet,
}: {
  item: Watch;
  at: string;
  quiet: boolean;
  stop: () => void;
  busy: boolean;
}) {
  const trouble =
    item.state === 'missing'
      ? 'Suivi à vérifier · Mission introuvable dans Fleet'
      : item.state === 'failed'
        ? 'Suivi à vérifier · Mission en échec'
        : undefined;
  return (
    <article className="mb-4">
      <div className="flex flex-wrap items-baseline justify-between gap-x-5 gap-y-1">
        <h3>{missionTitle(item.label)}</h3>
        <AlertDialog
          trigger={
            <Button variant="outline" disabled={busy}>
              Arrêter le suivi
            </Button>
          }
          title={`Arrêter le suivi de « ${item.label} » ?`}
          action="Arrêter le suivi"
          disabled={busy}
          confirm={stop}
        >
          <p>
            Fleet ne vérifiera plus la fin de cette mission et ne te la signalera plus.
            {item.deadline != null && ' Son échéance et son alerte sont aussi abandonnées.'}
          </p>
          <p className="mt-2">La mission continue. Aucun suivi ne reprend tout seul.</p>
        </AlertDialog>
      </div>
      <StatusLabel as="p" tone={trouble && 'warning'}>
        {trouble ??
          (item.state === 'complete'
            ? 'Mission terminée'
            : 'Je vérifie la fin de la mission et je la signale ici.')}
      </StatusLabel>
      <p>
        Dernière vérification <time>{dateLabel(item.checked, at)}</time>
        {trouble && (
          <>
            {' '}
            · Dernier succès <time>{dateLabel(item.success, at)}</time>
          </>
        )}
      </p>
      {item.deadline != null && (
        <p>
          Échéance <time>{dateLabel(item.deadline, at)}</time> · {item.source} · {item.action}
        </p>
      )}
      {item.deadline != null &&
        item.state === 'active' &&
        !item.alert &&
        (item.checked > item.deadline || Date.parse(at) > item.deadline ? (
          <p>Échéance dépassée</p>
        ) : (
          !quiet && <p>Alerte inactive · Active le silence coordonné dans « Avec Fleet ».</p>
        ))}
      {item.alert && <p>{item.alert === 'sent' ? 'Alerte transmise' : 'Envoi de l’alerte à vérifier'}</p>}
    </article>
  );
}

function Tracking({
  inspect,
  consult,
  page,
  at,
  disabled,
  change,
}: {
  inspect?: Props['inspect'];
  consult?: Props['consult'];
  page: Page;
  at: string;
  disabled: boolean;
  change: (c: Change) => void;
}) {
  const [dated, setDated] = useState(false);
  const [due, setDue] = useState('');
  const global = page.id === 'global';
  const watches = page.watches.filter((w) => global || w.conversation === page.id);
  function start(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const data = new FormData(e.currentTarget);
    if (!page.root) return;
    change({
      kind: 'start',
      conversation: page.id,
      thread: page.root,
      deadline: dated ? Date.parse(String(data.get('deadline'))) : null,
      source: dated ? String(data.get('source')).trim() : null,
      action: dated ? String(data.get('action')).trim() : null,
    });
  }
  if (!global && !page.root && !watches.length) return null;
  const doubtful =
    watches.some((w) => w.state === 'missing' || w.state === 'failed') ||
    (global && page.reviews?.some((w) => ['unavailable', 'stalled', 'unknown'].includes(w.phase)));
  return (
    <Disclosure
      data-part="tracking"
      className="mb-1 border-0"
      summary={
        <>
          {global
            ? 'Ce que je suis pour toi'
            : watches.length
              ? 'Suivi de la mission'
              : 'Suivre cette mission'}
          {doubtful && (
            <>
              {' '}
              · <StatusLabel tone="warning">Suivi à vérifier</StatusLabel>
            </>
          )}
        </>
      }
    >
      {watches.map((item) => (
        <WatchLine
          key={item.conversation}
          item={item}
          at={at}
          quiet={page.quiet}
          stop={() => change({ kind: 'stop', conversation: item.conversation })}
          busy={disabled}
        />
      ))}
      {global && (
        <>
          {page.reviews?.map((w) => (
            <Followup key={w.request} watch={w} at={at} inspect={inspect} consult={consult} />
          ))}
          {!watches.length && !page.reviews?.length && <p>Aucun suivi en cours.</p>}
          {/* A setting for every watch: a rule keeps it apart from the last one listed. */}
          <section data-part="silence" aria-label="Alertes" className="border-t border-border pt-3.5">
            <label className="block">
              <input
                type="checkbox"
                className="mr-1 accent-foreground"
                checked={page.quiet}
                disabled={disabled}
                onChange={() => change({ kind: 'policy', quiet: !page.quiet })}
              />{' '}
              Silence coordonné avec Herdr et Slack
            </label>
            <p>
              Active-le après mise à jour du mod Herdr. Les alertes d’exploitation restent actives. En le
              désactivant, tu peux recevoir les demandes encore ouvertes.
            </p>
          </section>
        </>
      )}
      {!global && !watches.length && (
        <form onSubmit={start} className="[&_label]:my-3 [&_label]:block">
          <p>
            Je vérifie la fin de cette mission. Tu retrouveras le résultat dans « Ce que je suis pour toi ».
          </p>
          <label>
            <input
              type="checkbox"
              className="mr-1 accent-foreground"
              checked={dated}
              onChange={(e) => setDated(e.target.checked)}
            />{' '}
            Ajouter une échéance
          </label>
          {dated && (
            <>
              <label>
                Échéance locale
                <Input
                  className="mt-1"
                  name="deadline"
                  type="datetime-local"
                  required
                  aria-describedby="deadline-echo"
                  onChange={(e) => setDue(e.target.value)}
                />
              </label>
              <p id="deadline-echo" data-part="deadline" aria-live="polite">
                {momentLabel(due)}
              </p>
              <label>
                Source de l’échéance
                <Input
                  className="mt-1"
                  name="source"
                  placeholder="Ticket ou décision produit"
                  required
                  maxLength={100}
                />
              </label>
              <label>
                Action utile en cas de blocage
                <Input className="mt-1" name="action" required maxLength={100} />
              </label>
              <p>
                {page.quiet
                  ? 'Une seule alerte si cette mission est bloquée dans la dernière heure.'
                  : 'Active le silence coordonné dans Avec Fleet pour recevoir l’alerte de risque.'}
              </p>
            </>
          )}
          <Button type="submit" variant="outline" disabled={disabled}>
            Activer le suivi
          </Button>
        </form>
      )}
    </Disclosure>
  );
}

export function Conversation({
  inspect,
  consult,
  scope,
  subject,
  main,
  open,
  clearDecisions,
  deferred,
  settle,
  around,
  take,
  reference,
  onClearReference,
  chiefHome,
}: Props) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const prefix = cachePrefix(scope);
  const [page, setPage] = useState<Page & { loadedBefore?: number }>();
  const id = useRef<string | undefined>(subject?.saved ?? (!subject ? 'global' : undefined));
  const [offset, setOffset] = useState(0);
  const [before, setBefore] = useState<number[]>([]);
  const [revision, reload] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [draft, setDraft] = useState('');
  const [uncertain, setUncertain] = useState(false);
  const [feedback, setFeedback] = useState('');
  const [notRecorded, setNotRecorded] = useState(false);
  const transcript = useRef<HTMLDivElement>(null);
  const composerInput = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (reference) composerInput.current?.focus({ preventScroll: true });
  }, [reference]);
  const scroller = () => transcript.current?.closest('main') ?? undefined;
  const [storageIssue, setStorageIssue] = useState(false);
  const alive = useRef(true);
  const sequence = useRef(0);
  const loading = useRef(false);
  const paused = scope.board.paused;
  const disabled = scope.disabled || paused || busy;
  const last = page?.turns.at(-1);
  // Reveal the latest response on entry and after sending. Never move a reader who scrolled up.
  // The answer is measured just before the page changes: a panel can grow above without a scroll.
  const follow = useRef(false);
  const sent = useRef(false);
  const justSent = useRef(false);
  // The message at the top of the view, held in place when the oldest one leaves the page.
  const held = useRef<{ el: Element; top: number }>(undefined);
  useLayoutEffect(() => {
    const el = scroller();
    if (el && follow.current && !before.length) {
      // Avoid clipping the space title on entry when the last turn already fits above the composer.
      const lastTurn = transcript.current?.lastElementChild;
      const composerEl = el.querySelector<HTMLElement>('[data-part=composer]');
      const composerHeight = composerEl ? composerEl.getBoundingClientRect().height : 120;
      const alreadyVisible =
        !justSent.current &&
        el.scrollTop === 0 &&
        (!lastTurn ||
          lastTurn.getBoundingClientRect().bottom <= el.getBoundingClientRect().bottom - composerHeight - 8);
      if (!alreadyVisible) el.scrollTop = el.scrollHeight;
    } else if (el && held.current?.el.isConnected)
      el.scrollTop += held.current.el.getBoundingClientRect().top - held.current.top;
    follow.current = false;
    justSent.current = false;
    held.current = undefined;
  }, [last?.seq, last?.state, before]);
  useEffect(
    () => () => {
      alive.current = false;
    },
    [],
  );
  function issue(reason: unknown) {
    if (reason === 'refused') return;
    setError(
      reason === 'rejected'
        ? 'Demande refusée ou état modifié. Vérifie les informations avant de réessayer.'
        : 'Lecture à vérifier. Les données affichées peuvent être anciennes.',
    );
  }
  function save(value: string) {
    setDraft(value);
    try {
      if (value) localStorage.setItem(prefix + id.current + ':draft', value);
      else localStorage.removeItem(prefix + id.current + ':draft');
      setStorageIssue(false);
    } catch {
      setStorageIssue(true);
    }
  }

  useEffect(() => {
    if (scope.disabled || busy || (!id.current && paused)) return;
    const n = ++sequence.current;
    const active = () => alive.current && sequence.current === n;
    async function load() {
      const data = await exchange(scope, 'conversation', {
        epoch,
        conversation: id.current,
        open:
          !id.current && subject
            ? { key: subject.id, thread: subject.thread, root: subject.root }
            : undefined,
        before: before.at(-1),
        offset,
      });
      if (!active()) return;
      if (id.current && data.id !== id.current) throw 'invalid';
      id.current = data.id;
      const key = prefix + data.id;
      const el = scroller();
      const next = data.turns.at(-1);
      if (next?.seq !== last?.seq || next?.state !== last?.state) {
        const end = !!el && el.scrollHeight - el.scrollTop - el.clientHeight < 48;
        justSent.current = sent.current;
        follow.current = page?.turns.length ? sent.current || end : main;
        sent.current = false;
        const view = el?.getBoundingClientRect().top ?? 0;
        const top = [...(transcript.current?.children ?? [])].find(
          (x) => x.getBoundingClientRect().bottom > view,
        );
        held.current = top && { el: top, top: top.getBoundingClientRect().top };
      }
      setPage({ ...data, loadedBefore: before.at(-1) });
      setError('');
      let pending: string | null;
      try {
        if (!page) setDraft(localStorage.getItem(key + ':draft') ?? '');
        pending = localStorage.getItem(key + ':pending');
      } catch {
        setStorageIssue(true);
        return;
      }
      // A late rejection can clear the receipt after this view has reopened.
      if (!pending) {
        setUncertain(false);
        setNotRecorded(false);
        return;
      }
      setUncertain(true);
      if (deferred) return;
      const request = JSON.parse(pending) as Message;
      const { turn } = await exchange(scope, 'operation', { epoch, operation: request.operation });
      if (!active()) return;
      if (!turn) {
        setNotRecorded(true);
        return;
      }
      if (
        turn.operation !== request.operation ||
        turn.conversation !== data.id ||
        turn.message !== request.message ||
        turn.previous !== request.previous
      )
        throw 'invalid';
      if (localStorage.getItem(key + ':pending') !== pending) return;
      localStorage.removeItem(key + ':pending');
      const savedDraft = localStorage.getItem(key + ':draft');
      if (savedDraft && (savedDraft === request.message || request.message.endsWith('\n\n' + savedDraft))) {
        save('');
        onClearReference?.();
      }
      setUncertain(false);
    }
    loading.current = true;
    load()
      .catch((reason) => {
        if (active()) issue(reason);
      })
      .finally(() => {
        if (active()) loading.current = false;
      });
    return () => {
      loading.current = false;
      sequence.current++;
    };
  }, [revision, offset, before, scope.disabled, busy, paused, deferred]);

  // A slow operation lookup must finish even when snapshots arrive faster.
  useEffect(() => {
    if (!loading.current && !scope.disabled && !busy) reload((n) => n + 1);
  }, [scope.board.at]);

  const isPending = page?.turns.at(-1)?.state === 'pending';
  // Stream live thinking/tool steps and partial text while a turn is running.
  useEffect(() => {
    if (!isPending || scope.disabled || busy || paused) return;
    const timer = window.setInterval(() => {
      if (!loading.current) reload((n) => n + 1);
    }, 350);
    return () => window.clearInterval(timer);
  }, [isPending, scope.disabled, busy, paused]);

  async function send() {
    if (
      !page ||
      disabled ||
      uncertain ||
      !draft.trim() ||
      !page.available ||
      before.length ||
      page.loadedBefore !== undefined ||
      page.turns.at(-1)?.state === 'pending'
    )
      return;
    const body = reference ? `Réf : ${reference.canonical}\n\n${draft}` : draft;
    if (new TextEncoder().encode(body).length > 8192) {
      setFeedback('Message trop long. Limite de 8 Kio.');
      return;
    }
    setFeedback('');
    setNotRecorded(false);
    const message: Message = {
      epoch,
      operation: operationId(),
      conversation: page.id,
      message: body,
      previous: page.turns.at(-1)?.seq ?? 0,
    };
    const key = prefix + page.id;
    try {
      localStorage.setItem(key + ':pending', JSON.stringify(message));
    } catch {
      setStorageIssue(true);
      return;
    }
    sent.current = true;
    sequence.current++;
    setBusy(true);
    try {
      const { turn } = await exchange(scope, 'message', message);
      if (
        !turn ||
        turn.operation !== message.operation ||
        turn.conversation !== page.id ||
        turn.message !== message.message ||
        turn.previous !== message.previous
      )
        throw 'invalid';
      if (!alive.current) return;
      if (localStorage.getItem(key + ':pending') === JSON.stringify(message)) {
        localStorage.removeItem(key + ':pending');
        if (localStorage.getItem(key + ':draft') === draft) save('');
        else setDraft(localStorage.getItem(key + ':draft') ?? '');
        onClearReference?.();
      }
      reload((n) => n + 1);
    } catch (reason) {
      sent.current = false;
      if (reason === 'rejected' || reason === 'refused') {
        if (localStorage.getItem(key + ':pending') === JSON.stringify(message))
          localStorage.removeItem(key + ':pending');
        if (alive.current && reason === 'rejected')
          setFeedback('Envoi refusé. Vérifie la dernière réponse avant de réessayer.');
      } else if (alive.current) setUncertain(true);
    } finally {
      if (alive.current) setBusy(false);
    }
  }
  async function change(input: Change) {
    if (disabled) return;
    setFeedback('');
    sequence.current++;
    setBusy(true);
    try {
      const data = await exchange(scope, 'watch', { epoch, change: input });
      if (alive.current) setPage((p) => p && { ...p, ...data });
    } catch (reason) {
      if (!alive.current || reason === 'refused') return;
      setFeedback(
        reason === 'rejected'
          ? 'Suivi refusé. Vérifie la mission et l’échéance.'
          : 'Modification à vérifier. Relis le suivi avant de réessayer.',
      );
    } finally {
      if (alive.current) setBusy(false);
    }
  }
  function history(id: string, label: string) {
    open({ id, label, saved: id });
  }

  const [desktop, setDesktop] = useState(() =>
    typeof matchMedia === 'function' ? matchMedia('(min-width: 64rem)').matches : false,
  );
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const mq = matchMedia('(min-width: 64rem)');
    const sync = () => setDesktop(mq.matches);
    sync();
    mq.addEventListener('change', sync);
    return () => mq.removeEventListener('change', sync);
  }, []);
  const paging = page?.loadedBefore !== before.at(-1);
  const waiting = page?.turns.at(-1)?.state === 'pending';
  const ticket = take && !uncertain && !busy ? linearTicket(draft) : undefined;
  return (
    <div className="mt-4 flex flex-1 flex-col">
      <div>
      {error && (
        <StatusLabel as="p" tone="warning" role="alert">
          {error}{' '}
          <Button variant="outline" onClick={() => reload((v) => v + 1)}>
            Recharger
          </Button>
        </StatusLabel>
      )}
      {storageIssue && (
        <StatusLabel as="p" tone="warning" role="alert">
          Stockage local indisponible. Le brouillon ne sera pas conservé.
        </StatusLabel>
      )}
      {!page && !error && (
        <p>{disabled ? 'Dialogue indisponible pour le moment.' : 'Lecture de la conversation…'}</p>
      )}
      {page && (
        <>
          {subject && (!desktop || scope.board.desktop.missions.length === 0) && (
            <Button variant="link" className="mr-3 px-0" onClick={() => open()}>
              Conversation générale
            </Button>
          )}
          {page.parent && (
            <Button
              variant="link"
              className="mr-3 px-0"
              onClick={() => history(page.parent!, 'Conversation du coordinateur')}
            >
              Conversation du coordinateur
            </Button>
          )}
          {(!chiefHome || page.watches.length > 0 || (page.reviews?.length ?? 0) > 0) && (
            <Tracking
              inspect={inspect}
              consult={consult}
              page={page}
              at={scope.board.at}
              disabled={disabled}
              change={change}
            />
          )}
          {!subject && !chiefHome && (
            <Disclosure className="border-0" summary="Historique des missions">
              {!page.index.length && <p>Aucune conversation de mission.</p>}
              {page.index.map((item) => (
                <Button key={item.id} variant="ghost" size="row" onClick={() => history(item.id, item.label)}>
                  {missionTitle(item.label)}
                </Button>
              ))}
              {offset > 0 && (
                <Button variant="ghost" onClick={() => setOffset((n) => n - 20)}>
                  Précédentes
                </Button>
              )}
              {page.moreIndex && (
                <Button variant="ghost" onClick={() => setOffset((n) => n + 20)}>
                  Suivantes
                </Button>
              )}
              <AlertDialog
                trigger={
                  <Button variant="outline" className="mt-2" disabled={busy}>
                    Effacer les brouillons de ce poste pour cette instance
                  </Button>
                }
                title="Effacer les brouillons ?"
                action="Effacer les brouillons"
                confirm={() => {
                  clearDecisions();
                  clearDrafts(scope);
                  save('');
                }}
              >
                <p>
                  Pour la source « {scope.target === 'local' ? 'Ce poste' : scope.target} » et son instance
                  actuelle, tu perds définitivement :
                </p>
                <ul className="my-2 list-disc pl-5">
                  <li>messages à Fleet</li>
                  {scope.board.desktop.agentDialogue && <li>messages privés aux agents</li>}
                  <li>réponses aux décisions</li>
                  <li>idée de mission Linear</li>
                  <li>vérifications et corrections de PR</li>
                  <li>messages de demande de review</li>
                </ul>
                <p>
                  Les saisies en cours du panneau Missions seront aussi perdues. Les envois à vérifier restent
                  consultables.
                </p>
              </AlertDialog>
            </Disclosure>
          )}
        </>
      )}
      {around(subject ? [] : (page?.index.map((item) => item.label) ?? []))}
      </div>
      {page && (
        <>
          {page.more && (
            <Button
              variant="link"
              className="self-start px-0"
              aria-disabled={paging}
              onClick={() => {
                if (!paging) setBefore((v) => [...v, page.turns[0].seq]);
              }}
            >
              Messages précédents
            </Button>
          )}
          <div data-part="transcript" ref={transcript} aria-live="polite" className="flex-1 pt-4 pb-6">
            {page.turns.map((t) => (
              <article key={t.operation} data-part="message" className="mt-6 first:mt-2">
                <div className="relative ml-auto w-fit max-w-[88%] rounded-[14px_14px_3px_14px] bg-secondary px-4.5 py-3">
                  <h3 className="sr-only">Toi</h3>
                  <p className={said}>{t.message}</p>
                  <time className="mt-1 block text-right text-xs text-muted-foreground">
                    {' '}
                    {dateLabel(t.sent, scope.board.at)}
                  </time>
                </div>
                <div className="mt-6">
                  <h3 className="mb-2 flex items-center gap-2 text-sm font-semibold text-foreground">
                    <span
                      aria-hidden
                      className="inline-flex size-5 items-center justify-center rounded-[5px] bg-secondary font-mono text-[11px] font-bold tracking-tight text-foreground"
                    >
                      f_
                    </span>
                    <span>Fleet</span>
                    {t.finished && (
                      <time className="text-xs font-normal text-muted-foreground">
                        {dateLabel(t.finished, scope.board.at)}
                      </time>
                    )}
                  </h3>
                  {t.state === 'answered' ? (
                    <>
                      {t.steps && t.steps.length > 0 && <TurnSteps steps={t.steps} active={false} />}
                      <Reply body={t.reply ?? ''} />
                    </>
                  ) : t.state === 'pending' ? (
                    <>
                      {t.live?.steps && t.live.steps.length > 0 && (
                        <TurnSteps steps={t.live.steps} active />
                      )}
                      {t.live?.text ? (
                        <Reply body={t.live.text} />
                      ) : (
                        <p className={cn(said, 'mt-1.5 flex items-center gap-2 text-muted-foreground')}>
                          <Loader2 aria-hidden className="size-3.5 animate-spin" />
                          <span>
                            {t.live?.steps?.length
                              ? 'Fleet exécute…'
                              : scope.board.desktop.chiefActions
                                ? 'Fleet examine la situation…'
                                : 'Je regarde…'}
                          </span>
                        </p>
                      )}
                    </>
                  ) : (
                    <p className={cn(said, 'mt-1.5 text-muted-foreground')}>
                      {t.state === 'interrupted'
                        ? 'Réponse interrompue au redémarrage.'
                        : 'Fleet n’a pas pu répondre.'}
                    </p>
                  )}
                </div>
              </article>
            ))}
          </div>
          {before.length > 0 ? (
            <Button variant="outline" onClick={() => setBefore((v) => v.slice(0, -1))}>
              Messages suivants
            </Button>
          ) : paging ? null : (
            // Always in reach: it stays at the bottom of the window unless the window is too short for it.
            <div
              data-part="composer"
              className={cn('mt-auto bg-background pt-3 pb-5', main && 'bottom-0 z-10 [@media(min-height:30rem)]:sticky')}
            >
              {feedback && (
                <StatusLabel as="p" tone="warning" role="alert">
                  {feedback}
                </StatusLabel>
              )}
              <form
                className="rounded-[14px] border border-input bg-background px-4 pt-3 pb-2.5 shadow-[0_1px_3px_rgb(var(--shadow-color)/0.06)] has-[textarea:focus-visible]:outline-2 has-[textarea:focus-visible]:outline-offset-2 has-[textarea:focus-visible]:outline-ring"
                onSubmit={(e) => {
                  e.preventDefault();
                  void send();
                }}
              >
                {reference && (
                  <div
                    data-part="reference-chip"
                    className="mb-2 inline-flex max-w-full items-center gap-1.5 rounded-md border border-border bg-surface-subtle px-2.5 py-1 text-xs text-foreground"
                  >
                    <span className="truncate font-medium">Réf · {reference.label}</span>
                    {onClearReference && (
                      <button
                        type="button"
                        aria-label="Retirer la référence"
                        onClick={onClearReference}
                        className="inline-flex size-4 shrink-0 items-center justify-center rounded text-muted-foreground hover:bg-secondary hover:text-foreground"
                      >
                        <X aria-hidden className="size-3" />
                      </button>
                    )}
                  </div>
                )}
                <textarea
                  ref={composerInput}
                  className="block max-h-[30vh] min-h-11 w-full resize-y border-0 bg-transparent p-0 text-[0.9375rem]/6 text-foreground outline-none placeholder:text-muted-foreground placeholder:opacity-100"
                  aria-label="Message à Fleet"
                  aria-keyshortcuts="Enter Control+Enter Meta+Enter"
                  placeholder={
                    reference
                      ? `Demander à Fleet à propos de ${reference.label}…`
                      : subject
                        ? 'Parler de cette mission…'
                        : 'Parler au Chief of Staff…'
                  }
                  rows={2}
                  readOnly={busy || uncertain}
                  value={draft}
                  onChange={(e) => save(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && !e.shiftKey && !e.altKey && !e.nativeEvent.isComposing) {
                      e.preventDefault();
                      void send();
                    }
                  }}
                />
                <div className="mt-2 flex flex-wrap items-center gap-2 pt-1">
                  <small className="flex flex-[1_1_12rem] items-center gap-1.5 text-xs text-muted-foreground">
                    <MessageCircle aria-hidden className="size-3.5 shrink-0" />
                    <span>
                      {page.available
                        ? (chiefHome
                            ? scope.board.desktop.chiefActions
                              ? 'Chief of Staff · actions techniques actives'
                              : 'Chief of Staff · conseil'
                            : subject
                              ? missionTitle(subject.label)
                              : 'Conversation générale') + ' · Maj+Entrée pour une ligne'
                        : 'Dialogue indisponible · Configure un profil Claude ou Pi pour le coordinateur.'}
                    </span>
                  </small>
                  <Kbd aria-hidden>Entrée</Kbd>
                  <Button
                    type="submit"
                    variant={main ? 'default' : 'outline'}
                    className="h-8 gap-1.5 rounded-[9px] px-3 text-xs font-medium"
                    disabled={disabled || uncertain || waiting || !page.available || !draft.trim()}
                  >
                    <ArrowUp aria-hidden className="size-3.5" />
                    Envoyer
                  </Button>
                </div>
              </form>
              {ticket && (
                <p data-part="import" className="mt-2 mb-0 flex flex-wrap items-center gap-x-3 gap-y-1">
                  <span>Ticket Linear reconnu. L’importer laisse ton message en brouillon.</span>
                  <Button variant="outline" disabled={disabled} onClick={() => take?.(ticket)}>
                    Importer {ticket}
                  </Button>
                </p>
              )}
              {uncertain && (
                <StatusLabel as="p" tone="warning" role="alert">
                  Envoi à vérifier. Aucun renvoi automatique.{' '}
                  <Button
                    variant="outline"
                    onClick={() => {
                      settle();
                      reload((v) => v + 1);
                    }}
                  >
                    Vérifier l’envoi
                  </Button>{' '}
                  <Button
                    variant="outline"
                    disabled={disabled || !notRecorded}
                    onClick={() => {
                      localStorage.removeItem(prefix + page.id + ':pending');
                      setUncertain(false);
                    }}
                  >
                    Reprendre le brouillon
                  </Button>
                </StatusLabel>
              )}
            </div>
          )}
        </>
      )}
    </div>
  );
}
