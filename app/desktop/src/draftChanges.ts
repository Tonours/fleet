import type { Desktop, Member } from './desktop.ts';
import type { OrderRow } from './factory.ts';
import { byFolder, figure, folderRow, showBidi, type ChangedFile } from './pull.ts';

/** One file entry returned by `desktop-agent-change`. */
export interface DraftChangeFile {
  path: string;
  previousPath: string | null;
  status: string;
  additions: number | null;
  deletions: number | null;
  partial: boolean;
  patch: string | null;
  binary: boolean;
  tooLarge: boolean;
  secret: boolean;
}

/** Successful `desktop-agent-change` page. */
export interface DraftChangeOk {
  version: 1;
  state: 'ok';
  at: string;
  base: string;
  head: string;
  uncommitted: boolean;
  page: number;
  total: number;
  more: boolean;
  partial: boolean;
  files: DraftChangeFile[];
}

/** Non-ok typed state from `desktop-agent-change`. */
export interface DraftChangeNonOk {
  version: 1;
  state: 'refused' | 'gone' | 'unavailable';
}

export type DraftChangeReply = DraftChangeOk | DraftChangeNonOk;

export type AgentChangeAPI = {
  'agent-change': [{ epoch: string; thread: string; page?: number }, DraftChangeReply];
};

/** How prominently the draft offer appears in its host page. */
export type DraftMode = 'none' | 'primary' | 'secondary';

/** Exact draft target for one thread: its thread id and how prominently to offer it. */
export interface DraftOffer {
  thread: string;
  mode: Exclude<DraftMode, 'none'>;
}

/** Maximum files reported by `desktop-agent-change` (150 pages of 20). */
export const MAX_DRAFT_FILES = 3000;

const isOid = (value: unknown): value is string =>
  typeof value === 'string' && (value.length === 40 || value.length === 64) && /^[0-9a-f]+$/i.test(value);

const isNonNegInt = (value: unknown): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;

/**
 * Whether an order sheet offers « Voir le brouillon » and in which mode.
 * Requires `desktop.agentChange` and a started agent thread on the connected machine.
 */
export function orderDraftOffer(
  desktop: Pick<Desktop, 'agentChange'>,
  order: Pick<OrderRow, 'closedAt' | 'phase' | 'who' | 'thread' | 'threadId' | 'pr' | 'tally'> &
    Partial<Pick<OrderRow, 'action' | 'stale'>>,
  member?: Pick<Member, 'id'>,
): DraftOffer | null {
  if (!desktop.agentChange) return null;
  if (order.closedAt !== null) return null;
  const thread = order.threadId || member?.id;
  if (!thread) return null;
  if (order.phase === 'admitted' || order.thread === null || order.thread === 'starting') return null;
  const started = !!order.pr || order.tally.versions > 0;
  if (!started) return { thread, mode: 'primary' };
  const asking =
    order.thread === 'blocked' ||
    /^(?:answer its question|the Chief answers its question)/.test(order.action ?? '');
  if (order.who === 'agent' || order.phase === 'building' || asking || (!!order.stale && order.phase !== 'ready')) {
    return { thread, mode: 'secondary' };
  }
  return null;
}

/**
 * Whether a standalone agent page offers « Voir le brouillon ».
 * Requires `desktop.agentChange`, a worktree (`branch`), and a held thread (live or resolved with kept worktree).
 */
export function agentDraftOffer(
  desktop: Pick<Desktop, 'agentChange'>,
  member: Pick<Member, 'id' | 'state' | 'branch' | 'kept'> | undefined,
  hasPull: boolean,
): DraftOffer | null {
  if (!desktop.agentChange || !member) return null;
  if (!member.branch) return null;
  if (member.state === 'starting') return null;
  if (member.state === 'resolved' && !member.kept) return null;
  return { thread: member.id, mode: hasPull ? 'secondary' : 'primary' };
}

/** Whether the already-read board says this standalone agent no longer has a worktree. */
export function isAgentDraftGone(
  member: Pick<Member, 'state' | 'branch' | 'kept'> | undefined,
): boolean {
  if (!member) return true;
  return !member.branch || (member.state === 'resolved' && !member.kept);
}

/** Whether the already-read board/order says this order's draft worktree is gone or closed. */
export function isOrderDraftGone(
  order: Pick<OrderRow, 'closedAt' | 'thread' | 'threadId'>,
  member?: Pick<Member, 'state' | 'branch' | 'kept'>,
): boolean {
  if (order.closedAt !== null) return true;
  if (order.thread === null) return true;
  if (member && member.state === 'resolved' && !member.kept) return true;
  return false;
}

/** Binding key tying an open draft reading to one machine, journal epoch and thread. */
export const draftBinding = (target: string, epoch: string, thread: string) =>
  `${target}\0${epoch}\0${thread}`;

function parseFile(raw: unknown): DraftChangeFile | null {
  if (!raw || typeof raw !== 'object') return null;
  const f = raw as Record<string, unknown>;
  if (
    typeof f.path !== 'string' ||
    !f.path ||
    (f.previousPath !== null && typeof f.previousPath !== 'string') ||
    typeof f.status !== 'string' ||
    (f.additions !== null && !isNonNegInt(f.additions)) ||
    (f.deletions !== null && !isNonNegInt(f.deletions)) ||
    typeof f.partial !== 'boolean' ||
    (f.patch !== null && typeof f.patch !== 'string') ||
    typeof f.binary !== 'boolean' ||
    typeof f.tooLarge !== 'boolean' ||
    typeof f.secret !== 'boolean'
  ) {
    return null;
  }
  const secret = f.secret;
  if (secret && f.patch !== null) return null;
  return {
    path: f.path,
    previousPath: secret ? null : f.previousPath,
    status: f.status,
    additions: secret ? null : f.additions,
    deletions: secret ? null : f.deletions,
    partial: f.partial,
    patch: secret ? null : f.patch,
    binary: f.binary,
    tooLarge: f.tooLarge,
    secret,
  };
}

export type InterpretedDraftReply =
  | { kind: 'ok'; data: DraftChangeOk }
  | { kind: 'refused' }
  | { kind: 'gone' }
  | { kind: 'unavailable' }
  | { kind: 'error'; reason: 'invalid' };

/** Validates a `desktop-agent-change` reply against the requested page and enforces secret redaction invariants. */
export function interpretDraftChangeReply(reply: unknown, expectedPage: number): InterpretedDraftReply {
  if (!reply || typeof reply !== 'object') return { kind: 'error', reason: 'invalid' };
  const r = reply as Record<string, unknown>;
  if (r.version !== 1) return { kind: 'error', reason: 'invalid' };
  if (r.state === 'refused' || r.state === 'gone' || r.state === 'unavailable') {
    return { kind: r.state };
  }
  if (r.state !== 'ok') return { kind: 'error', reason: 'invalid' };
  if (
    typeof r.at !== 'string' ||
    !Number.isFinite(Date.parse(r.at)) ||
    !isOid(r.base) ||
    !isOid(r.head) ||
    typeof r.uncommitted !== 'boolean' ||
    r.page !== expectedPage ||
    !isNonNegInt(r.total) ||
    r.total > MAX_DRAFT_FILES ||
    typeof r.more !== 'boolean' ||
    typeof r.partial !== 'boolean' ||
    !Array.isArray(r.files) ||
    r.files.length > 20
  ) {
    return { kind: 'error', reason: 'invalid' };
  }
  const files: DraftChangeFile[] = [];
  for (const item of r.files) {
    const parsed = parseFile(item);
    if (!parsed) return { kind: 'error', reason: 'invalid' };
    files.push(parsed);
  }
  return {
    kind: 'ok',
    data: {
      version: 1,
      state: 'ok',
      at: r.at,
      base: r.base,
      head: r.head,
      uncommitted: r.uncommitted,
      page: expectedPage,
      total: r.total,
      more: r.more,
      partial: r.partial,
      files,
    },
  };
}

/**
 * Whether an incoming subsequent page is inconsistent with the already loaded pages
 * (base or head commit moved, total changed, overlapping path, empty continuing page, or short final page).
 */
export function hasDraftPageDrift(
  current: Pick<DraftChangeOk, 'base' | 'head' | 'total' | 'files'>,
  incoming: Pick<DraftChangeOk, 'base' | 'head' | 'total' | 'more' | 'files'>,
): boolean {
  if (incoming.base !== current.base || incoming.head !== current.head || incoming.total !== current.total) {
    return true;
  }
  if (incoming.more && incoming.files.length === 0) return true;
  const seen = new Set(current.files.map((file) => file.path));
  for (const file of incoming.files) {
    if (seen.has(file.path)) return true;
  }
  const combinedCount = current.files.length + incoming.files.length;
  if (!incoming.more && combinedCount < incoming.total && combinedCount < MAX_DRAFT_FILES) {
    return true;
  }
  return false;
}

/** Merges a freshly read page onto existing pages without duplicating paths. */
export function mergeDraftPage(
  previous: readonly DraftChangeFile[],
  incoming: readonly DraftChangeFile[],
): DraftChangeFile[] {
  const seen = new Set(previous.map((file) => file.path));
  const merged = [...previous];
  for (const file of incoming) {
    if (!seen.has(file.path)) {
      seen.add(file.path);
      merged.push(file);
    }
  }
  return merged;
}

/**
 * Preserves open files when folder grouping appears or disappears on refresh:
 * opens any newly introduced folder containing an open file and drops vanished folder keys.
 */
export function syncDraftOpenRows(
  previous: ReadonlyMap<string, boolean>,
  files: readonly DraftChangeFile[],
  total: number,
): Map<string, boolean> {
  const changed: ChangedFile[] = files.map((file) => ({
    path: file.path,
    previousPath: file.previousPath ?? undefined,
    status: file.status,
    patch: file.patch,
    partial: file.partial,
  }));
  const groups = byFolder(changed, total);
  const activeFolders = new Set<string>();
  const next = new Map(previous);
  for (const group of groups) {
    if (group.folder === undefined) continue;
    const key = folderRow(group);
    activeFolders.add(key);
    if (!previous.has(key) && group.files.some((file) => previous.get(file.path) === true)) {
      next.set(key, true);
    }
  }
  for (const key of previous.keys()) {
    if (key.endsWith('/') && !activeFolders.has(key)) next.delete(key);
  }
  return next;
}

/** Aggregate line additions and deletions for loaded draft files. */
export function draftLineTotals(
  files: readonly DraftChangeFile[],
  total: number,
  partial: boolean,
): { additions: number; deletions: number; hasCounts: boolean; complete: boolean } {
  let additions = 0;
  let deletions = 0;
  let hasCounts = false;
  let complete = !partial && files.length >= total;
  for (const file of files) {
    if (file.binary) continue;
    if (file.secret) {
      complete = false;
      continue;
    }
    if (file.additions !== null && file.deletions !== null) {
      additions += file.additions;
      deletions += file.deletions;
      hasCounts = true;
    } else {
      complete = false;
    }
  }
  return { additions, deletions, hasCounts, complete };
}

/** Short label for the file count in the draft header. */
export function draftCountLabel(total: number, partial: boolean): string {
  if (total === 0) return partial ? 'Liste partielle' : 'Aucun fichier modifié';
  const count = `${figure(total)} fichier${total > 1 ? 's' : ''}`;
  return partial ? `au moins ${count}` : count;
}

/** Quiet per-file status label in French (never « lu » or « à lire »). */
export function draftFileBadge(file: DraftChangeFile): string | null {
  if (file.secret) return 'secret';
  if (file.binary) return 'binaire';
  if (file.tooLarge) return 'trop long';
  if (file.status === 'untracked') return 'non suivi';
  if (file.status === 'added') return 'ajouté';
  if (file.status === 'removed') return 'supprimé';
  if (file.status === 'renamed') return 'renommé';
  if (file.status === 'copied') return 'copié';
  if (file.patch === null) return file.partial ? 'non comparé' : 'sans aperçu';
  if (file.patch === '') return 'fichier vide';
  return null;
}

/** Clear explanation displayed inside an expanded file when its lines cannot be shown whole. */
export function draftFileNotice(file: DraftChangeFile): string | null {
  if (file.secret) return 'Fichier sensible : seul son nom est affiché.';
  if (file.binary) return 'Fichier binaire : aucune ligne à afficher.';
  if (file.tooLarge) return 'Fichier trop long pour être affiché ici.';
  if (file.patch !== null && file.partial) {
    return 'Extrait tronqué : Fleet n’a lu que le début de ce fichier.';
  }
  if (file.patch === '') return 'Fichier vide, aucune ligne à afficher.';
  if (file.patch === null) {
    if (file.partial) {
      if (file.status === 'renamed') {
        return file.previousPath
          ? `Fichier renommé depuis ${showBidi(file.previousPath)} : il n’a pas pu être comparé.`
          : 'Ce fichier renommé n’a pas pu être comparé.';
      }
      if (file.status === 'copied') {
        return file.previousPath
          ? `Fichier copié depuis ${showBidi(file.previousPath)} : il n’a pas pu être comparé.`
          : 'Ce fichier copié n’a pas pu être comparé.';
      }
      return 'Ce fichier n’a pas pu être comparé.';
    }
    if (file.status === 'renamed') {
      return file.previousPath
        ? `Fichier renommé depuis ${showBidi(file.previousPath)}, sans ligne modifiée.`
        : 'Fichier renommé, sans ligne modifiée.';
    }
    if (file.status === 'copied') {
      return file.previousPath
        ? `Fichier copié depuis ${showBidi(file.previousPath)}, sans ligne modifiée.`
        : 'Fichier copié, sans ligne modifiée.';
    }
    return 'Aperçu non disponible pour ce fichier.';
  }
  return null;
}

/** Helpful French message for non-ok daemon states and transport failures. */
export function draftProblemMessage(
  kind: 'refused' | 'gone' | 'unavailable' | 'error',
  options: { offline?: boolean; error?: unknown; remote?: boolean } = {},
): string {
  switch (kind) {
    case 'refused':
      return 'Ce brouillon n’est pas accessible pour cet agent.';
    case 'gone':
      return 'Le dossier de travail de cet agent n’existe plus.';
    case 'unavailable':
      return options.remote
        ? 'Le brouillon est momentanément indisponible : la machine est injoignable ou son Fleet est trop ancien.'
        : 'Le brouillon est momentanément indisponible. L’agent démarre peut-être encore ou la machine n’a pas répondu à temps.';
    case 'error':
      if (options.offline || options.error === 'offline') {
        return 'Fleet ne répond plus : impossible de lire le brouillon.';
      }
      if (options.error === 'timeout') {
        return 'La lecture du brouillon a expiré.';
      }
      if (options.error === 'tooLarge') {
        return 'Ce brouillon est trop volumineux pour être lu ici.';
      }
      return 'La lecture du brouillon a échoué.';
  }
}
