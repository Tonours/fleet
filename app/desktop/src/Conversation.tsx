import { Select } from '@base-ui/react/select';
import { localStore } from './localKeys';
import { usePoll } from './pollClock';
import { anchorTranscript, rememberTranscriptTop } from './transcriptAnchor';
import { References } from './WebLink';
import { Reply } from './Markdown';
import { TurnSteps } from './TurnSteps';
import { missionTitle } from './Titles';
import {
  ArrowDown,
  ArrowUp,
  Check,
  ChevronDown,
  FileText,
  Loader2,
  ListPlus,
  Paperclip,
  Upload,
  X,
} from 'lucide-react';
import {
  Fragment,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ClipboardEvent,
  type DragEvent,
  type FormEvent,
  type ReactNode,
} from 'react';
import { Disclosure } from '#components/disclosure';
import { ImagePreview } from '#components/image-preview';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { cn } from '#lib/utils';
import {
  cachePrefix,
  clearDrafts,
  exchange,
  operationId,
  readAttachmentPreview,
  saveAttachments,
  submitsMessage,
  type Change,
  type Message,
  type Page,
  type ProfileOption,
  type Subject,
  type Turn,
  type Watch,
} from './dialogue';
import {
  INLINE_DEFAULT_PROFILE_ID,
  type CapabilityBlockReason,
  type DraftDefaultAnchor,
  type EvaluatedCapability,
  type StoredPendingMessage,
  type StoredProfileSelection,
  isDesktopMessageAvailable,
  matchRecoveredDraft,
  parseDraftDefaultAnchor,
  parsePendingMessage,
  parseStoredProfileSelection,
  profileUnavailableCopy,
  resolveConversationCapability,
  serializeDraftDefaultAnchor,
  serializeStoredProfileSelection,
  serializeUnidentifiedProfileSelection,
  unavailableReasonCopy,
  verifyTurnReceipt,
} from './dialogueState';
import { dateLabel, momentLabel } from './board';
import { linearTicket } from './planning';
import type { Scope } from './desktop';
import { doubtful, Followup } from './Followup';
import { QueuedMessages, type ChiefQueue } from './ChiefQueue';

export type DiscussionAction = { label: string; open: (ref: ChatReference) => void };
export type ChatReference = { label: string; canonical: string };

type Props = {
  outbox?: ChiefQueue;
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
  revealComposer?: boolean;
  onRevealed?: () => void;
  onClearReference?: () => void;
  /** Unified Chief-of-Staff home mode: hides legacy mission history noise. */
  chiefHome?: boolean;
  /** A search request can precede the first conversation page. */
  alertsVisit?: number;
  /** Report resolved composer availability so the space header never contradicts the composer. */
  onMessageAvailabilityChange?: (available: boolean) => void;
  /** Report whether a local conversation draft (text, attachment or reference) is currently held. */
  onDraftChange?: (hasDraft: boolean) => void;
  /** Keep the composer docked when scrolled below the off-screen priority queue so typing never jumps. */
  stickyComposer?: boolean;
};

const said = 'm-0 text-base whitespace-pre-wrap text-foreground';

const MAX_ATTACHMENTS = 8;
const MAX_ATTACHMENT_BYTES = 15 * 1024 * 1024;
const MAX_TOTAL_ATTACHMENT_BYTES = 30 * 1024 * 1024;

type PendingAttachment = {
  id: string;
  name: string;
  mime: string;
  size: number;
  base64: string;
  previewUrl?: string;
};

type ParsedAttachment = {
  name: string;
  mime: string;
  sizeLabel: string;
  path: string;
};

const attachmentPreviewCache = new Map<string, string>();

function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} o`;
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} Ko`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} Mo`;
}

function readFileAsBase64(file: File): Promise<{ base64: string; dataUrl: string }> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error('read-failed'));
    reader.onload = () => {
      const dataUrl = typeof reader.result === 'string' ? reader.result : '';
      const comma = dataUrl.indexOf(',');
      resolve({ base64: comma >= 0 ? dataUrl.slice(comma + 1) : '', dataUrl });
    };
    reader.readAsDataURL(file);
  });
}

const ATTACHMENT_LINE = /^\[Pièce jointe : (.+?) \(([^,]+), ([^)]+)\) -> (.+)\]$/;

function parseUserMessage(raw: string): {
  ref?: string;
  attachments: ParsedAttachment[];
  text: string;
} {
  let rest = raw;
  let ref: string | undefined;
  if (rest.startsWith('Réf : ')) {
    const sep = rest.indexOf('\n\n');
    if (sep >= 0) {
      ref = rest.slice(6, sep).trim();
      rest = rest.slice(sep + 2);
    }
  }
  const lines = rest.split('\n');
  const attachments: ParsedAttachment[] = [];
  const kept: string[] = [];
  for (const line of lines) {
    const match = ATTACHMENT_LINE.exec(line.trim());
    if (match) {
      attachments.push({
        name: match[1],
        mime: match[2],
        sizeLabel: match[3],
        path: match[4],
      });
    } else {
      kept.push(line);
    }
  }
  return { ref, attachments, text: kept.join('\n').trim() };
}

function SentAttachmentChip({ item }: { item: ParsedAttachment }) {
  const isImage = item.mime.startsWith('image/');
  const [src, setSrc] = useState<string | undefined>(() => attachmentPreviewCache.get(item.path));
  useEffect(() => {
    if (!isImage || src) return;
    let active = true;
    readAttachmentPreview(item.path)
      .then((url) => {
        if (!active) return;
        attachmentPreviewCache.set(item.path, url);
        setSrc(url);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [isImage, item.path, src]);

  if (isImage && src) {
    return (
      <figure
        data-part="sent-attachment"
        className="m-0 overflow-hidden rounded-xl border border-edge has-[button:focus-visible]:border-foreground"
      >
        <ImagePreview
          src={src}
          name={item.name}
          className="block cursor-zoom-in focus-visible:-outline-offset-2"
        >
          <img src={src} alt="" className="block max-h-40 min-h-10 max-w-52 min-w-10 object-cover" />
        </ImagePreview>
        <figcaption className="max-w-52 truncate px-2 py-1 text-xs text-muted-foreground">
          {item.name}
        </figcaption>
      </figure>
    );
  }
  return (
    <span
      data-part="sent-attachment"
      className="inline-flex max-w-full items-center gap-1.5 rounded-lg border border-border/70 bg-background/70 px-2.5 py-1 text-xs text-foreground"
    >
      <FileText aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
      <span className="truncate font-medium">{item.name}</span>
      <span className="shrink-0 text-xs text-muted-foreground">{item.sizeLabel}</span>
    </span>
  );
}

const PROVIDER_LABELS: Record<string, string> = {
  claude: 'Claude',
  codex: 'Codex',
  pi: 'Pi',
};

function providerLabel(provider: string): string {
  return PROVIDER_LABELS[provider] ?? provider;
}

function shortModelName(model: string): string {
  const clean = model.trim().replace(/^claude-/, '');
  if (!clean) return 'Modèle non configuré';
  return clean.length > 28 ? clean.slice(0, 27) + '…' : clean;
}

function optionModelLabel(model: string): string {
  return model.trim() || 'Modèle non configuré';
}

function optionMetaLine(item: ProfileOption, state?: EvaluatedCapability): string {
  const piProvider =
    item.provider === 'pi' && state?.profileIdentity?.provider.startsWith('pi/')
      ? state.profileIdentity.provider
      : undefined;
  const piSub = piProvider?.slice(3);
  const showPiProvider = !!piProvider && !!piSub && !item.model.startsWith(piSub + '/');
  const isInlineDefault = item.id === INLINE_DEFAULT_PROFILE_ID;
  return [
    isInlineDefault ? null : item.id,
    showPiProvider ? piProvider : null,
    item.effort,
    (item.default || isInlineDefault) && 'Par défaut',
  ]
    .filter(Boolean)
    .join(' · ');
}

function ProfilePicker({
  profiles,
  profileStates,
  selected,
  reason,
  staleProfileId,
  onSelect,
  onClearSelection,
  disabled,
}: {
  profiles: ProfileOption[];
  profileStates: Map<string, EvaluatedCapability>;
  selected?: ProfileOption;
  reason?: CapabilityBlockReason;
  staleProfileId?: string;
  onSelect: (id: string) => void;
  onClearSelection: () => void;
  disabled: boolean;
}) {
  if (!profiles.length && !staleProfileId) return null;
  const groups: Array<{ provider: string; items: ProfileOption[] }> = [];
  for (const item of profiles) {
    let group = groups.find((g) => g.provider === item.provider);
    if (!group) {
      group = { provider: item.provider, items: [] };
      groups.push(group);
    }
    group.items.push(item);
  }
  const hasDefault = profiles.some((p) => p.default);
  const resetLabel = hasDefault
    ? 'Revenir au profil par défaut'
    : reason === 'staleProfile'
      ? 'Oublier le profil introuvable'
      : 'Effacer la sélection mémorisée';

  return (
    <Select.Root
      disabled={disabled}
      value={selected?.id ?? null}
      onValueChange={(id) => {
        if (id === '') onClearSelection();
        else if (id) onSelect(id);
      }}
    >
      <div data-part="profile-picker" className="min-w-0">
        <Select.Trigger
          aria-label="Choisir le profil et le modèle"
          className="flex h-7 max-w-full items-center gap-1.5 rounded-sm px-2 text-xs text-muted-foreground hover:bg-secondary disabled:opacity-50"
        >
          {selected ? (
            <>
              <span className="shrink-0 font-medium text-foreground">{providerLabel(selected.provider)}</span>
              <span aria-hidden>·</span>
              <span className="truncate">{shortModelName(selected.model)}</span>
              {selected.effort && <span className="shrink-0">{selected.effort}</span>}
            </>
          ) : (
            <span className="truncate">
              {staleProfileId ?? (reason === 'changedDefault' ? 'Confirmer le profil' : 'Choisir un profil')}
            </span>
          )}
          <ChevronDown aria-hidden className="size-3 shrink-0" />
        </Select.Trigger>
      </div>
      <Select.Portal>
        <Select.Positioner side="top" sideOffset={8} align="start" alignItemWithTrigger={false} className="z-30">
          <Select.Popup
            data-part="profile-list"
            aria-label="Profils Fleet"
            className="picker-list w-[23rem]"
          >
            {staleProfileId && (
              <Select.Item value="" className="cursor-pointer rounded-sm px-2.5 py-2 text-xs font-medium">
                {resetLabel}
              </Select.Item>
            )}
            {groups.map(({ provider, items }) => (
              <Select.Group key={provider} className="not-first:mt-1.5 not-first:border-t not-first:pt-1.5">
                <Select.GroupLabel className="px-2.5 py-1 text-xs font-semibold text-muted-foreground">
                  {providerLabel(provider)}
                </Select.GroupLabel>
                {items.map((item) => {
                  const state = profileStates.get(item.id);
                  const meta = optionMetaLine(item, state);
                  return (
                    <Select.Item
                      key={item.id}
                      value={item.id}
                      className="flex cursor-pointer items-center justify-between gap-2 rounded-sm px-2.5 py-2 text-xs text-foreground"
                    >
                      <span className="min-w-0 flex-1 wrap-anywhere">
                        <Select.ItemText className="block font-medium">{optionModelLabel(item.model)}</Select.ItemText>
                        {meta && <span className="block text-muted-foreground">{meta}</span>}
                        {state && !state.available && (
                          <span className="block text-muted-foreground">{profileUnavailableCopy(state.reason)}</span>
                        )}
                      </span>
                      <Select.ItemIndicator><Check aria-hidden className="size-4" /></Select.ItemIndicator>
                    </Select.Item>
                  );
                })}
              </Select.Group>
            ))}
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

function UserMessageBubble({ raw, sent, at }: { raw: string; sent: number; at: string }) {
  const parsed = parseUserMessage(raw);
  return (
    <div className="ml-auto flex w-fit max-w-[84%] flex-col items-end gap-1">
      <div className="w-full rounded-md bg-secondary px-4 py-2.5">
        <h3 className="sr-only">Toi</h3>
        {parsed.ref && (
          <div className="mb-1.5 inline-flex max-w-full items-center gap-1.5 rounded-sm bg-background/60 px-2 py-0.5 text-xs font-medium text-muted-foreground">
            <span className="truncate">Réf · <References text={parsed.ref} /></span>
          </div>
        )}
        {parsed.attachments.length > 0 && (
          <div className={cn('flex flex-wrap items-start gap-2', parsed.text && 'mb-2')}>
            {parsed.attachments.map((item, idx) => (
              <SentAttachmentChip key={`${item.path}-${idx}`} item={item} />
            ))}
          </div>
        )}
        {parsed.text && <p className={said}><References text={parsed.text} /></p>}
      </div>
      <time className="pr-1 text-xs text-muted-foreground">
        {' '}
        {dateLabel(sent, at)}
      </time>
    </div>
  );
}

/** Only the latest exchanges of the Chief chat stay open; earlier ones fold to one line. */
const FOLD_AFTER = 3;

/** The owner's question and the start of the reply, on one line. */
function FoldedTurn({ turn }: { turn: Turn }) {
  const question = parseUserMessage(turn.message).text.replace(/\s+/g, ' ').trim() || 'Pièce jointe';
  const answer =
    turn.state === 'answered'
      ? (turn.reply ?? '').replace(/[#*_`>[\]]/g, '').replace(/\s+/g, ' ').trim()
      : turn.state === 'interrupted'
        ? 'Réponse interrompue au redémarrage.'
        : 'Fleet n’a pas pu répondre.';
  return (
    <span data-part="turn-fold" className="flex min-w-0 items-baseline gap-2">
      <span className="max-w-[45%] shrink-0 truncate font-medium text-foreground">{question}</span>
      <span className="min-w-0 truncate text-muted-foreground">{answer}</span>
    </span>
  );
}

/** Fleet books an alert before sending it, so only `sent` is a delivery. */
const unconfirmed = (w: Watch) => !!w.alert && w.alert !== 'sent';

function deadlineState(watch: Watch, at: string, quiet: boolean) {
  if (watch.deadline == null || watch.state !== 'active' || watch.alert === 'sent') return;
  if (watch.checked > watch.deadline || Date.parse(at) > watch.deadline) return 'passed';
  if (!quiet && !watch.alert) return 'inactive';
}

function WatchLine({
  item,
  at,
  stop,
  busy,
  quiet,
  setting,
  offline,
}: {
  item: Watch;
  at: string;
  quiet: boolean;
  /** Where the coordinated silence is switched, read from here. */
  setting: string;
  /** The line is the last one received, not a check in progress. */
  offline: boolean;
  stop: () => void;
  busy: boolean;
}) {
  const trouble =
    item.state === 'missing'
      ? 'Suivi à vérifier · Mission introuvable dans Fleet'
      : item.state === 'failed'
        ? 'Suivi à vérifier · Mission en échec'
        : undefined;
  const deadline = deadlineState(item, at, quiet);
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
      <StatusLabel as="p" tone={trouble || (offline && item.state === 'active') ? 'warning' : undefined}>
        {trouble ??
          (item.state === 'complete'
            ? 'Mission terminée'
            : offline
              ? 'Connexion interrompue · Suivi actif au dernier état reçu.'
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

function Tracking({
  inspect,
  consult,
  page,
  at,
  disabled,
  offline,
  alertsVisit,
  change,
}: {
  inspect?: Props['inspect'];
  consult?: Props['consult'];
  page: Page;
  at: string;
  disabled: boolean;
  offline: boolean;
  alertsVisit?: number;
  change: (c: Change) => void;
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
  const deadlines = new Set(watches.map(w => deadlineState(w, at, page.quiet)));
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
        <Button
          variant="link"
          className="px-0"
          onClick={focusAlerts}
        >
          Aller au réglage des alertes
        </Button>
      )}
      {watches.map((item) => (
        <WatchLine
          key={item.conversation}
          item={item}
          at={at}
          quiet={page.quiet}
          setting={setting}
          stop={() => change({ kind: 'stop', conversation: item.conversation })}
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

/** The last turn hidden on this device, 0 when nothing is hidden or storage is unreadable. */
function clearedThrough(key: string | undefined) {
  if (!key) return 0;
  try {
    return Number(localStorage.getItem(key)) || 0;
  } catch {
    return 0;
  }
}

export function Conversation({
  outbox,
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
  revealComposer,
  onRevealed,
  onClearReference,
  chiefHome,
  alertsVisit,
  onMessageAvailabilityChange,
  onDraftChange,
  stickyComposer,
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
  const [attachments, setAttachments] = useState<PendingAttachment[]>([]);
  const pendingAttachmentIds = useRef<string[]>([]);
  const [dragging, setDragging] = useState(false);
  const dragDepth = useRef(0);
  const fileInput = useRef<HTMLInputElement>(null);
  const profileStorageKey = 'fleet:dialogue:' + scope.target + ':profile';
  const [profileSelection, setProfileSelection] = useState<StoredProfileSelection>(() => {
    try {
      return parseStoredProfileSelection(localStorage.getItem('fleet:dialogue:' + scope.target + ':profile'));
    } catch {
      return { kind: 'default' };
    }
  });
  const [draftDefaultAnchor, setDraftDefaultAnchor] = useState<DraftDefaultAnchor | undefined>(undefined);
  useEffect(() => {
    try {
      setProfileSelection(parseStoredProfileSelection(localStorage.getItem(profileStorageKey)));
    } catch {
      setProfileSelection({ kind: 'default' });
    }
    setDraftDefaultAnchor(undefined);
  }, [profileStorageKey, epoch]);
  const profiles = page?.profiles ?? [];
  const hasDraft = draft.length > 0 || attachments.length > 0 || !!reference;
  const resolvedCapability = page
    ? resolveConversationCapability({
        desktop: scope.board.desktop,
        page,
        selection: profileSelection,
        hasDraft,
        draftDefaultAnchor,
      })
    : {
        available: false,
        reason: 'missingCapability' as const,
        activeProfile: undefined,
        effectiveIdentity: undefined,
        defaultIdentity: undefined,
        staleProfileId: undefined,
        profileStates: new Map<string, EvaluatedCapability>(),
      };
  const messageAvailable = resolvedCapability.available;
  const activeProfile = resolvedCapability.activeProfile;
  useEffect(() => {
    if (page) onMessageAvailabilityChange?.(messageAvailable);
  }, [page, messageAvailable, onMessageAvailabilityChange]);
  useEffect(() => {
    if (page) onDraftChange?.(hasDraft);
  }, [page, hasDraft, onDraftChange]);

  function writeDraftAnchor(anchor: DraftDefaultAnchor | undefined, persist: boolean) {
    setDraftDefaultAnchor(anchor);
    if (!persist || !id.current) return;
    try {
      const storageKey = prefix + id.current + ':draft-profile';
      if (anchor === undefined) localStore.removeItem(storageKey);
      else localStore.setItem(storageKey, serializeDraftDefaultAnchor(anchor));
    } catch {
      // ignore storage errors
    }
  }

  function currentDefaultAnchor(): DraftDefaultAnchor {
    return resolvedCapability.defaultIdentity
      ? {
          id: resolvedCapability.defaultIdentity.id,
          fingerprint: resolvedCapability.defaultIdentity.fingerprint,
        }
      : null;
  }

  function ensureDraftAnchored(persist: boolean) {
    if (profileSelection.kind !== 'default' || draftDefaultAnchor !== undefined || !page) return;
    writeDraftAnchor(currentDefaultAnchor(), persist);
  }

  useEffect(() => {
    if (!hasDraft && draftDefaultAnchor !== undefined) {
      writeDraftAnchor(undefined, true);
    } else if (hasDraft && profileSelection.kind === 'default' && draftDefaultAnchor === undefined && page) {
      ensureDraftAnchored(false);
    }
  }, [hasDraft, profileSelection.kind, page]);

  function selectProfile(profileId: string) {
    const state = resolvedCapability.profileStates.get(profileId);
    const identity = state?.profileIdentity;
    if (identity) {
      setProfileSelection({ kind: 'bound', id: identity.id, fingerprint: identity.fingerprint });
      try {
        localStore.setItem(profileStorageKey, serializeStoredProfileSelection(identity));
      } catch {
        // ignore storage errors
      }
    } else {
      setProfileSelection({ kind: 'inspect', id: profileId });
      try {
        localStore.setItem(profileStorageKey, serializeUnidentifiedProfileSelection(profileId));
      } catch {
        // ignore storage errors
      }
    }
    writeDraftAnchor(undefined, true);
  }
  function clearProfileSelection() {
    setProfileSelection({ kind: 'default' });
    try {
      localStore.removeItem(profileStorageKey);
    } catch {
      // ignore storage errors
    }
    writeDraftAnchor(hasDraft && page ? currentDefaultAnchor() : undefined, true);
  }
  const [uncertain, setUncertain] = useState(false);
  const [feedback, setFeedback] = useState('');
  const [missingPending, setMissingPending] = useState<string>();
  const [conflictingPending, setConflictingPending] = useState<string>();
  const confirmingPending = useRef<string | undefined>(undefined);
  const [holdRecovery, setHoldRecovery] = useState(false);
  const transcript = useRef<HTMLDivElement>(null);
  const composerInput = useRef<HTMLTextAreaElement>(null);
  const revealedAt = useRef<number | null>(null);
  const typed = useRef(false);

  // Auto-grow the borderless textarea cleanly like T3 Code (single line up to 220px).
  useLayoutEffect(() => {
    const el = composerInput.current;
    if (!el) return;
    const main = scroller();
    const place = main?.scrollTop ?? 0;
    const followed = revealedAt.current === place;
    const height = el.offsetHeight;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
    if (!main) return;
    // Measured, the field is short for a moment, and so is the page: it can lose its place.
    main.scrollTop = place;
    // The app also empties the draft, or gives it back: only what the owner types moves the page.
    if (!typed.current) return;
    typed.current = false;
    // A line typed pushes the button, and why nothing can be sent, below the fold. Bring them back.
    if (el.offsetHeight > height) el.closest('[data-part=composer]')?.scrollIntoView({ block: 'nearest' });
    // A late decision is still followed, but by a reader who had not moved since the jump.
    revealedAt.current = followed ? main.scrollTop : null;
  }, [draft]);
  // Behind another space, `main` shows and scrolls that one.
  const hidden = () => !!transcript.current && !transcript.current.getClientRects().length;
  const scroller = () => (hidden() ? undefined : transcript.current?.closest('main') ?? undefined);
  useLayoutEffect(() => {
    const list = transcript.current;
    const main = list?.closest('main');
    const workspace = list?.closest('[data-part=workspace]');
    if (!list || !main || !workspace) return;
    rememberTranscriptTop(list, main);
    const settle = () => {
      // With an empty transcript a late decision can push the entire composer
      // below the fold. Follow an explicit jump only until the reader moves.
      const keepComposer = revealedAt.current === main.scrollTop && document.activeElement === composerInput.current;
      anchorTranscript(list, main);
      if (keepComposer) {
        main.scrollTop = main.scrollHeight;
        revealedAt.current = main.scrollTop;
      } else {
        revealedAt.current = null;
      }
    };
    const observer = new ResizeObserver(settle);
    observer.observe(workspace);
    // A retried detail can hide its error and fail again within one frame: the size
    // ends unchanged, so ResizeObserver stays silent, but scrollTop was already moved.
    const mutations = new MutationObserver(settle);
    mutations.observe(workspace, { childList: true, characterData: true, subtree: true });
    return () => {
      observer.disconnect();
      mutations.disconnect();
    };
  }, [page?.id]);
  const [storageIssue, setStorageIssue] = useState(false);
  const alive = useRef(true);
  const sequence = useRef(0);
  const loading = useRef(false);
  const paused = scope.board.paused;
  const disabled = scope.disabled || paused || busy;
  const last = page?.turns.at(-1);
  // Reveal the latest response on entry and after sending. Never move a reader who scrolled up.
  // The answer is measured just before the page changes: a panel can grow above without a scroll.
  const [away, setAway] = useState(false);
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
    // The place is settled here: the observer must not add the same growth again.
    if (el && transcript.current) rememberTranscriptTop(transcript.current, el);
    follow.current = false;
    justSent.current = false;
    held.current = undefined;
  }, [last?.seq, last?.state, last?.live?.text, last?.live?.steps?.length, before]);
  // The number of steps need not change when a tool streams its output. Follow
  // actual size changes too, using the reader's position *before* the resize.
  useLayoutEffect(() => {
    const list = transcript.current;
    const main = list?.closest('main');
    if (!list || !main || before.length || !last) {
      setAway(false);
      return;
    }
    const distance = () => main.scrollHeight - main.clientHeight - main.scrollTop;
    let pinned = distance() < 48;
    const composer = main.querySelector<HTMLElement>('[data-part=composer]');
    const onScroll = () => {
      if (hidden()) return;
      pinned = distance() < 48;
      const visibleBottom =
        composer && getComputedStyle(composer).position === 'sticky'
          ? composer.getBoundingClientRect().top
          : main.getBoundingClientRect().bottom;
      setAway(!pinned && list.getBoundingClientRect().bottom > visibleBottom + 1);
    };
    onScroll();
    const observer = new ResizeObserver(() => {
      // The scroll padding of main must stop below the button that hangs from the composer:
      // revealing a button inside it would scroll to the end and remove the button.
      if (composer && !hidden()) main.style.setProperty('--composer', `${composer.offsetHeight}px`);
      if (pinned && !hidden() && !main.querySelector('details[open]:focus-within') && distance() > 0)
        main.scrollTop = main.scrollHeight;
      onScroll();
    });
    observer.observe(list);
    if (composer) observer.observe(composer);
    main.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      observer.disconnect();
      main.removeEventListener('scroll', onScroll);
    };
  }, [page?.id, last?.seq, before, stickyComposer]);
  useEffect(
    () => () => {
      alive.current = false;
    },
    [],
  );
  function issue(reason: unknown) {
    if (reason === 'refused') return;
    setError(
      reason === 'mismatch'
        ? 'Le reçu ne correspond pas à l’envoi en attente. Brouillon conservé, aucun renvoi automatique.'
        : reason === 'rejected'
          ? 'Demande refusée ou état modifié. Vérifie les informations avant de réessayer.'
          : 'Lecture à vérifier. Les données affichées peuvent être anciennes.',
    );
  }
  function save(value: string) {
    setDraft(value);
    if (value && profileSelection.kind === 'default' && page) {
      writeDraftAnchor(draftDefaultAnchor === undefined ? currentDefaultAnchor() : draftDefaultAnchor, true);
    }
    try {
      if (value) localStore.setItem(prefix + id.current + ':draft', value);
      else {
        localStore.removeItem(prefix + id.current + ':draft');
        if (attachments.length === 0 && !reference) {
          localStore.removeItem(prefix + id.current + ':draft-profile');
          setDraftDefaultAnchor(undefined);
        }
      }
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
      if (
        next?.seq !== last?.seq ||
        next?.state !== last?.state ||
        next?.live?.text !== last?.live?.text ||
        next?.live?.steps?.length !== last?.live?.steps?.length
      ) {
        // A decision detail may have arrived in this frame, before ResizeObserver.
        // Settle it before deciding whether the reader was following the last turn.
        if (el && transcript.current) anchorTranscript(transcript.current, el);
        const end = !!el && el.scrollHeight - el.scrollTop - el.clientHeight < 48;
        justSent.current = sent.current;
        // Opening alert settings from another space takes priority over the initial jump.
        follow.current = page?.turns.length ? sent.current || end : main && !alertsVisit;
        sent.current = false;
        const view = el?.getBoundingClientRect().top ?? 0;
        const middle = el ? (view + el.getBoundingClientRect().bottom) / 2 : 0;
        const shown = [...(transcript.current?.children ?? [])];
        /* A new turn folds the earliest open one: hold the turn nearest the middle of the view that keeps its height. */
        const folding = shown.find((x) => !x.hasAttribute('data-folded'));
        const offCentre = (x: Element) => {
          const rect = x.getBoundingClientRect();
          return Math.max(rect.top - middle, middle - rect.bottom, 0);
        };
        const top = shown
          .filter((x) => x !== folding && x.getBoundingClientRect().bottom > view)
          .reduce<Element | undefined>((best, x) => (!best || offCentre(x) < offCentre(best) ? x : best), undefined);
        held.current = top && { el: top, top: top.getBoundingClientRect().top };
      }
      setPage({ ...data, loadedBefore: before.at(-1) });
      setError('');
      let pending: string | null;
      try {
        if (!page) {
          const restoredDraft = localStorage.getItem(key + ':draft') ?? '';
          setDraft(restoredDraft);
          const storedAnchor = parseDraftDefaultAnchor(localStorage.getItem(key + ':draft-profile'));
          if (storedAnchor !== undefined) {
            setDraftDefaultAnchor(storedAnchor);
          } else if (restoredDraft) {
            const loadedDefault = resolveConversationCapability({
              desktop: scope.board.desktop,
              page: data,
            }).defaultIdentity;
            setDraftDefaultAnchor(
              loadedDefault ? { id: loadedDefault.id, fingerprint: loadedDefault.fingerprint } : null,
            );
          }
        }
        pending = localStorage.getItem(key + ':pending');
      } catch {
        setStorageIssue(true);
        return;
      }
      // A late rejection can clear the receipt after this view has reopened.
      if (pending === null) {
        setUncertain(false);
        setMissingPending(undefined);
        setConflictingPending(undefined);
        return;
      }
      setUncertain(true);
      setMissingPending(undefined);
      setConflictingPending((old) => old === pending ? old : undefined);
      if (deferred || holdRecovery) return;
      const request = parsePendingMessage(pending);
      if (!request || request.epoch !== epoch || request.conversation !== data.id) {
        setConflictingPending(pending);
        throw 'mismatch';
      }
      const { turn } = await exchange(scope, 'operation', { epoch, operation: request.operation });
      if (!active()) return;
      if (localStorage.getItem(key + ':pending') !== pending) return;
      if (!turn) {
        setConflictingPending(undefined);
        setMissingPending(pending);
        return;
      }
      if (!verifyTurnReceipt(request, turn, data.id, epoch).ok) {
        setConflictingPending(pending);
        throw 'mismatch';
      }
      setConflictingPending(undefined);
      localStore.removeItem(key + ':pending');
      const savedDraft = localStorage.getItem(key + ':draft');
      const recovered = matchRecoveredDraft(request, savedDraft);
      if (recovered.clearDraft) {
        save('');
      } else if (savedDraft !== null) {
        setDraft(savedDraft);
      }
      if (recovered.clearReference && reference && reference.canonical === recovered.reference) {
        onClearReference?.();
      }
      if (pendingAttachmentIds.current.length > 0) {
        const sentIds = new Set(pendingAttachmentIds.current);
        setAttachments((prev) => prev.filter((item) => !sentIds.has(item.id)));
        pendingAttachmentIds.current = [];
      }
      setUncertain(false);
      if (!before.length && !data.turns.some((t) => t.operation === turn.operation)) {
        reload((n) => n + 1);
      }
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
  }, [revision, offset, before, scope.disabled, busy, paused, deferred, outbox?.latest?.operation]);

  // A slow operation lookup must finish even when snapshots arrive faster.
  const poll = usePoll();
  useEffect(() => {
    if (!loading.current && !scope.disabled && !busy) reload((n) => n + 1);
  }, [poll]);

  function forgetTracking() {
    const key = prefix + page?.id + ':pending';
    if (conflictingPending === undefined || confirmingPending.current !== conflictingPending) return;
    try {
      if (localStorage.getItem(key) !== conflictingPending) {
        reload((v) => v + 1);
        return;
      }
      localStore.removeItem(key);
    } catch {
      setStorageIssue(true);
      return;
    }
    // Drop only the tracking record. The draft, files and history are independent.
    pendingAttachmentIds.current = [];
    setConflictingPending(undefined);
    setUncertain(false);
    setError('');
    setFeedback('');
    reload((v) => v + 1);
  }

  const isPending = page?.turns.at(-1)?.state === 'pending';
  const clearKey = !subject && page ? prefix + page.id + ':cleared' : undefined;
  const [clearMark, setClearMark] = useState<{ key: string; seq: number }>();
  const cleared = clearKey && clearMark?.key === clearKey ? clearMark.seq : clearedThrough(clearKey);
  const shownTurns = page ? page.turns.filter((t) => t.seq > cleared) : [];
  const hiddenTurns = !!page && cleared > 0;
  // Older pages hold only cleared turns once this one reaches the marker; before that they still page back to it.
  const reachesMark = hiddenTurns && (page.turns[0]?.seq ?? 0) <= cleared;
  function hideThrough(seq: number) {
    if (!clearKey) return;
    setClearMark({ key: clearKey, seq });
    try {
      if (seq > 0) localStore.setItem(clearKey, String(seq));
      else localStore.removeItem(clearKey);
    } catch {
      setStorageIssue(true);
    }
  }
  function clearView() {
    const settled = page?.turns.filter((t) => t.state !== 'pending').at(-1)?.seq;
    if (settled) hideThrough(Math.max(settled, cleared));
  }
  async function startFresh() {
    if (!page || !clearKey) return;
    setFeedback('');
    setBusy(true);
    try {
      const { fresh } = await exchange(scope, 'fresh', { epoch, conversation: page.id });
      if (alive.current) hideThrough(fresh);
    } catch (reason) {
      if (alive.current)
        setFeedback(
          reason === 'rejected'
            ? 'Nouvelle conversation impossible pendant une réponse ou une pause.'
            : 'Nouvelle conversation non confirmée. Réessaie.',
        );
    } finally {
      if (alive.current) setBusy(false);
    }
  }
  const queueing = !!outbox && (isPending || outbox.items.length > 0 || (outbox.latest?.seq ?? 0) > (last?.seq ?? 0));
  const canStageFiles =
    !!page &&
    !disabled &&
    !uncertain &&
    messageAvailable &&
    before.length === 0 &&
    page.loadedBefore === undefined &&
    (!isPending || queueing);
  useEffect(() => {
    if (!canStageFiles && dragging) {
      dragDepth.current = 0;
      setDragging(false);
    }
  }, [canStageFiles, dragging]);
  // Stream live thinking/tool steps and partial text while a turn is running.
  useEffect(() => {
    if (!isPending || scope.disabled || busy || paused) return;
    const timer = window.setInterval(() => {
      if (!loading.current) reload((n) => n + 1);
    }, 350);
    return () => window.clearInterval(timer);
  }, [isPending, scope.disabled, busy, paused]);

  async function addFiles(list: FileList | File[]) {
    if (!canStageFiles) return;
    const files = Array.from(list);
    if (!files.length) return;
    setFeedback('');
    const currentTotal = attachments.reduce((sum, item) => sum + item.size, 0);
    let runningCount = attachments.length;
    let runningTotal = currentTotal;
    const accepted: PendingAttachment[] = [];
    for (const file of files) {
      if (runningCount >= MAX_ATTACHMENTS) {
        setFeedback(`Maximum ${MAX_ATTACHMENTS} fichiers par message.`);
        break;
      }
      if (file.size > MAX_ATTACHMENT_BYTES) {
        setFeedback(`« ${file.name} » dépasse la limite de 15 Mo.`);
        continue;
      }
      if (runningTotal + file.size > MAX_TOTAL_ATTACHMENT_BYTES) {
        setFeedback('Taille totale des pièces jointes limitée à 30 Mo.');
        break;
      }
      try {
        const { base64, dataUrl } = await readFileAsBase64(file);
        const mime = file.type || 'application/octet-stream';
        accepted.push({
          id: operationId(),
          name: file.name || 'capture.png',
          mime,
          size: file.size,
          base64,
          previewUrl: mime.startsWith('image/') ? dataUrl : undefined,
        });
        runningCount++;
        runningTotal += file.size;
      } catch {
        setFeedback(`Impossible de lire « ${file.name} ».`);
      }
    }
    if (accepted.length && alive.current) {
      setAttachments((prev) => [...prev, ...accepted]);
      composerInput.current?.focus({ preventScroll: true });
    }
  }

  function hasFilePayload(e: DragEvent): boolean {
    const types = e.dataTransfer?.types;
    return !!types && Array.from(types).includes('Files');
  }

  function onDragEnter(e: DragEvent) {
    if (!hasFilePayload(e)) return;
    e.preventDefault();
    if (!canStageFiles) return;
    dragDepth.current++;
    setDragging(true);
  }

  function onDragOver(e: DragEvent) {
    if (!hasFilePayload(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = canStageFiles ? 'copy' : 'none';
  }

  function onDragLeave(e: DragEvent) {
    if (!hasFilePayload(e)) return;
    e.preventDefault();
    if (!canStageFiles) {
      dragDepth.current = 0;
      setDragging(false);
      return;
    }
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setDragging(false);
  }

  function onDrop(e: DragEvent) {
    if (!hasFilePayload(e)) return;
    e.preventDefault();
    dragDepth.current = 0;
    setDragging(false);
    if (!canStageFiles) return;
    if (e.dataTransfer?.files?.length) void addFiles(e.dataTransfer.files);
  }

  function onPaste(e: ClipboardEvent<HTMLTextAreaElement>) {
    const files = Array.from(e.clipboardData?.files ?? []);
    if (files.length > 0) {
      e.preventDefault();
      if (!canStageFiles) return;
      void addFiles(files);
    }
  }

  async function send() {
    if (clearKey && draft.trim() === '/clear' && attachments.length === 0) {
      clearView();
      save('');
      return;
    }
    const hasContent = !!draft.trim() || attachments.length > 0;
    const identity = resolvedCapability.effectiveIdentity;
    if (
      !page ||
      disabled ||
      uncertain ||
      !hasContent ||
      !messageAvailable ||
      !identity ||
      before.length ||
      page.loadedBefore !== undefined ||
      (isPending && !queueing)
    )
      return;
    // The send button is about to be disabled: keep the focus in the form.
    if (document.activeElement instanceof HTMLButtonElement) composerInput.current?.focus({ preventScroll: true });
    setFeedback('');
    setMissingPending(undefined);
    const op = operationId();
    const pendingFiles = attachments;
    let attachmentLines = '';
    if (pendingFiles.length > 0) {
      setBusy(true);
      try {
        const saved = await saveAttachments(
          scope,
          op,
          pendingFiles.map((item) => ({ name: item.name, mime: item.mime, data: item.base64 })),
        );
        saved.forEach((item, idx) => {
          const preview = pendingFiles[idx]?.previewUrl;
          if (preview) attachmentPreviewCache.set(item.path, preview);
        });
        attachmentLines = saved
          .map((item) => `[Pièce jointe : ${item.name} (${item.mime}, ${formatFileSize(item.size)}) -> ${item.path}]`)
          .join('\n');
      } catch (reason) {
        if (alive.current) {
          setBusy(false);
          setFeedback(
            reason === 'refused'
              ? 'Les pièces jointes sont disponibles uniquement en local (« Ce poste »).'
              : reason === 'tooLarge'
                ? 'Pièce jointe trop volumineuse (15 Mo max par fichier).'
                : 'Impossible d’enregistrer les pièces jointes.',
          );
        }
        return;
      }
    }
    const textPart = draft.trim() ? draft : 'Analyse les pièces jointes.';
    const parts = [
      reference ? `Réf : ${reference.canonical}` : '',
      textPart,
      attachmentLines,
    ].filter(Boolean);
    const body = parts.join('\n\n');
    if (new TextEncoder().encode(body).length > 8192) {
      setBusy(false);
      setFeedback('Message trop long. Limite de 8 Kio.');
      return;
    }
    const message: Message = {
      epoch,
      operation: op,
      conversation: page.id,
      message: body,
      previous: page.turns.at(-1)?.seq ?? 0,
      profile: identity.id,
      fingerprint: identity.fingerprint,
    };
    if (queueing && outbox) {
      if (!alive.current) return;
      setBusy(false);
      if (!outbox.add({ ...message, profileIdentity: identity, useDefault: profileSelection.kind === 'default' }, last)) {
        setFeedback('File locale indisponible. Brouillon conservé.');
        return;
      }
      save('');
      writeDraftAnchor(undefined, true);
      setAttachments([]);
      if (reference) onClearReference?.();
      composerInput.current?.focus({ preventScroll: true });
      return;
    }
    const pendingRecord: StoredPendingMessage = {
      ...message,
      profileIdentity: identity,
      draft,
      ...(reference ? { reference: reference.canonical } : {}),
    };
    const pendingJson = JSON.stringify(pendingRecord);
    const key = prefix + page.id;
    try {
      localStore.setItem(key + ':pending', pendingJson);
    } catch {
      setBusy(false);
      setStorageIssue(true);
      return;
    }
    pendingAttachmentIds.current = pendingFiles.map((item) => item.id);
    sent.current = true;
    sequence.current++;
    setBusy(true);
    try {
      const { turn } = await exchange(scope, 'message', message);
      if (!verifyTurnReceipt(pendingRecord, turn, page.id, epoch).ok) throw 'mismatch';
      if (!alive.current) return;
      if (localStorage.getItem(key + ':pending') === pendingJson) {
        localStore.removeItem(key + ':pending');
        const savedDraft = localStorage.getItem(key + ':draft');
        const recovered = matchRecoveredDraft(pendingRecord, savedDraft);
        if (recovered.clearDraft) {
          save('');
        } else if (savedDraft !== null) {
          setDraft(savedDraft);
        }
        const sentIds = new Set(pendingFiles.map((item) => item.id));
        setAttachments((prev) => prev.filter((item) => !sentIds.has(item.id)));
        pendingAttachmentIds.current = [];
        if (recovered.clearReference && reference && reference.canonical === recovered.reference) {
          onClearReference?.();
        }
        if (recovered.clearDraft || savedDraft === null || savedDraft === '') {
          writeDraftAnchor(undefined, true);
        }
      }
      reload((n) => n + 1);
    } catch (reason) {
      sent.current = false;
      if (reason === 'rejected' || reason === 'refused') {
        if (localStorage.getItem(key + ':pending') === pendingJson)
          localStore.removeItem(key + ':pending');
        pendingAttachmentIds.current = [];
        if (alive.current && reason === 'rejected')
          setFeedback('Envoi refusé. Vérifie la dernière réponse avant de réessayer.');
      } else if (alive.current) {
        setUncertain(true);
        if (reason === 'mismatch') {
          setHoldRecovery(true);
          setFeedback('Le reçu renvoyé ne correspond pas à cet envoi. Brouillon conservé, aucun renvoi automatique.');
        }
      }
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
  // Consume the navigation once, after the private read mounts the editor.
  // The reference itself survives space changes and is not a focus request.
  useLayoutEffect(() => {
    if (!revealComposer) return;
    if (before.length) {
      setBefore([]);
      return;
    }
    const input = composerInput.current;
    if (!input) return;
    input.closest('[data-part=composer]')?.scrollIntoView({ block: 'nearest' });
    input.focus({ preventScroll: true });
    if (!page?.turns.length) revealedAt.current = scroller()?.scrollTop ?? null;
    onRevealed?.();
  }, [revealComposer, before, paging, page, onRevealed]);
  const ticket = take && !uncertain && !busy ? linearTicket(draft) : undefined;
  return (
    <div
      className="relative flex flex-1 flex-col"
      onDragEnter={onDragEnter}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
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
          {/* An active silence stays in reach even once nothing is followed. */}
          {(!chiefHome || !!alertsVisit || page.quiet || page.watches.length > 0 || (page.reviews?.length ?? 0) > 0) && (
            <Tracking
              alertsVisit={alertsVisit}
              inspect={inspect}
              consult={consult}
              page={page}
              at={poll.at}
              disabled={disabled}
              offline={scope.disabled}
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
          {page.more && !reachesMark && (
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
          {clearKey && before.length === 0 && (page.turns.length > 0 || hiddenTurns) && (
            <div data-part="chat-clear" className="flex flex-wrap items-center justify-end gap-1 text-xs text-muted-foreground">
              {hiddenTurns && (
                <span className="mr-auto">
                  Historique masqué sur ce poste.{' '}
                  <Button variant="link" className="h-auto px-0 text-xs" onClick={() => hideThrough(0)}>
                    Afficher l’historique
                  </Button>
                </span>
              )}
              <Button
                variant="ghost"
                className="h-7 px-2 text-xs"
                disabled={!shownTurns.some((t) => t.state !== 'pending')}
                title="Masque les messages sur ce poste. Fleet garde le contexte. Raccourci : /clear"
                onClick={clearView}
              >
                Effacer l’affichage
              </Button>
              {scope.board.desktop.chiefFresh && (
                <AlertDialog
                  trigger={
                    <Button variant="ghost" className="h-7 px-2 text-xs" disabled={disabled || uncertain || isPending}>
                      Nouvelle conversation…
                    </Button>
                  }
                  title="Nouvelle conversation ?"
                  action="Nouvelle conversation"
                  variant="default"
                  disabled={disabled || uncertain || isPending}
                  confirm={() => void startFresh()}
                >
                  <p>
                    Le Chief of Staff repart sans le contexte des messages précédents, comme <code>fleet fresh</code>.
                  </p>
                  <p className="mt-2">L’historique reste consultable avec « Afficher l’historique ».</p>
                </AlertDialog>
              )}
            </div>
          )}
          <div data-part="transcript" ref={transcript} aria-live="polite" className="flex-1 not-empty:pt-8 not-empty:pb-10">
            {shownTurns.map((t, i) => {
              const body = (
                <>
                  <UserMessageBubble raw={t.message} sent={t.sent} at={poll.at} />
                  <div className="mt-6 short:mt-5">
                    <h3 className="mb-2.5 flex items-center gap-2 text-sm font-semibold text-foreground">
                      <span
                        aria-hidden
                        className="inline-flex size-5 items-center justify-center rounded-sm bg-surface-strong font-mono text-[11px] font-bold tracking-tight text-foreground"
                      >
                        f_
                      </span>
                      <span>Fleet</span>
                      {t.finished && (
                        <time className="text-xs font-normal text-muted-foreground">
                          {dateLabel(t.finished, poll.at)}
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
                            <Loader2 aria-hidden className="size-3.5 motion-safe:animate-spin" />
                            <span>
                              {t.live?.steps?.length
                                ? 'Fleet exécute…'
                                : isDesktopMessageAvailable(scope.board.desktop)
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
                </>
              );
              const folded = !subject && i < shownTurns.length - FOLD_AFTER && t.state !== 'pending';
              return (
                <article
                  key={t.operation}
                  data-part="message"
                  data-turn-seq={t.seq}
                  data-folded={folded ? '' : undefined}
                  className={cn('mt-10 first:mt-2 short:mt-7', folded && 'mt-1 short:mt-1')}
                >
                  {folded ? (
                    <Disclosure className="border-0" summary={<FoldedTurn turn={t} />}>
                      {body}
                    </Disclosure>
                  ) : (
                    body
                  )}
                </article>
              );
            })}
          </div>
          {before.length > 0 ? (
            <Button variant="outline" onClick={() => setBefore((v) => v.slice(0, -1))}>
              Messages suivants
            </Button>
          ) : paging ? null : (
            <div
              data-part="composer"
              data-sticky={main || stickyComposer ? '' : undefined}
              className={cn(
                'relative mt-auto bg-background pt-3 pb-4 short:py-2',
                (main || stickyComposer) && 'bottom-0 z-10 [@media(min-height:30rem)]:sticky',
              )}
            >
              {away && (
                <button
                  type="button"
                  data-part="follow-latest"
                  aria-label="Dernier message"
                  title="Revenir au dernier message"
                  className="absolute -top-10 right-1 flex size-8 min-[56rem]:-right-11 cursor-pointer items-center justify-center rounded-sm bg-popover text-foreground shadow-overlay hover:bg-surface-strong"
                  onClick={() => {
                    const el = scroller();
                    if (el) el.scrollTop = el.scrollHeight;
                    composerInput.current?.focus({ preventScroll: true });
                  }}
                >
                  <ArrowDown aria-hidden className="size-4" />
                </button>
              )}
              {outbox && <QueuedMessages queue={outbox} last={last} />}
              {feedback && (
                <StatusLabel as="p" tone="warning" role="alert" className="mb-2">
                  {feedback}
                </StatusLabel>
              )}
              <form
                data-dragging={dragging ? 'true' : undefined}
                className={cn(
                  'composer-box relative transition-colors',
                  dragging && 'border-dashed border-foreground/50 bg-secondary/80',
                )}
                onSubmit={(e) => {
                  e.preventDefault();
                  void send();
                }}
              >
                {dragging && (
                  <div
                    data-part="drop-overlay"
                    className="pointer-events-none flex items-center justify-center gap-2 rounded-t-2xl border-b border-dashed border-border/80 bg-secondary/60 px-4 py-2 text-xs font-medium text-foreground"
                  >
                    <Upload aria-hidden className="size-3.5" />
                    <span>Déposer des images ou fichiers pour les joindre</span>
                  </div>
                )}
                {(reference || attachments.length > 0) && (
                  <div className="flex flex-wrap items-center gap-2 px-3.5 pt-3">
                    {reference && (
                      <div
                        data-part="reference-chip"
                        className="inline-flex max-w-full items-center gap-1.5 rounded-lg border border-border/80 bg-background/80 px-2.5 py-1 text-xs text-foreground"
                      >
                        <span className="truncate font-medium">Réf · {reference.label}</span>
                        {onClearReference && (
                          <button
                            type="button"
                            aria-label="Retirer la référence"
                            onClick={onClearReference}
                            className="inline-flex size-4 shrink-0 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground"
                          >
                            <X aria-hidden className="size-3" />
                          </button>
                        )}
                      </div>
                    )}
                    {attachments.map((item) =>
                      item.previewUrl ? (
                        <div
                          key={item.id}
                          data-part="attachment-chip"
                          className="group relative size-13 shrink-0 overflow-hidden rounded-xl border border-border/80 bg-background"
                          title={`${item.name} (${formatFileSize(item.size)})`}
                        >
                          <img
                            src={item.previewUrl}
                            alt={item.name}
                            className="size-full object-cover"
                          />
                          <button
                            type="button"
                            aria-label={`Retirer ${item.name}`}
                            onClick={() => setAttachments((prev) => prev.filter((a) => a.id !== item.id))}
                            className="absolute top-1 right-1 inline-flex size-4 items-center justify-center rounded-sm bg-background/90 text-foreground transition-colors hover:bg-surface-strong"
                          >
                            <X aria-hidden className="size-2.5" />
                          </button>
                        </div>
                      ) : (
                        <div
                          key={item.id}
                          data-part="attachment-chip"
                          className="inline-flex max-w-60 items-center gap-1.5 rounded-lg border border-border/80 bg-background/80 px-2.5 py-1 text-xs text-foreground"
                        >
                          <FileText aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
                          <span className="truncate font-medium">{item.name}</span>
                          <span className="shrink-0 text-xs text-muted-foreground">
                            {formatFileSize(item.size)}
                          </span>
                          <button
                            type="button"
                            aria-label={`Retirer ${item.name}`}
                            onClick={() => setAttachments((prev) => prev.filter((a) => a.id !== item.id))}
                            className="inline-flex size-4 shrink-0 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground"
                          >
                            <X aria-hidden className="size-3" />
                          </button>
                        </div>
                      ),
                    )}
                  </div>
                )}
                <textarea
                  spellCheck={false}
                  autoCorrect="off"
                  ref={composerInput}
                  className="block max-h-[220px] min-h-[42px] w-full resize-none overflow-y-auto border-0 bg-transparent px-4 pt-3.5 pb-1.5 text-base text-foreground outline-none focus:outline-none focus-visible:outline-none placeholder:text-muted-foreground placeholder:opacity-100"
                  aria-label="Message à Fleet"
                  aria-keyshortcuts="Enter Control+Enter Meta+Enter"
                  placeholder={
                    queueing && messageAvailable
                      ? 'Ajouter une consigne après la réponse…'
                      : reference
                      ? 'Poser une question sur cet élément…'
                      : subject
                        ? 'Parler de cette mission…'
                        : messageAvailable ? 'Parler au Chief of Staff…' : 'Préparer un brouillon…'
                  }
                  rows={1}
                  readOnly={busy || uncertain}
                  value={draft}
                  onChange={(e) => {
                    typed.current = true;
                    save(e.target.value);
                  }}
                  onPaste={onPaste}
                  onKeyDown={(e) => {
                    if (submitsMessage(e.nativeEvent)) {
                      e.preventDefault();
                      void send();
                    }
                  }}
                />
                <input
                  ref={fileInput}
                  type="file"
                  multiple
                  disabled={!canStageFiles}
                  aria-label="Sélectionner des fichiers à joindre"
                  hidden
                  onChange={(e) => {
                    if (canStageFiles && e.target.files?.length) void addFiles(e.target.files);
                    e.target.value = '';
                  }}
                />
                <div className="flex items-center justify-between gap-2 px-3 pt-1 pb-2.5">
                  <div className="flex min-w-0 items-center gap-1.5">
                    <button
                      type="button"
                      aria-label="Joindre un fichier"
                      title="Joindre des images ou fichiers (ou glisser-déposer)"
                      disabled={!canStageFiles}
                      onClick={() => fileInput.current?.click()}
                      className="inline-flex size-7 shrink-0 items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
                    >
                      <Paperclip aria-hidden className="size-4" />
                    </button>
                    {(profiles.length > 0 || !!resolvedCapability.staleProfileId) && (
                      <ProfilePicker
                        profiles={profiles}
                        profileStates={resolvedCapability.profileStates}
                        selected={activeProfile}
                        reason={resolvedCapability.reason}
                        staleProfileId={resolvedCapability.staleProfileId}
                        onSelect={selectProfile}
                        onClearSelection={clearProfileSelection}
                        disabled={busy || uncertain}
                      />
                    )}
                    {messageAvailable && (
                      <small className="truncate text-xs text-muted-foreground">
                        {chiefHome
                          ? 'Chief of Staff · actions techniques actives'
                          : subject
                            ? missionTitle(subject.label)
                            : 'Conversation générale'}
                      </small>
                    )}
                  </div>
                  <Button
                    type="submit"
                    variant={main ? 'default' : 'outline'}
                    aria-label={queueing ? 'Mettre en file' : 'Envoyer'}
                    title={queueing ? 'Mettre en file après la réponse (Entrée)' : 'Envoyer (Entrée · Maj+Entrée pour une ligne)'}
                    className="size-8 shrink-0 p-0"
                    disabled={
                      disabled ||
                      uncertain ||
                      (isPending && !queueing) ||
                      !messageAvailable ||
                      (!draft.trim() && attachments.length === 0)
                    }
                  >
                    {queueing ? <ListPlus aria-hidden className="size-4" /> : <ArrowUp aria-hidden className="size-4" />}
                    <span className="sr-only">{queueing ? 'Mettre en file' : 'Envoyer'}</span>
                  </Button>
                </div>
              </form>
              {!messageAvailable && (
                <p
                  data-part="message-unavailable"
                  role="status"
                  className="mt-2 mb-0 px-1 text-sm wrap-anywhere text-muted-foreground"
                >
                  {unavailableReasonCopy(resolvedCapability.reason, resolvedCapability.staleProfileId)}
                </p>
              )}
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
                      setHoldRecovery(false);
                      setFeedback('');
                      settle();
                      reload((v) => v + 1);
                    }}
                  >
                    Vérifier l’envoi
                  </Button>{' '}
                  <Button
                    variant="outline"
                    disabled={disabled || !missingPending}
                    onClick={() => {
                      const key = prefix + page.id + ':pending';
                      if (!missingPending || localStorage.getItem(key) !== missingPending) return;
                      localStore.removeItem(key);
                      setMissingPending(undefined);
                      setHoldRecovery(false);
                      setUncertain(false);
                    }}
                  >
                    Reprendre le brouillon
                  </Button>
                  {conflictingPending !== undefined && (
                    <AlertDialog
                      trigger={<Button variant="outline" disabled={disabled}>Oublier le suivi local</Button>}
                      title="Oublier le suivi de cet envoi ?"
                      action="Oublier le suivi"
                      disabled={disabled || (!!outbox?.items.length && !outbox.stop)}
                      toggled={(open) => {
                        if (open) confirmingPending.current = conflictingPending;
                      }}
                      confirm={forgetTracking}
                    >
                      Le message a peut-être déjà été envoyé. Vérifie la discussion avant de le renvoyer.
                      Fleet conserve ton brouillon et ne renvoie rien.
                    </AlertDialog>
                  )}
                </StatusLabel>
              )}
            </div>
          )}
        </>
      )}
    </div>
  );
}
