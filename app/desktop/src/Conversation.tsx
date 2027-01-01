import { Select } from '@base-ui/react/select';
import { clearCorrections } from './corrections';
import { localStore } from './localKeys';
import { behindModal } from './modal';
import { useCompletion } from './Completion';
import { useLarger } from './Larger';
import { usePoll } from './pollClock';
import { References } from './WebLink';
import { Reply, ThreadLinks } from './Markdown';
import { TurnSteps } from './TurnSteps';
import { distinctNames, knows, shortName, wholeName } from './names';
import {
  ArrowDown,
  ArrowUp,
  Check,
  ChevronDown,
  FileText,
  ListPlus,
  Plus,
  Square,
  Upload,
  X,
} from 'lucide-react';
import {
  Fragment,
  memo,
  useContext,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent,
  type FormEvent,
  type ReactNode,
  type RefObject,
} from 'react';
import { About, Sent, useItsEnd } from '#components/about';
import { Answered, bubble } from '#components/answered';
import { Signed } from '#components/chief';
import { Disclosure } from '#components/disclosure';
import { FootLine } from '#components/foot-line';
import { ImagePreview } from '#components/image-preview';
import { StatusLabel } from '#components/status-label';
import { Stopped } from '#components/stopped';
import { MenuRule, sheet, ToolLine, ToolMenu } from '#components/tool-menu';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, useFollowed, useLate, type Wait } from '#components/ui/button';
import { Grip } from '#components/ui/grip';
import { MessageKeys, underThumb } from '#components/ui/kbd';
import { Input } from '#components/ui/input';
import { Field } from '#components/ui/textarea';
import { cn } from '#lib/utils';
import { among, moment, weave, type Cleared, type Said } from './answers';
import { useCall } from './Call';
import { columns, useMedia } from './media';
import { draftAt } from './draft';
import { MovedMessage, type Reach } from './Moved';
import type { Telling } from './opening';
import type { Place } from './place';
import { presses } from './presses';
import {
  answersOf,
  cachePrefix,
  clearDrafts,
  composing,
  exchange,
  mostAnswers,
  operationId,
  readAttachmentPreview,
  saveAttachments,
  stoppedByOwner,
  submitsMessage,
  type Attention,
  type Change,
  type Message,
  type Page,
  type ProfileOption,
  type SavedAttachment,
  type Subject,
  type Turn,
  type Watch,
} from './dialogue';
import type { Given } from './useAnswers';
import {
  answers, attachmentOnly, goingOn, housed, inField, joins, keepWriting, letter, over, propose, putAway, received, remaining, restored, sending,
  surplus, toSend, typed, type ChatReference, type Writing,
} from './writing';
import {
  INLINE_DEFAULT_PROFILE_ID,
  type CapabilityBlockReason,
  type DraftDefaultAnchor,
  type EvaluatedCapability,
  type StoredPendingMessage,
  type StoredProfileSelection,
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
import { useBack } from './back';
import { dateLabel, momentLabel, unsent } from './board';
import { away, host, onReturn, onToField } from './phone';
import { linearTicket } from './planning';
import type { Cursor, Reading, Scope } from './desktop';
import { fades, Lines } from './fades';
import { doubtful, Followup } from './Followup';
import { Leaving, until, useBehind } from './waiting-line';
import { QueuedMessages, type ChiefQueue } from './ChiefQueue';
import type { ChiefAttention } from './ChiefPage';

export type DiscussionAction = { label: string; open: (ref: ChatReference) => void };

type Props = {
  outbox?: ChiefQueue;
  inspect?: import('./proofs').ReviewResult;
  consult?: import('./proofs').ReviewResult;
  clearDecisions: () => void;
  scope: Scope;
  subject?: Subject;
  /** Behind another space it keeps its place and its drafts, and reads nothing. */
  active: boolean;
  open: (topic?: Subject) => void;
  /** The palette led here: show a pending message without checking it, until a person asks. */
  deferred: boolean;
  settle: () => void;
  /** Where the owner reads. What waits, and what moves the view to it, belong to the workspace. */
  place: Place;
  /** What waits for the owner. It stays at the top with columns, and is one of the messages on one page. */
  opening: ReactNode;
  /** It stays there beside the day too, in a window of any height. */
  pinned?: boolean;
  /** Its field shows alone, under the day: it writes after the last messages, and says itself what it lacks. */
  alone?: boolean;
  /** On one page the opening comes after the answers given by then, and what was said. A new one brings it to the end. */
  raised: { answers: number };
  /** What the owner answered since the window opened. */
  given: readonly Given[];
  /** The newest page was read, with its answers, or could not be. An older one does not say who was answered last. */
  onRead: (answers: Page['answers']) => void;
  /** What the owner missed while they were away, from an older daemon. */
  since?: ReactNode;
  /** What the Chief told by itself, before this opening and since, and who learns that an opening is drawn. */
  spoken?: {
    before: readonly Telling[];
    since: readonly Telling[];
    openingKey?: string;
    through?: Cursor;
    drew: (nth: number) => void;
  };
  /** What its words open. */
  reach: Reach;
  /** The Chief or the queue has a message of the owner. */
  onSent?: () => void;
  /** Import a Linear ticket as a mission. The message stays where it is. */
  take?: (ticket: string) => void;
  /** What another part of the app proposes to talk about, until its draft is open. */
  reference?: ChatReference | null;
  onReferenced?: () => void;
  revealComposer?: boolean;
  onRevealed?: () => void;
  /** Unified Chief-of-Staff home mode: hides legacy mission history noise. */
  chiefHome?: boolean;
  /** A search request can precede the first conversation page. */
  alertsVisit?: number;
  /** Report resolved composer availability so the space header never contradicts the composer. */
  onMessageAvailabilityChange?: (available: boolean) => void;
  /** Report whether a local conversation draft (text, attachment or reference) is currently held. */
  onDraftChange?: (hasDraft: boolean) => void;
  /** Opens « Ce qu’il fait pour toi » from the Chief's menu. */
  openChiefPage?: () => void;
  /** « Ce qu’il fait pour toi » is showing now. */
  onChiefPage?: boolean;
  /** Shares the loaded watches, review follow-ups and silence policy with « Ce qu’il fait pour toi ». */
  onAttention?: (state: { data?: ChiefAttention; error: boolean }) => void;
  /** Lets « Ce qu’il fait pour toi » reload or apply watch changes against the same conversation state. */
  chiefOps?: RefObject<{ reload: () => void; apply: (data: Attention) => void } | null>;
  /** What stops every message from here, said above the field. */
  stopped?: ReactNode;
  /** The agents at work, when nothing waits. */
  atWork?: ReactNode;
  /** Its field is at rest while the owner writes in another one. This brings it alive. */
  wake?: () => void;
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
  /** The proposal it goes with. Without one it goes with the owner's own text. */
  about?: string;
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

const attachmentLine = ({ name, mime, size, path }: SavedAttachment) =>
  `[Pièce jointe : ${name} (${mime}, ${formatFileSize(size)}) -> ${path}]`;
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
        className="m-0 overflow-hidden rounded-xl border border-edge has-[button:focus-visible]:outline-2 has-[button:focus-visible]:outline-offset-2 has-[button:focus-visible]:outline-ring"
      >
        <ImagePreview
          src={src}
          name={item.name}
          className="block cursor-zoom-in outline-none"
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

export function providerLabel(provider: string): string {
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

/**
 * What a finger needs is written on it: the picture of a list that leaves has lost its role. In a sheet it has the room of
 * its mark before it is chosen, so that no name takes one more line, and the sheet its height, as they leave.
 */
const choiceRow =
  'flex cursor-pointer items-center justify-between gap-2 rounded-sm px-2.5 py-2 text-xs text-foreground pointer-coarse:py-3 upright:px-2 upright:not-data-selected:pr-8';

function ProfilePicker({
  field,
  profiles,
  profileStates,
  selected,
  reason,
  staleProfileId,
  onSelect,
  onClearSelection,
  disabled,
}: {
  /** The message it is for. */
  field: RefObject<HTMLTextAreaElement | null>;
  profiles: ProfileOption[];
  profileStates: Map<string, EvaluatedCapability>;
  selected?: ProfileOption;
  reason?: CapabilityBlockReason;
  staleProfileId?: string;
  onSelect: (id: string) => void;
  onClearSelection: () => void;
  disabled: boolean;
}) {
  const root = useRef<Select.Root.Actions>(null);
  const chosen = useRef(false);
  const [open, setOpen] = useState(false);
  const [times, setTimes] = useState(0);
  useBack(open, () => root.current?.close());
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
      actionsRef={root}
      disabled={disabled}
      onOpenChange={(open, { reason }) => {
        setOpen(open);
        chosen.current = reason === 'item-press';
      }}
      // It only hides once it is closed: another one takes its place, and the one that leaves fades.
      onOpenChangeComplete={(open) => !open && setTimes(times + 1)}
      value={selected?.id ?? null}
      onValueChange={(id) => {
        if (id === '') onClearSelection();
        else if (id) onSelect(id);
      }}
    >
      <div data-part="profile-picker" data-usual={selected?.default || undefined} className="min-w-0">
        <Select.Trigger
          aria-label="Choisir le profil et le modèle"
          className="flex h-8 max-w-full cursor-pointer items-center gap-1.5 rounded-md px-2 text-xs text-muted-foreground hover:bg-accent disabled:cursor-default disabled:opacity-50 phone:h-11"
        >
          {selected ? (
            <>
              <span className="shrink-0 font-medium text-foreground thin:hidden">{providerLabel(selected.provider)}</span>
              <span aria-hidden className="thin:hidden">·</span>
              <span className="truncate">{shortModelName(selected.model)}</span>
              {selected.effort && <span className="shrink-0 thin:hidden">{selected.effort}</span>}
            </>
          ) : (
            <span className="truncate">
              {staleProfileId ?? (reason === 'changedDefault' ? 'Confirmer le profil' : 'Choisir un profil')}
            </span>
          )}
          <ChevronDown aria-hidden className="size-3 shrink-0" />
        </Select.Trigger>
      </div>
      <Select.Portal key={times}>
        <Select.Backdrop className={cn('fixed inset-0 z-30', sheet.veil)} />
        <Select.Positioner ref={fades} side="top" sideOffset={8} align="start" alignItemWithTrigger={false} className={cn('z-30', sheet.edge)}>
          <Select.Popup
            data-part="profile-list"
            aria-label="Profils Fleet"
            // One is chosen to be written to. On a phone the field would open its keyboard.
            finalFocus={() => (chosen.current && !host ? field.current : true)}
            className="picker-list rises w-[23rem]"
          >
            <Grip close={() => root.current?.close()} />
            <Lines open={open}>
              {staleProfileId && (
                <Select.Item value="" className={cn(choiceRow, 'font-medium')}>
                  {resetLabel}
                </Select.Item>
              )}
              {groups.map(({ provider, items }, i) => (
                <Select.Group key={provider} className={i || staleProfileId ? 'mt-1.5 border-t pt-1.5' : undefined}>
                  <Select.GroupLabel className="px-2.5 py-1 text-xs font-semibold text-muted-foreground upright:px-2">
                    {providerLabel(provider)}
                  </Select.GroupLabel>
                  {items.map((item) => {
                    const state = profileStates.get(item.id);
                    const meta = optionMetaLine(item, state);
                    return (
                      <Select.Item
                        key={item.id}
                        value={item.id}
                        className={choiceRow}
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
            </Lines>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

function UserMessageBubble({ raw, sent, at }: { raw: string; sent: number; at: string }) {
  const parsed = parseUserMessage(raw);
  return (
    <div className={bubble}>
      <h3 className="sr-only">
        Toi, <time>{dateLabel(sent, at)}</time>
      </h3>
      {parsed.ref && <Sent reference={parsed.ref} />}
      {parsed.attachments.length > 0 && (
        <div className={cn('flex flex-wrap items-start gap-2', parsed.text && 'mb-2')}>
          {parsed.attachments.map((item, idx) => (
            <SentAttachmentChip key={`${item.path}-${idx}`} item={item} />
          ))}
        </div>
      )}
      {parsed.text && <p className={said}><References text={parsed.text} /></p>}
    </div>
  );
}

/** One exchange: what the owner wrote, then what the Chief made of it. */
const Exchange = memo(function Exchange({ turn, at, leaves }: {
  turn: Pick<Turn, 'message' | 'sent' | 'state' | 'finished' | 'live' | 'steps' | 'reply'>;
  at: string;
  /** What is said of one whose receipt is still to come. */
  leaves?: ReactNode;
}) {
  const { state, finished, live } = turn;
  const steps = state === 'pending' ? live?.steps : turn.steps;
  const halted = stoppedByOwner(turn);
  const words = state === 'answered' || halted ? (turn.reply ?? '') : state === 'pending' ? live?.text : undefined;
  return (
    <>
      <UserMessageBubble raw={turn.message} sent={turn.sent} at={at} />
      <div className="mt-4">
        {!leaves && <Signed at={finished} now={at} />}
        {!!steps?.length && <TurnSteps steps={steps} active={state === 'pending'} />}
        {words ? (
          <Reply body={words} />
        ) : (
          state !== 'answered' && !halted && (
            <p className={cn(said, 'text-muted-foreground')}>
              {leaves ??
                (state === 'pending'
                  ? 'Je regarde…'
                  : state === 'interrupted'
                    ? 'Réponse interrompue au redémarrage.'
                    : 'Le Chief n’a pas pu répondre.')}
            </p>
          )
        )}
        {halted && (
          <p className={cn(said, 'text-muted-foreground', (words || !!steps?.length) && 'mt-2')}>
            {steps?.some(({ kind }) => kind === 'tool')
              ? 'Réponse arrêtée. Ce qui était déjà fait reste fait.'
              : 'Réponse arrêtée.'}
          </p>
        )}
      </div>
    </>
  );
});

/** Fleet books an alert before sending it, so only `sent` is a delivery. */
const unconfirmed = (w: Watch) => !!w.alert && w.alert !== 'sent';

function deadlineState(watch: Watch, at: string, quiet: boolean) {
  if (watch.deadline == null || watch.state !== 'active' || watch.alert === 'sent') return;
  if (watch.checked > watch.deadline || Date.parse(at) > watch.deadline) return 'passed';
  if (!quiet && !watch.alert) return 'inactive';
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

function Tracking({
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
  inspect?: Props['inspect'];
  consult?: Props['consult'];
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
  // Two projects can use one slug, so the thread names what a line stops. One that has left the reading has only the
  // words of its label: the slug itself could designate its namesake.
  const known = (w: Watch) => knows(w.thread, board);
  const threadOf = (w: Watch) => (known(w) ? w.thread : shortName(w.label, board));
  const nameOf = distinctNames(watches.map(threadOf), board);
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
          name={nameOf(threadOf(item))}
          whole={wholeName(known(item) ? item.thread : item.label, board)}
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

/** What came of the last act of the page. */
function Feedback({ children }: { children: string }) {
  const told = useBehind(children);
  return (
    told && (
      <StatusLabel as="p" tone="warning" role="alert" className="mt-0 mb-2">
        {told}
      </StatusLabel>
    )
  );
}

/** Nothing is hidden when storage is unreadable. */
function clearedThrough(key: string | undefined): Cleared {
  if (!key) return { seq: 0, at: 0 };
  try {
    const [seq, at, ...decisions] = (localStorage.getItem(key) ?? '').split(' ');
    return { seq: Number(seq) || 0, at: Number(at) || 0, decisions: decisions.length ? decisions : undefined };
  } catch {
    return { seq: 0, at: 0 };
  }
}

export function Conversation({
  outbox,
  inspect,
  consult,
  scope,
  subject,
  active,
  open,
  clearDecisions,
  deferred,
  settle,
  place,
  opening,
  pinned,
  alone,
  raised,
  given,
  onRead,
  since,
  spoken,
  reach,
  onSent,
  take,
  reference,
  onReferenced,
  revealComposer,
  onRevealed,
  chiefHome,
  alertsVisit,
  onMessageAvailabilityChange,
  onDraftChange,
  openChiefPage,
  onChiefPage,
  onAttention,
  chiefOps,
  stopped,
  atWork,
  wake,
}: Props) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const prefix = cachePrefix(scope);
  /** `ended`: its last turn was read alone and is over. The page is read again, for what came after it. */
  const [page, setPage] = useState<Page & { loadedBefore?: Turn; ended?: boolean }>();
  const id = useRef<string | undefined>(subject?.saved ?? (!subject ? 'global' : undefined));
  const [offset, setOffset] = useState(0);
  /** The first turn of each page that the owner left behind on the way to older ones. */
  const [before, setBefore] = useState<Turn[]>([]);
  const [revision, reload] = useState(0);
  const [asked] = useState(presses);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [writing, setWriting] = useState<Writing>({ own: '', proposals: [] });
  /** The same for what ends later: a receipt, a page. */
  const latest = useRef(writing);
  const about = writing.proposals.at(-1);
  const draft = inField(writing);
  const [attachments, setAttachments] = useState<PendingAttachment[]>([]);
  /** The files of the message that this window sent, until it is settled. */
  /** The files that left with a message of this window. */
  const pendingAttachmentIds = useRef<{ operation: string; ids: string[] }>(undefined);
  const held = useRef(attachments);
  useLayoutEffect(() => {
    held.current = attachments;
  }, [attachments]);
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
  const hasDraft = !!writing.own || writing.proposals.length > 0 || attachments.length > 0 || !!reference;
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
  const pageWatches = page?.watches;
  const pageReviews = page?.reviews;
  const pageQuiet = page?.quiet;
  const hasError = !!error;
  useEffect(() => {
    onAttention?.({
      data: pageWatches ? { watches: pageWatches, reviews: pageReviews ?? [], quiet: !!pageQuiet } : undefined,
      error: hasError,
    });
  }, [pageWatches, pageReviews, pageQuiet, hasError, onAttention]);
  useLayoutEffect(() => {
    if (!chiefOps) return;
    chiefOps.current = {
      reload: () => reload((n) => n + 1),
      apply: (data) => {
        sequence.current++;
        setPage((p) => p && { ...p, ...data });
      },
    };
    return () => {
      chiefOps.current = null;
    };
  }, [chiefOps]);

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
  const [halting, setHalting] = useState(false);
  /** The text of each message this window sent without a subject or a file. */
  const wordsSent = useRef(new Map<string, string>());
  const [missingPending, setMissingPending] = useState<string>();
  const [conflictingPending, setConflictingPending] = useState<string>();
  const confirmingPending = useRef<string | undefined>(undefined);
  const [holdRecovery, setHoldRecovery] = useState(false);
  const transcript = useRef<HTMLDivElement>(null);
  const composerInput = useRef<HTMLTextAreaElement>(null);
  const atRest = useRef<HTMLButtonElement>(null);
  /** What was typed in this window and has not left, by what it is about: `undefined` is the text of the owner. */
  const wrote = useRef(new Set<string | undefined>());
  /** The receipt that the device had when this window opened: a send that was cut, whichever window made it. */
  const cut = useRef<string>(undefined);
  const foot = useRef<HTMLDivElement>(null);
  const [unseen, setUnseen] = useState({ latest: false, request: false });
  useLayoutEffect(() => place.attach(transcript.current!, foot.current!, setUnseen), [place]);

  /** What the owner has just sent. It shows at once, and its words stay in the draft until its receipt. */
  const [leaving, leave] = useState<StoredPendingMessage & { files: string[]; sent: number }>();
  const [wait, tell] = useState<Wait>();
  /** What the owner writes while a message leaves. It joins the field once the receipt says what stays there. */
  const next = draftAt<string>(prefix + (subject?.id ?? 'global') + ':next:draft');
  const ahead = next.use() ?? '';
  const leaves = !!leaving && (busy || uncertain);
  /** What comes after it is kept apart. A subject brought since has its own text. */
  const apart = leaves && (!about || !!about.sent);
  const written = apart ? ahead : busy || uncertain ? draft : goingOn(draft, ahead);
  /** The files of the field. Those of a message that leaves went with it. */
  const files = attachments.filter((item) => item.about === about?.canonical && !(leaves && leaving.files.includes(item.id)));
  /** What is typed ahead is no longer about what leaves. */
  const topics = leaves ? writing.proposals.filter(({ sent }) => !sent) : writing.proposals;
  useItsEnd(composerInput, topics.at(-1));
  const [storageIssue, setStorageIssue] = useState(false);
  /** Whether the device refused what this window wrote last. */
  const refused = useRef(false);
  const alive = useRef(true);
  const sequence = useRef(0);
  const loading = useRef(false);
  /** The `sequence` that the turn being written is read in. A page and this turn are never read together. */
  const following = useRef<number>(undefined);
  /** The page was to be read during that time. */
  const overdue = useRef(false);
  const paused = scope.board.paused;
  const disabled = scope.disabled || paused || busy;
  /** Of the conversation: an older page does not hold it. */
  const last = page?.loadedBefore ? undefined : page?.turns.at(-1);
  /** What the owner has sent, at once or through the queue. The view follows each one once it shows. */
  const sent = useRef(new Set<string>());
  useLayoutEffect(() => {
    if (leaving) place.follow(true);
  }, [leaving, place]);
  useLayoutEffect(() => {
    /** Once its draft has gone too: until then its words would come back in the field for a moment. */
    if (!busy && !uncertain && page?.turns.some(({ operation }) => operation === leaving?.operation)) leave(undefined);
  }, [page, busy, uncertain, leaving]);
  useLayoutEffect(() => {
    if (!page || !ahead || busy || uncertain) return;
    const { writing: kept } = newest();
    wrote.current.add(kept.proposals.at(-1)?.canonical);
    /** Gone first: a device that is full has the room for them once. */
    next.set(null);
    write(typed(kept, goingOn(inField(kept), ahead)));
  }, [!page, ahead, busy, uncertain]);
  useLayoutEffect(() => {
    const shown = page?.turns.filter((turn) => sent.current.delete(turn.operation));
    if (shown?.length) place.follow(true);
  }, [page, place]);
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
  /** Whether this device keeps it. */
  function write(next: Writing) {
    latest.current = next;
    setWriting(next);
    const kept = !!next.own || next.proposals.length > 0;
    if (kept && profileSelection.kind === 'default' && page) {
      writeDraftAnchor(draftDefaultAnchor === undefined ? currentDefaultAnchor() : draftDefaultAnchor, true);
    }
    const key = prefix + id.current;
    try {
      keepWriting(key, next);
      if (!kept && !attachments.length) {
        localStore.removeItem(key + ':draft-profile');
        setDraftDefaultAnchor(undefined);
      }
      setStorageIssue(false);
      refused.current = false;
      return true;
    } catch {
      setStorageIssue(true);
      refused.current = true;
      return false;
    }
  }
  /** The owner changes what the field shows. */
  function type(text: string) {
    if (apart) return next.set(text);
    wrote.current.add(about?.canonical);
    write(typed(latest.current, text));
  }
  /** From a button that leaves once it is pressed: the next letter is for the message. */
  const toMessage = () => (wake ? wake() : onToField(composerInput.current));
  function takeOut(file: string) {
    setAttachments((all) => all.filter((item) => item.id !== file));
    toMessage();
  }
  /** The files being read, by what they are for. */
  const reads = useRef(new Set<{ about?: string }>());
  /** What is in the field leaves with its files, even with those that are still being read. */
  function leaveField() {
    const { canonical } = latest.current.proposals.at(-1) ?? {};
    write(putAway(latest.current));
    setAttachments((all) => all.filter((item) => item.about !== canonical));
    for (const read of reads.current) if (read.about === canonical) reads.current.delete(read);
    wrote.current.delete(canonical);
  }
  /** Another window may have written since: what the device keeps goes before what this one shows, if it could keep it. */
  function newest(message?: StoredPendingMessage) {
    try {
      const [own, about] = [':draft', ':about:draft'].map((name) => localStorage.getItem(prefix + id.current + name));
      const writing = refused.current || (own === null && about === null) ? latest.current : restored(own, about, message);
      return { writing, apart: about !== null };
    } catch {
      return { writing: latest.current, apart: false };
    }
  }
  /** The Chief or the queue has a message: its text and its files are no longer to send. */
  function arrived(message: StoredPendingMessage) {
    const mine = pendingAttachmentIds.current?.operation === message.operation;
    const gone = new Set(mine ? pendingAttachmentIds.current?.ids : []);
    /** Another window sent it: the files of this one did not leave. */
    const left = mine ? [] : [...held.current, ...reads.current];
    const { writing, apart } = newest(message);
    /** What was typed here is of this window, whatever another one sent or wrote since. */
    const now = mine ? writing : over(writing, latest.current, wrote.current);
    const answered = answers(now, message);
    /** The text of the owner leaves with a send of this window, or with one that was cut before it opened. */
    const theirs = !mine && answered === undefined && cut.current !== message.operation;
    const next = received(now, message, left, apart, theirs || (!mine && wrote.current.has(answered)));
    write(next);
    setAttachments((all) => housed(all.filter((item) => !gone.has(item.id)), next));
    for (const about of wrote.current)
      if (about === undefined ? !next.own : !next.proposals.some(({ canonical }) => canonical === about))
        wrote.current.delete(about);
    if (mine) pendingAttachmentIds.current = undefined;
  }
  useLayoutEffect(() => {
    if (!reference || !page) return;
    const base = over(newest().writing, latest.current, wrote.current);
    /** What is typed ahead goes to the field it was typed in: the reference waits until it is there. */
    if ((busy || uncertain) && (ahead || joins(base, reference))) return;
    const next = propose(base, reference, [...attachments, ...reads.current]);
    const top = next.proposals.at(-1)?.canonical;
    const prior = base.proposals.find((one) => !next.proposals.some((kept) => kept.canonical === one.canonical));
    if (write(next)) reference.taken?.();
    if (top && (reference.wrote || (prior && wrote.current.has(prior.canonical)))) {
      if (prior && prior.canonical !== top) wrote.current.delete(prior.canonical);
      wrote.current.add(top);
    }
    onReferenced?.();
  }, [reference, page, busy, uncertain, ahead]);

  useEffect(() => {
    if (!active || scope.disabled || busy || (!id.current && paused)) return asked.end();
    const n = ++sequence.current;
    const current = () => alive.current && sequence.current === n;
    async function load() {
      const data = await exchange(scope, 'conversation', {
        epoch,
        conversation: id.current,
        open:
          !id.current && subject
            ? { key: subject.id, thread: subject.thread, root: subject.root }
            : undefined,
        before: before.at(-1)?.seq,
        offset,
      });
      if (!current()) return;
      if (id.current && data.id !== id.current) throw 'invalid';
      id.current = data.id;
      const key = prefix + data.id;
      const answers = answersOf(data.answers);
      setPage({ ...data, answers, loadedBefore: before.at(-1) });
      if (!before.length) onRead(answers);
      let pending: string | null;
      try {
        if (!page) {
          latest.current = restored(localStorage.getItem(key + ':draft'), localStorage.getItem(key + ':about:draft'));
          wrote.current.clear();
          cut.current = parsePendingMessage(localStorage.getItem(key + ':pending') ?? '')?.operation;
          setWriting(latest.current);
          const storedAnchor = parseDraftDefaultAnchor(localStorage.getItem(key + ':draft-profile'));
          if (storedAnchor !== undefined) {
            setDraftDefaultAnchor(storedAnchor);
          } else if (latest.current.own || latest.current.proposals.length) {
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
        /** Another window found the receipt of what this one sent. */
        if (uncertain && leaving && data.turns.some(({ operation }) => operation === leaving.operation)) arrived(leaving);
        /** Another window sent the text that both had, and its receipt is gone: this one would send it again. */
        else if (page && !storageIssue) {
          const kept = restored(localStorage.getItem(key + ':draft'), localStorage.getItem(key + ':about:draft'));
          const files = [...held.current, ...reads.current];
          const next = remaining(latest.current, kept, data.turns.map(({ message }) => message), (about) =>
            wrote.current.has(about) || (!!about && files.some((file) => file.about === about)));
          if (next.own !== latest.current.own || next.proposals.length < latest.current.proposals.length) write(next);
        }
        leave(undefined);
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
      if (!current()) return;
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
      arrived(request);
      setUncertain(false);
      if (!before.length && !data.turns.some((t) => t.operation === turn.operation)) {
        reload((n) => n + 1);
      }
    }
    loading.current = true;
    load()
      .then(() => {
        if (current()) setError('');
      })
      .catch((reason) => {
        if (!current()) return;
        issue(reason);
        if (!before.length) onRead(undefined);
      })
      .finally(() => {
        if (!current()) return;
        loading.current = false;
        asked.end();
      });
    return () => {
      loading.current = false;
      sequence.current++;
    };
  }, [active, revision, offset, before, scope.disabled, busy, paused, deferred, outbox?.latest?.operation]);

  // A slow operation lookup must finish even when snapshots arrive faster.
  const poll = usePoll(active);
  useEffect(() => {
    if (loading.current || scope.disabled || busy) return;
    if (following.current === sequence.current) overdue.current = true;
    else reload((n) => n + 1);
  }, [poll]);
  useEffect(() => onReturn(() => reload((n) => n + 1)), []);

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
    toMessage();
    pendingAttachmentIds.current = undefined;
    setConflictingPending(undefined);
    leave(undefined);
    setUncertain(false);
    setError('');
    setFeedback('');
    reload((v) => v + 1);
  }

  const isPending = page?.turns.at(-1)?.state === 'pending';
  // Nobody sees this list: `Workspace` gives `chiefHome` to the only conversation of the window. Its labels are slugs
  // without a project: before it shows again, the daemon has to give the project of each mission.
  const missionName = distinctNames((page?.index ?? []).map(({ label }) => label), scope.board);
  const clearKey = !subject && page ? prefix + page.id + ':cleared' : undefined;
  const clearChiefKey = clearKey ? clearKey + ':chief' : undefined;
  const [clearMark, setClearMark] = useState<Cleared & { key: string }>();
  const stored = clearedThrough(clearKey);
  /** Another window can change it: it is read each time, and stays the same one until then. */
  const storedMark = useMemo(() => stored, [stored.seq, stored.at, stored.decisions?.join(' ')]);
  const cleared = clearKey && clearMark?.key === clearKey ? clearMark : storedMark;
  /** What the Chief told by itself is hidden by its rank in this session, and by its cleared reading + ranks across reloads. */
  const [masked, mask] = useState<readonly number[]>([]);
  type ClearedChief = { opening: string; through?: Cursor; ranks?: number[]; at?: number };
  const parseClearedChief = (raw: string | null): ClearedChief | null => {
    if (!raw) return null;
    if (raw.startsWith('{')) {
      try {
        const parsed = JSON.parse(raw) as Partial<ClearedChief>;
        return {
          opening: typeof parsed.opening === 'string' ? parsed.opening : '',
          through: parsed.through,
          ranks: Array.isArray(parsed.ranks)
            ? parsed.ranks.filter((n): n is number => Number.isSafeInteger(n) && n >= 0)
            : undefined,
          at: typeof parsed.at === 'number' && Number.isFinite(parsed.at) ? parsed.at : undefined,
        };
      } catch {
        return null;
      }
    }
    return { opening: raw };
  };
  const [clearedChief, setClearedChief] = useState<{ key: string; mark: ClearedChief | null }>();
  const hiddenChief: ClearedChief | null = clearChiefKey
    ? clearedChief?.key === clearChiefKey
      ? clearedChief.mark
      : (() => {
          try {
            return parseClearedChief(localStorage.getItem(clearChiefKey));
          } catch {
            return null;
          }
        })()
    : null;
  const sameClearedReading = () => {
    if (!hiddenChief) return false;
    if (hiddenChief.opening && spoken?.openingKey === hiddenChief.opening) return true;
    const saved = hiddenChief.through;
    const cur = spoken?.through;
    return !!saved && !!cur && cur.epoch === saved.epoch && cur.seq === saved.seq && cur.witness === saved.witness;
  };
  const chiefClearedItem = (item: Telling) => {
    if (!hiddenChief) return false;
    if (item.opening) return sameClearedReading();
    const ranks = hiddenChief.ranks ?? [];
    if (!ranks.includes(item.nth)) return false;
    if (sameClearedReading()) return true;
    return !hiddenChief.opening && !spoken?.openingKey && moment(item) <= (hiddenChief.at ?? cleared.at);
  };
  const hiddenTurns = !!page && (cleared.seq > 0 || cleared.at > 0 || masked.length > 0 || !!hiddenChief);
  // Older pages hold only cleared turns once this one reaches the marker; before that they still page back to it.
  const reachesMark = hiddenTurns && (page.turns[0]?.seq ?? 0) <= cleared.seq;
  const told = useMemo(
    () => weave(page ?? { turns: [], more: false }, given, page?.loadedBefore?.sent, cleared),
    [page, given, cleared],
  );
  const times = told.flatMap((item) => ('answer' in item ? moment(item.answer) : []));
  /** It is on the last page, the only one with a field, so with something that clears. */
  const heard = (when: 'before' | 'since') =>
    before.length
      ? []
      : (spoken?.[when] ?? []).filter((item) => !masked.includes(item.nth) && !chiefClearedItem(item));
  const shown = [...heard('before'), ...heard('since')];
  /** The oldest answer of a full page: the daemon can have older ones that it leaves out. */
  const oldest = page?.answers?.length === mostAnswers ? page.answers[0].id : undefined;
  /** All that shows was said by then. */
  const end = Math.max(cleared.at, last?.sent ?? 0, ...times, ...shown.map(moment));
  /** Where the page ended when each of the news came: its board can be older than the last message. */
  const [came, arrive] = useState<ReadonlyMap<number, number>>(new Map());
  const latestPage = before.length === 0 && page?.loadedBefore === undefined;
  const news = latestPage ? (spoken?.since.filter(({ nth, opening }) => !opening && !came.has(nth)) ?? []) : [];
  if (news.length) arrive(new Map([...came, ...news.map(({ nth }): [number, number] => [nth, end])]));
  /** The turns up to this one, the answers that show, and what shows of what the Chief told by itself. */
  function hideThrough(
    seq: number,
    at = Math.max(cleared.at, ...times),
    ranks = [...masked, ...shown.map(({ nth }) => nth)],
  ) {
    if (!clearKey) return;
    mask(ranks);
    const mergedRanks =
      ranks.length > 0
        ? [...new Set([...(sameClearedReading() ? (hiddenChief?.ranks ?? []) : []), ...ranks])]
        : [];
    const nextChief: ClearedChief | null =
      mergedRanks.length > 0
        ? {
            opening: (shown.length > 0 ? spoken?.openingKey : hiddenChief?.opening) ?? hiddenChief?.opening ?? '',
            through: shown.length > 0 ? spoken?.through : hiddenChief?.through,
            ranks: mergedRanks,
            at: Math.max(at, ...shown.map(moment), hiddenChief?.at ?? 0),
          }
        : null;
    if (clearChiefKey) setClearedChief({ key: clearChiefKey, mark: nextChief });
    const last = told.flatMap((item) => ('answer' in item && moment(item.answer) === at ? item.answer.decision : []));
    const decisions = at > 0 ? [...new Set([...(at === cleared.at ? (cleared.decisions ?? []) : []), ...last])] : [];
    setClearMark({ key: clearKey, seq, at, decisions });
    try {
      if (at > 0) localStore.setItem(clearKey, [seq, at, ...decisions].join(' '));
      else if (seq > 0) localStore.setItem(clearKey, String(seq));
      else localStore.removeItem(clearKey);
      if (clearChiefKey) {
        if (nextChief) localStore.setItem(clearChiefKey, JSON.stringify(nextChief));
        else localStore.removeItem(clearChiefKey);
      }
    } catch {
      setStorageIssue(true);
    }
  }
  function clearView() {
    const settled = page?.turns.filter((t) => t.state !== 'pending').at(-1)?.seq ?? 0;
    hideThrough(Math.max(settled, cleared.seq));
  }
  const stoppable =
    !!scope.board.desktop.chiefStop && isPending && !disabled && !before.length && page?.loadedBefore === undefined;
  /** What was written stays. A message stopped before anything was goes back to its field, unless the next one is there. */
  async function halt() {
    const operation = page?.turns.at(-1)?.operation;
    if (!stoppable || halting || !operation) return;
    setFeedback('');
    setHalting(true);
    try {
      const { turn } = await exchange(scope, 'stop', { epoch, operation });
      if (!alive.current) return;
      const text = wordsSent.current.get(operation);
      const draft = over(newest().writing, latest.current, wrote.current);
      const next = !!draft.own || draft.proposals.length > 0 || held.current.length > 0 || reads.current.size > 0;
      if (text && turn && stoppedByOwner(turn) && !turn.reply && !turn.steps?.length && !next) write(typed(draft, text));
      reload((n) => n + 1);
    } catch (reason) {
      if (alive.current) setFeedback(unsent(reason) ?? 'Arrêt non confirmé. Réessaie.');
    } finally {
      if (alive.current) {
        setHalting(false);
        onToField(composerInput.current);
      }
    }
  }
  const haltKey = useEffectEvent((e: KeyboardEvent) => {
    if (e.key !== '.' || !(e.metaKey || e.ctrlKey) || e.altKey || composing(e) || behindModal(e)) return;
    if (!stoppable || !composerInput.current?.checkVisibility()) return;
    e.preventDefault();
    if (!e.repeat) void halt();
  });
  useEffect(() => {
    document.addEventListener('keydown', haltKey);
    return () => document.removeEventListener('keydown', haltKey);
  }, []);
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
          unsent(reason) ??
            (reason === 'rejected'
              ? 'Nouvelle conversation impossible pendant une réponse ou une pause.'
              : 'Nouvelle conversation non confirmée. Réessaie.'),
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
  /** Only the turn being written, unless the page itself is in doubt. What a newer page has replaced is dropped. */
  const follow = useEffectEvent(() => {
    if (loading.current || following.current === sequence.current || away()) return;
    const operation = page?.turns.at(-1)?.operation;
    if (!operation || page?.ended || error || uncertain) return reload((n) => n + 1);
    const read = sequence.current;
    const current = () => alive.current && sequence.current === read;
    following.current = read;
    overdue.current = false;
    exchange(scope, 'operation', { epoch, operation })
      .then(
        ({ turn }) => {
          if (!current()) return;
          const ended = turn?.state !== 'pending';
          if (turn)
            setPage((was) =>
              was?.turns.at(-1)?.operation === operation
                ? { ...was, turns: [...was.turns.slice(0, -1), turn], ended }
                : was,
            );
          if (ended || overdue.current) reload((n) => n + 1);
        },
        () => current() && reload((n) => n + 1),
      )
      .finally(() => {
        if (following.current === read) following.current = undefined;
      });
  });
  // Stream live thinking/tool steps and partial text while a turn is running.
  const follows = isPending || !!page?.ended;
  useEffect(() => {
    if (!active || !follows || scope.disabled || busy || paused) return;
    const timer = window.setInterval(follow, 350);
    return () => window.clearInterval(timer);
  }, [active, follows, scope.disabled, busy, paused]);

  async function addFiles(list: FileList | File[]) {
    if (!canStageFiles) return;
    const added = Array.from(list);
    if (!added.length) return;
    setFeedback('');
    let runningCount = files.length;
    let runningTotal = files.reduce((sum, item) => sum + item.size, 0);
    const accepted: PendingAttachment[] = [];
    const read = { about: about?.canonical };
    reads.current.add(read);
    for (const file of added) {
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
          ...read,
        });
        runningCount++;
        runningTotal += file.size;
      } catch {
        setFeedback(`Impossible de lire « ${file.name} ».`);
      }
    }
    if (reads.current.delete(read) && accepted.length && alive.current) {
      const now = latest.current;
      setAttachments((prev) => housed([...prev, ...accepted], now));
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
    if (!canStageFiles || !e.dataTransfer?.files?.length) return;
    // The file is for the Chief: its field comes alive first, as with a click.
    wake?.();
    void addFiles(e.dataTransfer.files);
  }

  // The whole column takes a file. This root has no box: the blank under a short conversation belongs to the section.
  const drags = { dragenter: onDragEnter, dragover: onDragOver, dragleave: onDragLeave, drop: onDrop };
  const onDrag = useEffectEvent((e: DragEvent) => drags[e.type as keyof typeof drags](e));
  useEffect(() => {
    const column = foot.current!.closest('section')!;
    const names = Object.keys(drags) as (keyof typeof drags)[];
    for (const name of names) column.addEventListener(name, onDrag);
    return () => {
      for (const name of names) column.removeEventListener(name, onDrag);
    };
  }, []);

  function onPaste(e: ClipboardEvent<HTMLTextAreaElement>) {
    const pasted = Array.from(e.clipboardData?.files ?? []);
    if (pasted.length > 0) {
      e.preventDefault();
      if (!canStageFiles) return;
      void addFiles(pasted);
    }
  }

  async function send() {
    /** What is typed ahead waits, a command too. */
    if (busy || uncertain) return;
    if (clearKey && !about && draft.trim() === '/clear' && files.length === 0) {
      larger.sent();
      clearView();
      leaveField();
      return;
    }
    const identity = resolvedCapability.effectiveIdentity;
    if (
      !page ||
      disabled ||
      !sendable ||
      !messageAvailable ||
      !identity ||
      before.length ||
      page.loadedBefore !== undefined ||
      (isPending && !queueing)
    )
      return;
    // The send button is about to be disabled: keep the focus in the form.
    if (document.activeElement instanceof HTMLButtonElement) composerInput.current?.focus({ preventScroll: true });
    place.sends();
    setFeedback('');
    setMissingPending(undefined);
    const op = operationId();
    const pendingFiles = files;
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
        attachmentLines = saved.map(attachmentLine).join('\n');
      } catch (reason) {
        if (alive.current) {
          setBusy(false);
          setFeedback(
            unsent(reason) ??
              (reason === 'refused'
                ? `Les pièces jointes sont disponibles uniquement ${host ? 'pour ' + host : 'en local (« Ce poste »)'}.`
                : reason === 'tooLarge'
                  ? 'Pièce jointe trop volumineuse (15 Mo max par fichier).'
                  : 'Impossible d’enregistrer les pièces jointes.'),
          );
        }
        return;
      }
    }
    const body = letter(about, words.trim() ? words : attachmentOnly, attachmentLines);
    if (body === null) {
      setBusy(false);
      setFeedback('Message trop long, 8 Ko au plus.');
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
    if (!about && !pendingFiles.length) wordsSent.current.set(op, draft);
    const pendingRecord: StoredPendingMessage = {
      ...message,
      profileIdentity: identity,
      draft,
      ...(about ? { reference: about.canonical } : {}),
    };
    if (queueing && outbox) {
      if (!alive.current) return;
      setBusy(false);
      if (!outbox.add({ ...message, profileIdentity: identity, useDefault: profileSelection.kind === 'default' }, last)) {
        setFeedback('File locale indisponible. Brouillon conservé.');
        return;
      }
      pendingAttachmentIds.current = { operation: op, ids: pendingFiles.map((item) => item.id) };
      sent.current.add(op);
      place.leaves();
      larger.sent();
      arrived(pendingRecord);
      onSent?.();
      composerInput.current?.focus({ preventScroll: true });
      return;
    }
    const pendingJson = JSON.stringify(pendingRecord);
    const key = prefix + page.id;
    try {
      localStore.setItem(key + ':pending', pendingJson);
    } catch {
      setBusy(false);
      setStorageIssue(true);
      return;
    }
    if (about) write(sending(latest.current, pendingRecord, newest(pendingRecord).writing));
    const ids = pendingFiles.map((item) => item.id);
    pendingAttachmentIds.current = { operation: op, ids };
    sent.current.add(op);
    place.leaves();
    larger.sent();
    leave({ ...pendingRecord, files: ids, sent: Date.now() });
    sequence.current++;
    setBusy(true);
    try {
      const { turn } = await until(exchange(scope, 'message', message), {
        told: tell,
        receipt: async () => {
          const { turn } = await exchange(scope, 'operation', { epoch, operation: op });
          return turn ? { turn } : undefined;
        },
      });
      if (!verifyTurnReceipt(pendingRecord, turn, page.id, epoch).ok) throw 'mismatch';
      if (!alive.current) return;
      if (localStorage.getItem(key + ':pending') === pendingJson) localStore.removeItem(key + ':pending');
      /** Another window can have read this receipt first. What this one sent leaves its field all the same. */
      arrived(pendingRecord);
      onSent?.();
      reload((n) => n + 1);
    } catch (reason) {
      const kept = unsent(reason);
      if (kept || reason === 'rejected' || reason === 'refused') {
        if (alive.current) leave(undefined);
        if (localStorage.getItem(key + ':pending') === pendingJson)
          localStore.removeItem(key + ':pending');
        pendingAttachmentIds.current = undefined;
        if (alive.current && reason !== 'refused')
          setFeedback(kept ?? 'Envoi refusé. Vérifie la dernière réponse avant de réessayer.');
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
      const rejection = input.kind === 'stop'
        ? 'Arrêt du suivi refusé. Relis le suivi avant de réessayer.'
        : 'Suivi refusé. Vérifie la mission et l’échéance.';
      const refused = unsent(reason) ?? (reason === 'rejected' ? rejection : undefined);
      setFeedback(refused ?? 'Modification à vérifier. Relis le suivi avant de réessayer.');
      return !refused;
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
  const wide = useMedia(columns) || pinned;
  if (alone && before.length) setBefore([]);
  const failed = error && (
    <StatusLabel key="error" as="p" tone="warning" role="alert" className="m-0">
      {error}{' '}
      <Button
        variant="outline"
        during="Lecture…"
        onClick={() => {
          reload((v) => v + 1);
          return asked.wait();
        }}
      >
        Recharger
      </Button>
    </StatusLabel>
  );
  const unkept = (storageIssue || next.refused()) && (
    <StatusLabel key="storage" as="p" tone="warning" role="alert" className="m-0">
      Stockage local indisponible. Le brouillon ne sera pas conservé.
    </StatusLabel>
  );
  const subjects = useContext(ThreadLinks);
  /** An active silence stays in reach even once nothing is followed. */
  const tracked =
    !!page &&
    (!chiefHome || !!alertsVisit || page.quiet || page.watches.length > 0 || (page.reviews?.length ?? 0) > 0);
  /**
   * On one page the opening comes after what was said when it was raised, and before what was said since. The answer
   * that raised it is under it on purpose, though it is older: the next request takes the very place of the one that
   * was answered, where the owner looks, and what became of their answer is right under it (docs/desktop.md).
   */
  const [above, setAbove] = useState<{ raised?: Props['raised']; seq: number; at: number }>({
    seq: Infinity,
    at: Infinity,
  });
  if (above.raised !== raised) {
    if (before.length) setBefore([]);
    else if (page && !paging)
      setAbove({ raised, seq: last?.seq ?? 0, at: end });
  }
  /**
   * An answer of this window has its rank: `raised` never counts the one that raised it, until the next visit. Its time is all that
   * is known of one given in a terminal.
   */
  const isNew = (item: (typeof told)[number]) => {
    /** An older page is above the opening, even when all of it was said since. */
    if (page?.loadedBefore) return false;
    if ('turn' in item) return item.turn.seq > above.seq;
    const rank = given.findIndex(({ id }) => id === item.answer.id);
    return rank < 0 ? moment(item.answer) > above.at : rank >= raised.answers;
  };
  const message = (item: Said, fresh: boolean) => {
    const appear = fresh ? 'appear' : undefined;
    if ('turn' in item)
      return (
        <article
          key={item.turn.operation}
          data-part="message"
          data-turn-seq={item.turn.seq}
          className={appear}
        >
          <Exchange turn={item.turn} at={poll.at} />
        </article>
      );
    if ('answer' in item)
      return (
        <article key={item.answer.id} data-part="answered" className={appear}>
          {item.answer.id === oldest && (
            <p className="mb-4 text-sm text-muted-foreground">
              Cette page montre {mostAnswers} réponses au plus, les plus récentes.
            </p>
          )}
          <Answered
            told={item.answer}
            links={subjects}
            board={scope.board}
            now={poll.at}
          />
        </article>
      );
    const [{ nth, opening }] = item.told;
    const words = <MovedMessage messages={item.told} now={poll.at} reach={reach} />;
    /** The words of an opening come with it: they are no news, for the view nor for a screen reader. */
    return opening ? (
      <div key={'told' + nth} ref={() => spoken?.drew(nth)} data-part="return" aria-live="off" className={appear}>
        {words}
      </div>
    ) : (
      <article key={'told' + nth} data-part="news" className={appear}>
        {words}
      </article>
    );
  };
  /** Before the opening, or since. */
  const lived = (fresh: boolean) =>
    among(
      told.filter((item) => isNew(item) === fresh),
      heard(fresh ? 'since' : 'before'),
      came,
    ).map((item) => message(item, fresh));
  /** Once, after the private read mounts the editor, and after Fleet has its place back. */
  useEffect(() => {
    if (!revealComposer || !active) return;
    if (before.length) {
      setBefore([]);
      return;
    }
    const input = composerInput.current;
    if (!input) return;
    input.closest('[data-part=composer]')?.scrollIntoView({ block: 'nearest' });
    input.focus({ preventScroll: true });
    input.setSelectionRange(input.value.length, input.value.length);
    onRevealed?.();
  }, [revealComposer, active, before, paging, page, onRevealed]);
  const ticket = take && !uncertain && !busy ? linearTicket(draft) : undefined;
  const [asking, ask] = useState(false);
  const [starting, start] = useFollowed();
  const startsLate = useLate(starting);
  const subjectId = useId();
  const refresh = clearKey && scope.board.desktop.chiefFresh;
  const locked = disabled || uncertain || isPending;
  const completion = useCompletion({
    scope,
    field: composerInput,
    text: draft,
    write: (text) => {
      if (!text) larger.sent();
      type(text);
    },
    harness: activeProfile?.provider,
    commands: about || files.length ? [] : [
      ...(clearKey ? [{ name: 'clear', says: 'Effacer l’affichage', run: clearView }] : []),
      ...(refresh && !locked ? [{ name: 'new', says: 'Nouvelle conversation, sans le contexte des messages précédents', run: () => ask(true) }] : []),
      ...(stoppable ? [{ name: 'stop', says: 'Arrêter la réponse', run: () => void halt() }] : []),
    ],
    disabled: busy || uncertain,
  });
  const larger = useLarger(composerInput, wake ? '' : written, () => {
    const last = about ? undefined : told.flatMap((item) => ('turn' in item && item.turn.reply ? item.turn : [])).at(-1);
    return last && { who: 'Le Chief', when: dateLabel(last.finished ?? last.sent, poll.at), body: last.reply! };
  }, !!wake);
  const words = toSend(writing);
  /** A file gets its path once it is saved. Until then it counts for its name and 200 characters. */
  const room = files.map((file) => attachmentLine({ ...file, path: 'x'.repeat(200) + file.name })).join('\n');
  const limit = surplus(topics.at(-1), written, room);
  const sendable = (!!words.trim() || files.length > 0) && !limit.past;
  const off = disabled || uncertain || (isPending && !queueing) || !messageAvailable || !sendable;
  const halted =
    stopped ||
    (page && !messageAvailable && (
      <Stopped
        cause={unavailableReasonCopy(resolvedCapability.reason, resolvedCapability.staleProfileId)}
        kept={hasDraft}
      />
    ));
  const queued = !!outbox?.items.length && <QueuedMessages queue={outbox} last={last} held={!!halted} />;
  const call = useCall('talk', !unseen.request);
  return (
    <div className="contents">
      <div data-part="transcript" ref={transcript} aria-live="polite">
        {[
          wide && <Fragment key="opening">{opening}</Fragment>,
          page && (subject || page.parent || tracked) && (
            <div key="tools" aria-live="off">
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
              {tracked && (
                <Tracking
                  board={scope.board}
                  alertsVisit={alertsVisit}
                  problem={feedback}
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
                    <Button
                      key={item.id}
                      variant="ghost"
                      size="row"
                      title={wholeName(item.label, scope.board)}
                      onClick={() => history(item.id, item.label)}
                    >
                      {missionName(item.label)}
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
                      clearCorrections(scope);
                      write({ own: '', proposals: [] });
                      next.set(null);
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
            </div>
          ),
          page?.more && !reachesMark && (
            <div key="previous">
              <Button
                variant="link"
                className="px-0"
                aria-disabled={paging}
                onClick={() => {
                  if (!paging) setBefore((v) => [...v, page.turns[0]]);
                }}
              >
                Messages précédents
              </Button>
            </div>
          ),
          hiddenTurns && !before.length && (
            <p key="cleared" data-part="chat-clear" className="m-0">
              Historique masqué sur ce poste.{' '}
              <Button variant="link" className="p-0" onClick={() => hideThrough(0, 0, [])}>
                Afficher l’historique
              </Button>
            </p>
          ),
          ...lived(false),
          before.length > 0 && (
            <div key="next">
              <Button variant="outline" onClick={() => setBefore((v) => v.slice(0, -1))}>
                Messages suivants
              </Button>
            </div>
          ),
          !wide && <div key="room" aria-hidden data-part="room" />,
          !wide && <Fragment key="opening">{opening}</Fragment>,
          /** With columns the page opens on the end of the conversation: the recap is there, under the last message, in view. */
          since && !before.length && (
            <div key="since" aria-live="off">
              {since}
            </div>
          ),
          ...lived(true),
          leaving && !before.length && !page?.turns.some(({ operation }) => operation === leaving.operation) && (
            <article key={leaving.operation} data-part="message" className="appear">
              <Exchange turn={{ ...leaving, state: 'pending', finished: null, reply: null }} at={poll.at} leaves={uncertain ? 'À vérifier' : <Leaving wait={wait} />} />
            </article>
          ),
          failed,
          !wide && unkept,
          !page && !error && (
            <p key="reading" aria-live="off" className="m-0">
              {disabled ? 'Dialogue indisponible pour le moment.' : 'Lecture de la conversation…'}
            </p>
          ),
        ]}
      </div>
      <div ref={foot} data-part="composer" className="foot">
        {unseen.latest && !before.length && (
          <button
            type="button"
            data-part="follow-latest"
            aria-label="Dernier message"
            title="Revenir au dernier message"
            className="absolute -top-10 right-[max(0.25rem,calc(var(--inset)-2.75rem))] flex size-8 cursor-pointer items-center justify-center rounded-md bg-popover text-foreground shadow-overlay hover:bg-surface-strong"
            onClick={() => {
              place.follow();
              onToField(atRest.current ?? composerInput.current);
            }}
          >
            <ArrowDown aria-hidden className="size-4" />
          </button>
        )}
        {call}
        <FootLine>
          {halted || (!queued && atWork)}
          {queued}
        </FootLine>
        {(alone || wide) && (
          <div className="mb-2 grid gap-2 empty:hidden">
            {alone && (!page || paging) && failed}
            {unkept}
          </div>
        )}
        <Feedback>{feedback}</Feedback>
        {page && uncertain && (
          <StatusLabel as="p" tone="warning" role="alert" className="mt-0 mb-2">
            Envoi à vérifier. Aucun renvoi automatique.{' '}
            <Button
              variant="outline"
              during="Vérification…"
              onClick={async ({ currentTarget }) => {
                setHoldRecovery(false);
                setFeedback('');
                settle();
                reload((v) => v + 1);
                await asked.wait();
                /** Settled, it leaves with the focus. A Mac gives none to a button that is clicked. */
                const settled = localStorage.getItem(prefix + page.id + ':pending') === null;
                if (settled && [currentTarget, document.body].includes(document.activeElement as HTMLElement)) toMessage();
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
                toMessage();
                setMissingPending(undefined);
                setHoldRecovery(false);
                leave(undefined);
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
        {ticket && (
          <p data-part="import" className="mt-0 mb-2 flex flex-wrap items-center gap-x-3 gap-y-1">
            <span>Ticket Linear reconnu. L’importer laisse ton message en brouillon.</span>
            <Button variant="outline" disabled={disabled} onClick={() => take?.(ticket)}>
              Importer {ticket}
            </Button>
          </p>
        )}
        {page && !before.length && !paging && (
          <form
            data-dragging={dragging ? 'true' : undefined}
            className={cn(
              'composer-box relative',
              wake && 'isolate bg-transparent hover:border-muted-foreground has-[>button:focus-visible]:[--muted-foreground:var(--foreground)]',
              dragging && 'border-dashed border-foreground/50 bg-secondary/80',
            )}
            {...larger.box}
            onSubmit={(e) => {
              e.preventDefault();
              void send();
            }}
          >
            {larger.top}
            {dragging && (
              <div
                data-part="drop-overlay"
                className="pointer-events-none flex items-center justify-center gap-2 border-b border-dashed border-border px-4 pt-2.75 pb-2 text-xs font-medium text-foreground"
              >
                <Upload aria-hidden className="size-3.5" />
                <span>Déposer des images ou fichiers pour les joindre</span>
              </div>
            )}
            {wake && (
              <button
                ref={atRest}
                type="button"
                aria-label={'Message à Fleet' + (written && ' : ' + written)}
                className="absolute inset-0 -z-1 cursor-text rounded-md"
                onClick={wake}
              />
            )}
            <About
              id={subjectId}
              proposals={topics}
              inert={!!wake}
              disabled={busy || uncertain}
              putAway={() => {
                leaveField();
                composerInput.current?.focus({ preventScroll: true });
              }}
            />
            {files.length > 0 && (
              <div inert={!!wake} className="flex flex-wrap items-center gap-2 px-2.75 pt-2.75">
                {files.map((item) =>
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
                        onClick={() => takeOut(item.id)}
                        className="group/remove absolute top-1 right-1 flex outline-none pointer-coarse:top-0 pointer-coarse:right-0 pointer-coarse:size-11 pointer-coarse:items-start pointer-coarse:justify-end pointer-coarse:p-1"
                      >
                        <X
                          aria-hidden
                          className="size-4 rounded-xs bg-background/90 p-0.75 text-foreground -outline-offset-2 outline-ring group-hover/remove:bg-surface-strong group-focus-visible/remove:outline-2 pointer-coarse:size-5 pointer-coarse:p-1.25"
                        />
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
                        onClick={() => takeOut(item.id)}
                        className="inline-flex size-4 shrink-0 items-center justify-center rounded-xs text-muted-foreground hover:bg-accent hover:text-foreground pointer-coarse:-my-1 pointer-coarse:-mr-2.5 pointer-coarse:size-11"
                      >
                        <X aria-hidden className="size-3" />
                      </button>
                    </div>
                  ),
                )}
              </div>
            )}
            {completion.list}
            <Field
              inert={!!wake}
              ref={composerInput}
              limit={limit}
              aria-label="Message à Fleet"
              aria-describedby={about ? subjectId : undefined}
              aria-keyshortcuts="Enter Control+Enter Meta+Enter"
              placeholder={
                startsLate
                  ? 'Nouvelle conversation…'
                  : queueing && messageAvailable
                  ? 'Ajouter une consigne après la réponse…'
                  : about
                  ? about.note ? 'Demander une suite au Chief…' : 'Poser une question sur cet élément…'
                  : subject
                    ? 'Parler de cette mission…'
                    : messageAvailable ? 'Écrire au Chief…' : 'Préparer un brouillon…'
              }
              rows={1}
              readOnly={(busy || uncertain) && !leaves}
              value={written}
              onChange={(e) => type(e.target.value)}
              onPaste={onPaste}
              {...completion.field}
              onKeyDown={(e) => {
                if (completion.key(e)) return;
                if (submitsMessage(e.nativeEvent)) {
                  e.preventDefault();
                  // Held on the title of its column, the key leads here and goes on.
                  if (!e.repeat) void send();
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
            <div inert={!!wake}>
              <ToolMenu
                side="top"
                align="start"
                trigger={
                  <Button
                    variant="ghost"
                    size="icon"
                    className="phone:size-11"
                    aria-label="Joindre un fichier, nouvelle conversation"
                    waiting={starting && 'Nouvelle conversation…'}
                  >
                    <Plus aria-hidden className="size-4" />
                  </Button>
                }
              >
                <ToolLine
                  tool={{
                    label: 'Joindre un fichier',
                    open: () => fileInput.current?.click(),
                    disabled: !canStageFiles,
                    now: true,
                  }}
                />
                {openChiefPage && !subject && (
                  <ToolLine tool={{ label: 'Ce qu’il fait pour toi', open: openChiefPage, current: onChiefPage }} />
                )}
                {clearKey && (
                  <>
                    <MenuRule />
                    <ToolLine
                      tool={{
                        label: 'Effacer l’affichage',
                        open: clearView,
                        disabled: !shown.length && !told.some((item) => 'answer' in item || item.turn.state !== 'pending'),
                        now: true,
                      }}
                    />
                  </>
                )}
                {refresh && (
                  <ToolLine tool={{ label: 'Nouvelle conversation…', open: () => ask(true), disabled: locked }} />
                )}
              </ToolMenu>
              {(profiles.length > 0 || !!resolvedCapability.staleProfileId) && (
                <ProfilePicker
                  field={composerInput}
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
              {messageAvailable && !chiefHome && (
                <small className="truncate text-xs text-muted-foreground">
                  {subject ? shortName(subject.label, scope.board) : 'Conversation générale'}
                </small>
              )}
              {larger.act}
              <MessageKeys text={written} stays={completion.takes || (off && (!!written.trim() || files.length > 0))}>
                {stoppable && (
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label="Arrêter la réponse"
                    aria-keyshortcuts="Control+. Meta+."
                    title="Arrêter la réponse (Ctrl/⌘ .)"
                    className="phone:size-11"
                    waiting={halting && 'Arrêt…'}
                    onClick={halt}
                  >
                    <Square aria-hidden className="size-3 fill-current" />
                  </Button>
                )}
              </MessageKeys>
              <Button
                type="submit"
                variant={sendable && !wake ? 'default' : 'outline'}
                size="icon"
                className={underThumb}
                aria-label={queueing ? 'Mettre en file' : 'Envoyer'}
                title={queueing ? 'Mettre en file après la réponse (Entrée)' : 'Envoyer (Entrée · Maj+Entrée pour une ligne)'}
                disabled={off}
              >
                {queueing ? <ListPlus aria-hidden className="size-4" /> : <ArrowUp aria-hidden className="size-4" />}
              </Button>
            </div>
          </form>
        )}
      </div>
      {refresh && (
        <AlertDialog
          open={asking}
          toggled={ask}
          title="Nouvelle conversation ?"
          action="Nouvelle conversation"
          variant="default"
          disabled={locked}
          confirm={() => start(startFresh())}
        >
          <p>
            Le Chief of Staff repart sans le contexte des messages précédents, comme <code>fleet fresh</code>.
          </p>
          <p className="mt-2">L’historique reste consultable avec « Afficher l’historique ».</p>
        </AlertDialog>
      )}
    </div>
  );
}
