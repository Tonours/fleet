import { Fragment, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, type Wait } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { dateLabel, momentLabel, unsent } from './board';
import type { Reading } from './desktop';
import type { Change, Page, Watch } from './dialogue';
import { doubtful, Followup, type ReviewWatch } from './Followup';
import { distinctNames, knows, shortName, wholeName } from './names';
import type { ReviewResult } from './proofs';

/** The watches, review follow-ups and silence policy read from the Chief's conversation. */
export interface ChiefAttention {
  watches: Watch[];
  reviews: ReviewWatch[];
  quiet: boolean;
}

/** The outcome of the last failed or unconfirmed watch change, shared between Tracking and ChiefPage. */
export interface WatchNotice {
  kind: Change['kind'];
  message: string;
  refused: boolean;
  conversation?: string;
  quiet?: boolean;
}

export interface ChiefAttentionState {
  data: ChiefAttention | undefined;
  error: boolean;
  busy: boolean;
  /** A message is on its way: a change waits for its end. */
  sending: boolean;
  notice?: WatchNotice;
}

export interface ChiefOps {
  reload: () => void;
  change: (input: Change, onWait?: (wait: Wait | undefined) => void) => Promise<boolean>;
}

/** Fleet books an alert before sending it, so only `sent` is a delivery. */
export const unconfirmed = (w: Watch) => !!w.alert && w.alert !== 'sent';

export function deadlineState(watch: Watch, at: string, quiet: boolean) {
  if (watch.deadline == null || watch.state !== 'active' || watch.alert === 'sent') return;
  if (watch.checked > watch.deadline || Date.parse(at) > watch.deadline) return 'passed';
  if (!quiet && !watch.alert) return 'inactive';
}

export function watchTrouble(item: Watch) {
  return item.state === 'missing'
    ? 'Suivi à vérifier · Mission introuvable dans Fleet'
    : item.state === 'failed'
      ? 'Suivi à vérifier · Mission en échec'
      : undefined;
}

/**
 * Two projects can use one slug, so the thread names what a line stops. One that has left the reading has only the
 * words of its label: the slug itself could designate its namesake.
 */
export function watchNames(watches: readonly Watch[], board: Reading) {
  const known = (w: Watch) => knows(w.thread, board);
  const threadOf = (w: Watch) => (known(w) ? w.thread : shortName(w.label, board));
  const distinct = distinctNames(watches.map(threadOf), board);
  return {
    nameOf: (w: Watch) => distinct(threadOf(w)),
    wholeOf: (w: Watch) => wholeName(known(w) ? w.thread : w.label, board),
  };
}

export function watchError(input: Change, reason: unknown): { message: string; refused: boolean } | undefined {
  if (reason === 'refused') return undefined;
  const rejection =
    input.kind === 'stop'
      ? 'Arrêt du suivi refusé. Relis le suivi avant de réessayer.'
      : input.kind === 'policy'
        ? 'Réglage refusé. Relis les alertes avant de réessayer.'
        : 'Suivi refusé. Vérifie la mission et l’échéance.';
  const refused = unsent(reason) ?? (reason === 'rejected' ? rejection : undefined);
  return {
    message: refused ?? 'Modification à vérifier. Relis le suivi avant de réessayer.',
    refused: !!refused,
  };
}

export function StopWatchCopy({ deadline }: { deadline: number | null }) {
  return (
    <>
      <p>
        Fleet ne vérifiera plus la fin de cette mission et ne te la signalera plus.
        {deadline != null && ' Son échéance et son alerte sont aussi abandonnées.'}
      </p>
      <p className="mt-2">La mission continue. Aucun suivi ne reprend tout seul.</p>
    </>
  );
}

function WatchLine({
  name,
  whole,
  item,
  at,
  stop,
  problem,
  busy,
  quiet,
  setting,
  offline,
}: {
  name: string;
  whole: string;
  item: Watch;
  at: string;
  quiet: boolean;
  /** Where the coordinated silence is switched, read from here. */
  setting: string;
  /** The line is the last one received, not a check in progress. */
  offline: boolean;
  stop: () => unknown;
  /** Why the last change of the follow-ups was refused. */
  problem: string;
  busy: boolean;
}) {
  const trouble = watchTrouble(item);
  const deadline = deadlineState(item, at, quiet);
  return (
    <article className="mb-4">
      <div className="flex flex-wrap items-baseline justify-between gap-x-5 gap-y-1">
        <h3 title={whole}>{name}</h3>
        <AlertDialog
          trigger={
            <Button variant="outline" disabled={busy}>
              Arrêter le suivi
            </Button>
          }
          title={`Arrêter le suivi de « ${name} » ?`}
          action="Arrêter le suivi"
          disabled={busy}
          during="Arrêt…"
          problem={problem}
          confirm={stop}
        >
          <StopWatchCopy deadline={item.deadline} />
        </AlertDialog>
      </div>
      <StatusLabel as="p" tone={trouble || (offline && item.state === 'active') ? 'warning' : undefined}>
        {trouble ??
          (item.state === 'complete'
            ? 'Mission terminée'
            : offline
              ? 'Suivi actif au dernier état reçu.'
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
          Échéance <time>{dateLabel(item.deadline, at)}</time> · {item.source}
          {item.action && <> · Action prévue · {item.action}</>}
        </p>
      )}
      {deadline === 'passed' && <p className="text-sm/5 text-foreground">Échéance dépassée</p>}
      {deadline === 'inactive' && (
        <p className="text-sm/5 text-foreground">
          Aucune alerte avant l’échéance. Pour activer cette alerte, règle le silence coordonné dans {setting}.
        </p>
      )}
      {unconfirmed(item) && (
        <StatusLabel as="p" tone="warning" className="text-sm/5">
          Fleet ignore si l’alerte est partie. Vérifie l’échéance ici. Aucun renvoi automatique.
        </StatusLabel>
      )}
      {item.alert === 'sent' && <p>Alerte transmise</p>}
    </article>
  );
}

export function Tracking({
  board,
  inspect,
  consult,
  page,
  at,
  disabled,
  offline,
  alertsVisit,
  problem,
  change,
}: {
  board: Reading;
  inspect?: ReviewResult;
  consult?: ReviewResult;
  page: Page;
  at: string;
  disabled: boolean;
  offline: boolean;
  alertsVisit?: number;
  problem: string;
  change: (c: Change) => unknown;
}) {
  const [dated, setDated] = useState(false);
  const [due, setDue] = useState('');
  const alerts = useRef<HTMLElement>(null);
  function focusAlerts() {
    const section = alerts.current;
    const panel = section?.closest('details');
    if (!section || !panel) return;
    panel.open = true;
    section.scrollIntoView({ block: 'center' });
    // Repeating Enter must not toggle the setting.
    section.focus({ preventScroll: true });
  }
  useLayoutEffect(() => {
    if (!alertsVisit) return;
    // Wait for the palette to release focus before navigating.
    const frame = requestAnimationFrame(focusAlerts);
    return () => cancelAnimationFrame(frame);
  }, [alertsVisit]);
  const global = page.id === 'global';
  const watches = page.watches.filter((w) => global || w.conversation === page.id);
  const { nameOf, wholeOf } = watchNames(watches, board);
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
  const reviews = (global && page.reviews) || [];
  const setting = global
    ? '« Alertes », en bas de ce volet'
    : '« Alertes », au bas de « Ce que je suis pour toi » dans la conversation générale';
  const deadlines = new Set(watches.map((w) => deadlineState(w, at, page.quiet)));
  const doubts = [
    (watches.some((w) => w.state === 'missing' || w.state === 'failed') || reviews.some(doubtful)) &&
      'Suivi à vérifier',
    watches.some(unconfirmed) && 'Envoi d’alerte à vérifier',
    deadlines.has('passed') && 'Échéance dépassée',
  ].filter((doubt) => doubt !== false);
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
          {doubts.map((doubt) => (
            <Fragment key={doubt}>
              {' '}
              · <StatusLabel tone="warning">{doubt}</StatusLabel>
            </Fragment>
          ))}
          {deadlines.has('inactive') && <span className="text-muted-foreground"> · Échéance sans alerte</span>}
        </>
      }
    >
      {global && watches.length + reviews.length > 0 && (
        <Button variant="link" className="px-0" onClick={focusAlerts}>
          Aller au réglage des alertes
        </Button>
      )}
      {watches.map((item) => (
        <WatchLine
          key={item.conversation}
          name={nameOf(item)}
          whole={wholeOf(item)}
          item={item}
          at={at}
          quiet={page.quiet}
          setting={setting}
          stop={() => change({ kind: 'stop', conversation: item.conversation })}
          problem={problem}
          busy={disabled}
          offline={offline}
        />
      ))}
      {global && (
        <>
          {reviews.map((w) => (
            <Followup key={w.request} watch={w} at={at} inspect={inspect} consult={consult} />
          ))}
          {!watches.length && !reviews.length && <p>Aucun suivi en cours.</p>}
          {/* A setting for every watch: a rule keeps it apart from the last one listed. */}
          <section
            ref={alerts}
            tabIndex={-1}
            data-part="silence"
            aria-label="Alertes"
            className="border-t border-border pt-3.5"
          >
            <h3 className="mb-2 text-sm/5 font-semibold">Alertes</h3>
            <label className="block text-sm/5">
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
                  : `Pour recevoir l’alerte de risque, active ensuite le silence coordonné dans ${setting}.`}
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
