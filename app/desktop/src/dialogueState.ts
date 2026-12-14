import type { Message, Page, ProfileOption, Turn } from './dialogue';
import type { Desktop } from './desktop';

export const MESSAGE_CAPABILITY_VERSION = 2;
export const INLINE_DEFAULT_PROFILE_ID = '@default';
const FINGERPRINT_RE = /^v1:[0-9a-f]{64}$/;

export type ProfileIdentity = {
  id: string;
  provider: string;
  model: string;
  fingerprint: string;
};

export type MessageUnavailableReason =
  | 'noDefaultProfile'
  | 'unknownProfile'
  | 'isolationUnverified'
  | 'unknown';

export type MessageCapability = {
  version: number;
  available: boolean;
  reason?: string | null;
  profileIdentity?: ProfileIdentity | null;
};

export type CapabilityBlockReason =
  | MessageUnavailableReason
  | 'staleProfile'
  | 'changedProfile'
  | 'changedDefault'
  | 'legacySelection'
  | 'missingCapability'
  | 'unsupportedVersion'
  | 'inconsistentCapability';

export type EvaluatedCapability =
  | { available: true; profileIdentity: ProfileIdentity }
  | { available: false; reason: CapabilityBlockReason; profileIdentity?: ProfileIdentity };

export type StoredProfileSelection =
  | { kind: 'default' }
  | { kind: 'bound'; id: string; fingerprint: string }
  | { kind: 'inspect'; id: string }
  | { kind: 'legacy'; id: string };

export type DraftDefaultAnchor = { id: string; fingerprint: string } | null;

export type ResolvedConversationCapability = {
  available: boolean;
  reason?: CapabilityBlockReason;
  activeProfile?: ProfileOption;
  effectiveIdentity?: ProfileIdentity;
  defaultIdentity?: ProfileIdentity;
  staleProfileId?: string;
  profileStates: Map<string, EvaluatedCapability>;
};

export type StoredPendingMessage = Message & {
  /** Full effective profile identity captured at send time (v2). */
  profileIdentity?: ProfileIdentity;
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

const PROTOCOL_ERRORS = new Set<CapabilityBlockReason>([
  'missingCapability',
  'unsupportedVersion',
  'inconsistentCapability',
]);

function isNonEmptyTrimmedString(value: unknown): value is string {
  return typeof value === 'string' && value.trim().length > 0 && value.trim() === value;
}

function isValidFingerprint(value: unknown): value is string {
  return typeof value === 'string' && FINGERPRINT_RE.test(value);
}

function isValidEffectiveProvider(value: unknown): value is string {
  if (!isNonEmptyTrimmedString(value)) return false;
  if (value === 'pi') return false;
  if (value.startsWith('pi/')) {
    return isNonEmptyTrimmedString(value.slice(3));
  }
  return true;
}

function isValidProfileIdentity(value: unknown): value is ProfileIdentity {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
  const candidate = value as Record<string, unknown>;
  return (
    isNonEmptyTrimmedString(candidate.id) &&
    isValidEffectiveProvider(candidate.provider) &&
    isNonEmptyTrimmedString(candidate.model) &&
    isValidFingerprint(candidate.fingerprint)
  );
}

function identitiesEqual(
  a: ProfileIdentity | null | undefined,
  b: ProfileIdentity | null | undefined,
): boolean {
  if (a == null && b == null) return true;
  if (a == null || b == null) return false;
  return (
    a.id === b.id &&
    a.provider === b.provider &&
    a.model === b.model &&
    a.fingerprint === b.fingerprint
  );
}

function providerMatchesOption(optionProvider: string, identityProvider: string, optionModel: string): boolean {
  if (optionProvider === 'pi') {
    if (!identityProvider.startsWith('pi/')) return false;
    const sub = identityProvider.slice(3);
    if (!isNonEmptyTrimmedString(sub)) return false;
    const slash = optionModel.indexOf('/');
    if (slash > 0) {
      return sub === optionModel.slice(0, slash);
    }
    return true;
  }
  return identityProvider === optionProvider;
}

export function evaluateCapability(
  cap: MessageCapability | null | undefined,
  legacyAvailable?: boolean,
): EvaluatedCapability {
  if (cap == null) {
    return { available: false, reason: 'missingCapability' };
  }
  if (
    typeof cap !== 'object' ||
    Array.isArray(cap) ||
    cap.version !== MESSAGE_CAPABILITY_VERSION ||
    typeof cap.available !== 'boolean'
  ) {
    return { available: false, reason: 'unsupportedVersion' };
  }
  let profileIdentity: ProfileIdentity | undefined;
  if (cap.profileIdentity != null) {
    if (!isValidProfileIdentity(cap.profileIdentity)) {
      return { available: false, reason: 'inconsistentCapability' };
    }
    profileIdentity = cap.profileIdentity;
  }
  if (cap.available) {
    if (cap.reason != null || legacyAvailable === false || !profileIdentity) {
      return { available: false, reason: 'inconsistentCapability' };
    }
    return { available: true, profileIdentity };
  }
  if (legacyAvailable === true) {
    return { available: false, reason: 'inconsistentCapability' };
  }
  const reason: MessageUnavailableReason =
    typeof cap.reason === 'string' && KNOWN_REASONS.has(cap.reason as MessageUnavailableReason)
      ? (cap.reason as MessageUnavailableReason)
      : 'unknown';
  if ((reason === 'noDefaultProfile' || reason === 'unknownProfile') && profileIdentity != null) {
    return { available: false, reason: 'inconsistentCapability' };
  }
  return profileIdentity ? { available: false, reason, profileIdentity } : { available: false, reason };
}

function evaluateProfileOption(option: ProfileOption): EvaluatedCapability {
  if (
    !option ||
    typeof option !== 'object' ||
    !isNonEmptyTrimmedString(option.id) ||
    !isNonEmptyTrimmedString(option.provider) ||
    typeof option.model !== 'string'
  ) {
    return { available: false, reason: 'inconsistentCapability' };
  }
  const evaluated = evaluateCapability(option.messageCapability);
  if (evaluated.profileIdentity) {
    const id = evaluated.profileIdentity;
    if (
      id.id !== option.id ||
      id.model !== option.model ||
      !providerMatchesOption(option.provider, id.provider, option.model)
    ) {
      return { available: false, reason: 'inconsistentCapability' };
    }
  }
  return evaluated;
}

type MessageDesktop = Pick<Desktop, 'messageCapability' | 'chiefActions'>;

export function isDesktopMessageAvailable(desktop: MessageDesktop): boolean {
  if (desktop.chiefActions !== true) return false;
  return evaluateCapability(desktop.messageCapability, desktop.chiefActions).available;
}

function capabilitiesMatch(a: EvaluatedCapability, b: EvaluatedCapability): boolean {
  if (a.available !== b.available) return false;
  if (!a.available && !b.available && a.reason !== b.reason) return false;
  return identitiesEqual(a.profileIdentity, b.profileIdentity);
}

// Snapshot and conversation describe the same default. Only a consistent
// v2 protocol and catalog may offer an explicit alternative to a missing or disabled default.
function defaultCapability(desktop: MessageDesktop, page: Pick<Page, 'available' | 'messageCapability'>): EvaluatedCapability {
  const snapshot = evaluateCapability(desktop.messageCapability, desktop.chiefActions);
  const current = evaluateCapability(page.messageCapability, page.available);
  for (const result of [snapshot, current]) {
    if (!result.available && PROTOCOL_ERRORS.has(result.reason)) {
      return result;
    }
  }
  if (
    typeof desktop.chiefActions !== 'boolean' ||
    typeof page.available !== 'boolean' ||
    desktop.chiefActions !== snapshot.available ||
    page.available !== current.available ||
    !capabilitiesMatch(snapshot, current)
  ) {
    return { available: false, reason: 'inconsistentCapability' };
  }
  return current;
}

export function parseStoredProfileSelection(raw: string | null | undefined): StoredProfileSelection {
  if (raw == null) return { kind: 'default' };
  const trimmed = raw.trim();
  if (!trimmed) return { kind: 'legacy', id: '' };
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as Record<string, unknown>;
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
        if (parsed.version === MESSAGE_CAPABILITY_VERSION && isNonEmptyTrimmedString(parsed.id)) {
          if (isValidFingerprint(parsed.fingerprint)) {
            return { kind: 'bound', id: parsed.id, fingerprint: parsed.fingerprint };
          }
          if (parsed.fingerprint === null) {
            return { kind: 'inspect', id: parsed.id };
          }
        }
        if (isNonEmptyTrimmedString(parsed.id)) {
          return { kind: 'legacy', id: parsed.id };
        }
      }
    } catch {
      // Fall through to legacy/malformed reselection requirement.
    }
    return { kind: 'legacy', id: '' };
  }
  return { kind: 'legacy', id: trimmed };
}

export function serializeStoredProfileSelection(identity: Pick<ProfileIdentity, 'id' | 'fingerprint'>): string {
  return JSON.stringify({
    version: MESSAGE_CAPABILITY_VERSION,
    id: identity.id,
    fingerprint: identity.fingerprint,
  });
}

export function serializeUnidentifiedProfileSelection(id: string): string {
  return JSON.stringify({
    version: MESSAGE_CAPABILITY_VERSION,
    id,
    fingerprint: null,
  });
}

export function parseDraftDefaultAnchor(raw: string | null | undefined): DraftDefaultAnchor | undefined {
  if (raw == null) return undefined;
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object' || parsed.version !== MESSAGE_CAPABILITY_VERSION) {
      return null;
    }
    if (parsed.identity === null) return null;
    const identity = parsed.identity as Record<string, unknown> | undefined;
    if (identity && isNonEmptyTrimmedString(identity.id) && isValidFingerprint(identity.fingerprint)) {
      return { id: identity.id, fingerprint: identity.fingerprint };
    }
    return null;
  } catch {
    return null;
  }
}

export function serializeDraftDefaultAnchor(anchor: DraftDefaultAnchor): string {
  return JSON.stringify({
    version: MESSAGE_CAPABILITY_VERSION,
    identity: anchor,
  });
}

function anchorMatchesIdentity(
  anchor: DraftDefaultAnchor,
  identity: ProfileIdentity | undefined,
): boolean {
  if (anchor === null) return identity == null;
  if (!identity) return false;
  return anchor.id === identity.id && anchor.fingerprint === identity.fingerprint;
}

export function resolveConversationCapability({
  desktop,
  page,
  selection = { kind: 'default' },
  hasDraft = false,
  draftDefaultAnchor,
}: {
  desktop: MessageDesktop;
  page: Pick<Page, 'available' | 'messageCapability' | 'profiles'>;
  selection?: StoredProfileSelection;
  hasDraft?: boolean;
  draftDefaultAnchor?: DraftDefaultAnchor;
}): ResolvedConversationCapability {
  const profileStates = new Map<string, EvaluatedCapability>();
  let fallback = defaultCapability(desktop, page);
  const rawProfiles = page.profiles;
  if (rawProfiles !== undefined && !Array.isArray(rawProfiles)) {
    return { available: false, reason: 'inconsistentCapability', profileStates };
  }
  const profiles = rawProfiles ?? [];

  // Validate catalog integrity (no duplicate IDs, at most one default, @default must be default).
  const seenIds = new Set<string>();
  let defaultOption: ProfileOption | undefined;
  let catalogInconsistent = false;
  for (const profile of profiles) {
    if (!profile || typeof profile !== 'object' || !isNonEmptyTrimmedString(profile.id)) {
      catalogInconsistent = true;
      continue;
    }
    if (seenIds.has(profile.id)) {
      catalogInconsistent = true;
    }
    seenIds.add(profile.id);
    if (profile.id === INLINE_DEFAULT_PROFILE_ID && !profile.default) {
      catalogInconsistent = true;
    }
    if (profile.default) {
      if (defaultOption) catalogInconsistent = true;
      else defaultOption = profile;
    }
  }

  const fallbackProtocolError = !fallback.available && PROTOCOL_ERRORS.has(fallback.reason);
  if (!fallbackProtocolError) {
    if (catalogInconsistent) {
      fallback = { available: false, reason: 'inconsistentCapability' };
    } else if (defaultOption) {
      const defaultOptionState = evaluateProfileOption(defaultOption);
      if (!capabilitiesMatch(fallback, defaultOptionState)) {
        fallback = { available: false, reason: 'inconsistentCapability' };
      }
    } else if (
      fallback.available ||
      fallback.profileIdentity != null ||
      (profiles.length > 0 &&
        fallback.reason !== 'noDefaultProfile' &&
        fallback.reason !== 'unknownProfile')
    ) {
      fallback = { available: false, reason: 'inconsistentCapability' };
    }
  }

  const catalogHealthy =
    fallback.available ||
    fallback.reason === 'noDefaultProfile' ||
    fallback.reason === 'unknownProfile' ||
    fallback.reason === 'isolationUnverified';

  for (const profile of profiles) {
    if (!profile || typeof profile !== 'object' || !isNonEmptyTrimmedString(profile.id)) continue;
    const canEvaluateOption =
      catalogHealthy && (fallback.available || !profile.default || fallback.reason === 'isolationUnverified');
    profileStates.set(profile.id, canEvaluateOption ? evaluateProfileOption(profile) : fallback);
  }

  const defaultIdentity = fallback.profileIdentity;
  const catalog = { defaultIdentity, profileStates };
  const block = (
    reason: CapabilityBlockReason,
    staleProfileId?: string,
  ): ResolvedConversationCapability => ({ ...catalog, available: false, reason, staleProfileId });

  if (!catalogHealthy && !fallback.available) return block(fallback.reason);
  if (selection.kind === 'legacy') return block('legacySelection', selection.id || undefined);

  let activeProfile = defaultOption;
  if (selection.kind === 'default') {
    if (
      hasDraft && draftDefaultAnchor !== undefined && defaultIdentity &&
      !anchorMatchesIdentity(draftDefaultAnchor, defaultIdentity)
    ) {
      return block('changedDefault');
    }
  } else {
    activeProfile = profiles.find((p) => p.id === selection.id);
    if (!activeProfile) return block('staleProfile', selection.id);
    const option = profileStates.get(selection.id);
    if (!option) return block('inconsistentCapability');
    if (!option.available && PROTOCOL_ERRORS.has(option.reason)) {
      return { ...block(option.reason), activeProfile };
    }
    // An inspected, unidentified option must be explicitly selected again once identified.
    const expected = selection.kind === 'bound' ? selection.fingerprint : undefined;
    if (option.profileIdentity?.fingerprint !== expected) return block('changedProfile', selection.id);
  }

  const state = activeProfile ? profileStates.get(activeProfile.id) : fallback;
  if (!state) return block('inconsistentCapability');
  return state.available
    ? { ...catalog, available: true, activeProfile, effectiveIdentity: state.profileIdentity }
    : { ...block(state.reason), activeProfile };
}

function validPendingIdentity(pending: StoredPendingMessage): boolean {
  // Legacy pending requests can have a profile name, but no identity or fingerprint.
  if (pending.profileIdentity === undefined && pending.fingerprint === undefined) return true;
  return (
    isValidProfileIdentity(pending.profileIdentity) &&
    pending.profile === pending.profileIdentity.id &&
    pending.fingerprint === pending.profileIdentity.fingerprint
  );
}

export function parsePendingMessage(raw: string): StoredPendingMessage | null {
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    if (
      typeof parsed.epoch !== 'string' ||
      !parsed.epoch ||
      typeof parsed.conversation !== 'string' ||
      !parsed.conversation ||
      typeof parsed.operation !== 'string' ||
      !parsed.operation ||
      typeof parsed.previous !== 'number' ||
      !Number.isInteger(parsed.previous) ||
      parsed.previous < 0 ||
      typeof parsed.message !== 'string'
    ) {
      return null;
    }
    const pending = parsed as unknown as StoredPendingMessage;
    return validPendingIdentity(pending) ? pending : null;
  } catch {
    return null;
  }
}

export function verifyTurnReceipt(
  pending: StoredPendingMessage,
  turn: Turn | null | undefined,
  expectedConversation: string,
  expectedEpoch: string,
): { ok: true } | { ok: false; reason: 'mismatch' } {
  if (!turn || typeof turn !== 'object') return { ok: false, reason: 'mismatch' };
  if (
    pending.epoch !== expectedEpoch ||
    pending.conversation !== expectedConversation ||
    turn.operation !== pending.operation ||
    turn.conversation !== expectedConversation ||
    turn.previous !== pending.previous ||
    turn.message !== pending.message
  ) {
    return { ok: false, reason: 'mismatch' };
  }

  if (!validPendingIdentity(pending) || !identitiesEqual(pending.profileIdentity, turn.profileIdentity)) {
    return { ok: false, reason: 'mismatch' };
  }
  return { ok: true };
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
        ? `Le profil mémorisé « ${compactId(staleProfileId)} » n’est plus configuré. Choisis un profil.`
        : 'Le profil mémorisé n’est plus configuré. Choisis un profil.';
    case 'changedProfile':
      return staleProfileId
        ? `Le profil « ${compactId(staleProfileId)} » a changé. Sélectionne-le à nouveau pour confirmer.`
        : 'Le profil mémorisé a changé. Sélectionne un profil pour confirmer.';
    case 'legacySelection':
      return staleProfileId
        ? `Le profil mémorisé « ${compactId(staleProfileId)} » doit être sélectionné à nouveau.`
        : 'Le profil mémorisé doit être sélectionné à nouveau.';
    case 'changedDefault':
      return 'Le profil par défaut a changé pendant la rédaction. Choisis un profil pour confirmer.';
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
