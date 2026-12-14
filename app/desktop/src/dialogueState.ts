import type { Message, Page, ProfileOption } from './dialogue';
import type { Desktop } from './desktop';

export type MessageUnavailableReason =
  | 'noDefaultProfile'
  | 'unknownProfile'
  | 'isolationUnverified'
  | 'unknown';

export type MessageCapability = {
  version: number;
  available: boolean;
  reason?: string | null;
};

export type CapabilityBlockReason =
  | MessageUnavailableReason
  | 'staleProfile'
  | 'missingCapability'
  | 'unsupportedVersion'
  | 'inconsistentCapability';

export type EvaluatedCapability =
  | { available: true }
  | { available: false; reason: CapabilityBlockReason };

type ResolvedConversationCapability = {
  available: boolean;
  reason?: CapabilityBlockReason;
  activeProfile?: ProfileOption;
  staleProfileId?: string;
  profileStates: Map<string, EvaluatedCapability>;
};

export type StoredPendingMessage = Message & {
  /** Exact textarea draft captured at send time (never contains attachment file bytes). */
  draft?: string;
  /** Canonical reference attached at send time, if any. */
  reference?: string;
};

const KNOWN_REASONS = new Set<MessageUnavailableReason>([
  'noDefaultProfile',
  'unknownProfile',
  'isolationUnverified',
  'unknown',
]);

export function evaluateCapability(
  cap: MessageCapability | null | undefined,
  legacyAvailable?: boolean,
): EvaluatedCapability {
  if (cap == null) {
    return { available: false, reason: 'missingCapability' };
  }
  if (typeof cap !== 'object' || cap.version !== 1 || typeof cap.available !== 'boolean') {
    return { available: false, reason: 'unsupportedVersion' };
  }
  if (cap.available) {
    if (cap.reason != null) {
      return { available: false, reason: 'inconsistentCapability' };
    }
    if (legacyAvailable === false) {
      return { available: false, reason: 'inconsistentCapability' };
    }
    return { available: true };
  }
  const reason =
    typeof cap.reason === 'string' && KNOWN_REASONS.has(cap.reason as MessageUnavailableReason)
      ? (cap.reason as MessageUnavailableReason)
      : 'unknown';
  return { available: false, reason };
}

type MessageDesktop = Pick<Desktop, 'messageCapability' | 'chiefActions'>;

export function isDesktopMessageAvailable(desktop: MessageDesktop): boolean {
  return evaluateCapability(desktop.messageCapability, desktop.chiefActions).available;
}

// Snapshot and conversation describe the same default. Only a consistent
// protocol may offer an explicit alternative to a missing or disabled default.
function defaultCapability(desktop: MessageDesktop, page: Page): EvaluatedCapability {
  const snapshot = evaluateCapability(desktop.messageCapability, desktop.chiefActions);
  const current = evaluateCapability(page.messageCapability, page.available);
  for (const result of [snapshot, current]) {
    if (!result.available && result.reason !== 'noDefaultProfile' && result.reason !== 'isolationUnverified') {
      return result;
    }
  }
  if (
    snapshot.available !== current.available ||
    desktop.chiefActions !== snapshot.available ||
    page.available !== current.available ||
    (!snapshot.available && !current.available && snapshot.reason !== current.reason)
  ) {
    return { available: false, reason: 'inconsistentCapability' };
  }
  return current;
}

export function resolveConversationCapability({
  desktop, page, selectedProfileId,
}: {
  desktop: MessageDesktop;
  page: Page;
  selectedProfileId?: string;
}): ResolvedConversationCapability {
  const profiles = page.profiles ?? [];
  const fallback = defaultCapability(desktop, page);
  const profileStates = new Map<string, EvaluatedCapability>();
  for (const profile of profiles) {
    const canChoose = fallback.available ||
      (!profile.default && (fallback.reason === 'noDefaultProfile' || fallback.reason === 'isolationUnverified'));
    profileStates.set(profile.id, canChoose ? evaluateCapability(profile.messageCapability) : fallback);
  }
  const activeProfile = selectedProfileId === undefined
    ? profiles.find((profile) => profile.default)
    : profiles.find((profile) => profile.id === selectedProfileId);
  if (!activeProfile && selectedProfileId !== undefined) {
    return { available: false, reason: 'staleProfile', staleProfileId: selectedProfileId, profileStates };
  }
  const state = activeProfile ? profileStates.get(activeProfile.id)! : fallback;
  return { ...state, activeProfile, profileStates };
}

function compactId(id: string): string {
  return id.length > 32 ? id.slice(0, 31) + '…' : id;
}

export function unavailableReasonCopy(reason?: CapabilityBlockReason, staleProfileId?: string): string {
  switch (reason) {
    case 'isolationUnverified':
      return 'Envoi désactivé. Fleet n’a pas pu vérifier l’isolation de ce profil.';
    case 'noDefaultProfile':
      return 'Aucun profil par défaut. Choisis un profil pour écrire au Chief.';
    case 'unknownProfile':
      return 'Fleet ne reconnaît plus ce profil.';
    case 'staleProfile':
      return staleProfileId
        ? `Le profil mémorisé « ${compactId(staleProfileId)} » n’est plus configuré.`
        : 'Le profil mémorisé n’est plus configuré.';
    case 'missingCapability':
      return 'Cette version de Fleet ne permet pas de vérifier les autorisations d’envoi.';
    case 'unsupportedVersion':
      return 'Les versions de Fleet sont incompatibles pour l’envoi.';
    case 'inconsistentCapability':
      return 'Les autorisations d’envoi ont changé. Actualise la conversation.';
    default:
      return 'Envoi indisponible pour ce profil.';
  }
}

export function profileUnavailableCopy(reason: CapabilityBlockReason): string {
  switch (reason) {
    case 'isolationUnverified':
      return 'Indisponible · isolation non vérifiée';
    case 'noDefaultProfile':
      return 'Indisponible · aucun profil par défaut';
    case 'unknownProfile':
      return 'Indisponible · profil inconnu';
    case 'missingCapability':
      return 'Autorisation d’envoi inconnue';
    case 'unsupportedVersion':
      return 'Indisponible · version non prise en charge';
    case 'inconsistentCapability':
      return 'Autorisations à actualiser';
    default:
      return 'Indisponible';
  }
}

const ATTACHMENT_LINE = /^\[Pièce jointe : (.+?) \(([^,]+), ([^)]+)\) -> (.+)\]$/;

/**
 * Extract the exact user text and optional canonical reference from a serialized message body,
 * stripping only the synthetic leading `Réf : <canonical>\n\n` header and trailing attachment lines.
 */
export function extractOriginalDraftFromBody(body: string): { text: string; reference?: string } {
  let rest = body;
  let reference: string | undefined;
  if (rest.startsWith('Réf : ')) {
    const sep = rest.indexOf('\n\n');
    if (sep >= 0) {
      const candidate = rest.slice(6, sep);
      if (!candidate.includes('\n')) {
        reference = candidate.trim();
        rest = rest.slice(sep + 2);
      }
    }
  }
  const lines = rest.split('\n');
  let end = lines.length;
  while (end > 0 && ATTACHMENT_LINE.test(lines[end - 1].trim())) {
    end--;
  }
  if (end < lines.length) {
    if (end > 0 && lines[end - 1] === '') {
      end--;
    }
    rest = lines.slice(0, end).join('\n');
  }
  return { text: rest, reference };
}

/**
 * Decide whether a recovered operation receipt matches the current saved draft.
 * Uses exact matching only (never substring matching) so a newer draft such as "dossier"
 * is never cleared by a recovered receipt for "Classe le dossier".
 */
export function matchRecoveredDraft(
  pending: StoredPendingMessage,
  savedDraft: string | null,
): { clearDraft: boolean; clearReference: boolean; reference?: string } {
  if (typeof pending.draft === 'string') {
    const clearDraft = savedDraft !== null && savedDraft === pending.draft;
    const reference = pending.reference;
    const clearReference = !!reference && (savedDraft === null || savedDraft === '' || clearDraft);
    return { clearDraft, clearReference, reference };
  }
  const extracted = extractOriginalDraftFromBody(pending.message);
  const clearDraft =
    savedDraft !== null && (savedDraft === pending.message || savedDraft === extracted.text);
  const reference = extracted.reference;
  const clearReference = !!reference && (savedDraft === null || savedDraft === '' || clearDraft);
  return { clearDraft, clearReference, reference };
}
