import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'node:test';
import {
  evaluateCapability,
  extractOriginalDraftFromBody,
  isDesktopMessageAvailable,
  matchRecoveredDraft,
  parseStoredProfileSelection,
  resolveConversationCapability,
  serializeStoredProfileSelection,
  verifyTurnReceipt,
} from '../src/dialogueState.ts';

const fp = (seed) => 'v1:' + createHash('sha256').update(seed).digest('hex');

const defaultIdentity = {
  id: '@default',
  provider: 'claude',
  model: 'claude-sonnet-5-5',
  fingerprint: fp('@default:claude:claude-sonnet-5-5'),
};
const chiefIdentity = {
  id: 'chief',
  provider: 'claude',
  model: 'claude-sonnet-5-5',
  fingerprint: fp('chief:claude:claude-sonnet-5-5'),
};
const solIdentity = {
  id: 'sol',
  provider: 'codex',
  model: 'gpt-6.2-sol',
  fingerprint: fp('sol:codex:gpt-6.2-sol'),
};
const piIdentity = {
  id: 'pi-zai',
  provider: 'pi/zai',
  model: 'zai/glm-5.3',
  fingerprint: fp('pi-zai:pi/zai:zai/glm-5.3'),
};
const piFlagIdentity = {
  id: 'pi-flag',
  provider: 'pi/openai',
  model: 'gpt-5',
  fingerprint: fp('pi-flag:pi/openai:gpt-5'),
};

const capOk = (identity) => ({ version: 2, available: true, profileIdentity: identity });
const capUnverified = (identity) => ({
  version: 2,
  available: false,
  reason: 'isolationUnverified',
  ...(identity ? { profileIdentity: identity } : {}),
});
const noDefault = { version: 2, available: false, reason: 'noDefaultProfile' };
const unknownDefault = { version: 2, available: false, reason: 'unknownProfile' };

test('S0b · evaluateCapability requires v2, valid profileIdentity, opaque fingerprint, and consistent legacy booleans', () => {
  // Missing and non-v2 versions fail closed (including v1 and unknown v3).
  assert.deepEqual(evaluateCapability(undefined, true), { available: false, reason: 'missingCapability' });
  assert.deepEqual(evaluateCapability(null, true), { available: false, reason: 'missingCapability' });
  assert.deepEqual(evaluateCapability({ version: 1, available: true }, true), {
    available: false,
    reason: 'unsupportedVersion',
  });
  assert.deepEqual(
    evaluateCapability({ version: 1, available: true, profileIdentity: defaultIdentity }, true),
    { available: false, reason: 'unsupportedVersion' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 3, available: true, profileIdentity: defaultIdentity }, true),
    { available: false, reason: 'unsupportedVersion' },
  );
  assert.deepEqual(evaluateCapability({ version: 0, available: true }, true), {
    available: false,
    reason: 'unsupportedVersion',
  });

  // Contradictory reason, missing identity, malformed fingerprint/provider, or legacy boolean mismatch fail closed.
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true, reason: 'isolationUnverified', profileIdentity: defaultIdentity }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true, profileIdentity: { ...defaultIdentity, fingerprint: 'v1:UPPER' + '0'.repeat(59) } }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true, profileIdentity: { ...defaultIdentity, fingerprint: 'v2:' + 'a'.repeat(64) } }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true, profileIdentity: { ...defaultIdentity, fingerprint: 'v1:' + 'a'.repeat(63) } }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true, profileIdentity: { ...defaultIdentity, model: '' } }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true, profileIdentity: { ...piIdentity, provider: 'pi' } }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: true, profileIdentity: { ...piIdentity, provider: 'pi/' } }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(evaluateCapability(capOk(defaultIdentity), false), {
    available: false,
    reason: 'inconsistentCapability',
  });
  assert.deepEqual(evaluateCapability(capUnverified(defaultIdentity), true), {
    available: false,
    reason: 'inconsistentCapability',
  });

  // Unavailable profiles may omit profileIdentity and keep accessible reasons.
  assert.deepEqual(evaluateCapability(capUnverified(), false), {
    available: false,
    reason: 'isolationUnverified',
  });
  assert.deepEqual(evaluateCapability(capUnverified(defaultIdentity), false), {
    available: false,
    reason: 'isolationUnverified',
    profileIdentity: defaultIdentity,
  });
  assert.deepEqual(evaluateCapability({ version: 2, available: false, reason: 'futureReason' }, false), {
    available: false,
    reason: 'unknown',
  });
  // Malformed identity or identity attached to noDefaultProfile fails closed as inconsistent.
  assert.deepEqual(
    evaluateCapability({ version: 2, available: false, reason: 'noDefaultProfile', profileIdentity: defaultIdentity }, false),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(
    evaluateCapability({ version: 2, available: false, reason: 'isolationUnverified', profileIdentity: { ...defaultIdentity, fingerprint: 'bad' } }, false),
    { available: false, reason: 'inconsistentCapability' },
  );

  // Valid v2 capability authorizes sending and exposes profileIdentity.
  assert.deepEqual(evaluateCapability(capOk(defaultIdentity), true), {
    available: true,
    profileIdentity: defaultIdentity,
  });
  assert.deepEqual(evaluateCapability(capOk(piIdentity), true), {
    available: true,
    profileIdentity: piIdentity,
  });
});

test('S0b · isDesktopMessageAvailable requires valid v2 capability with profileIdentity and consistent chiefActions', () => {
  assert.equal(isDesktopMessageAvailable({ chiefActions: true }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: true, messageCapability: { version: 1, available: true } }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: true, messageCapability: { version: 3, available: true, profileIdentity: defaultIdentity } }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: true, messageCapability: { version: 2, available: true } }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: false, messageCapability: capOk(defaultIdentity) }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: true, messageCapability: capUnverified(defaultIdentity) }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: true, messageCapability: capOk(defaultIdentity) }), true);
});

test('S0b · resolveConversationCapability enforces option, Pi provider, inline @default, and catalog consistency', () => {
  const inlineProfiles = [
    { id: '@default', provider: 'claude', model: 'claude-sonnet-5-5', default: true, messageCapability: capOk(defaultIdentity) },
    { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: capOk(solIdentity) },
    { id: 'pi-zai', provider: 'pi', model: 'zai/glm-5.3', default: false, messageCapability: capOk(piIdentity) },
    { id: 'pi-flag', provider: 'pi', model: 'gpt-5', default: false, messageCapability: capOk(piFlagIdentity) },
    { id: 'broken-empty', provider: 'pi', model: '', default: false, messageCapability: capUnverified() },
  ];

  // Inline @default works when snapshot, page, and catalog agree.
  const inlineResolved = resolveConversationCapability({
    desktop: { chiefActions: true, messageCapability: capOk(defaultIdentity) },
    page: { available: true, messageCapability: capOk(defaultIdentity), profiles: inlineProfiles },
  });
  assert.equal(inlineResolved.available, true);
  assert.equal(inlineResolved.activeProfile?.id, '@default');
  assert.deepEqual(inlineResolved.effectiveIdentity, defaultIdentity);

  // Pi option (provider: "pi") matches effective provider "pi/zai" and "pi/openai".
  for (const [id, identity] of [
    ['pi-zai', piIdentity],
    ['pi-flag', piFlagIdentity],
  ]) {
    const resolved = resolveConversationCapability({
      desktop: { chiefActions: true, messageCapability: capOk(defaultIdentity) },
      page: { available: true, messageCapability: capOk(defaultIdentity), profiles: inlineProfiles },
      selection: { kind: 'bound', id, fingerprint: identity.fingerprint },
    });
    assert.equal(resolved.available, true, id);
    assert.deepEqual(resolved.effectiveIdentity, identity);
  }

  // Pi option rejects mismatched sub-provider or non-pi provider.
  const badPi = resolveConversationCapability({
    desktop: { chiefActions: false, messageCapability: noDefault },
    page: {
      available: false,
      messageCapability: noDefault,
      profiles: [
        {
          id: 'pi-zai',
          provider: 'pi',
          model: 'zai/glm-5.3',
          default: false,
          messageCapability: capOk({ ...piIdentity, provider: 'pi/other' }),
        },
      ],
    },
    selection: { kind: 'bound', id: 'pi-zai', fingerprint: piIdentity.fingerprint },
  });
  assert.equal(badPi.available, false);
  assert.equal(badPi.reason, 'inconsistentCapability');

  // Unavailable profile with empty model and missing identity keeps isolationUnverified reason accessible.
  const emptyUnavail = resolveConversationCapability({
    desktop: { chiefActions: true, messageCapability: capOk(defaultIdentity) },
    page: { available: true, messageCapability: capOk(defaultIdentity), profiles: inlineProfiles },
    selection: { kind: 'inspect', id: 'broken-empty' },
  });
  assert.equal(emptyUnavail.available, false);
  assert.equal(emptyUnavail.reason, 'isolationUnverified');
  assert.equal(emptyUnavail.profileStates.get('broken-empty')?.reason, 'isolationUnverified');

  // Stale catalog: snapshot and page disagree on default fingerprint -> inconsistentCapability.
  const staleDefault = resolveConversationCapability({
    desktop: { chiefActions: true, messageCapability: capOk(defaultIdentity) },
    page: {
      available: true,
      messageCapability: capOk({ ...defaultIdentity, fingerprint: fp('other') }),
      profiles: inlineProfiles,
    },
    selection: { kind: 'bound', id: 'sol', fingerprint: solIdentity.fingerprint },
  });
  assert.equal(staleDefault.available, false);
  assert.equal(staleDefault.reason, 'inconsistentCapability');

  // Stale catalog: default missing from page.profiles while page claims available default.
  const missingDefaultOption = resolveConversationCapability({
    desktop: { chiefActions: true, messageCapability: capOk(defaultIdentity) },
    page: {
      available: true,
      messageCapability: capOk(defaultIdentity),
      profiles: [{ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: capOk(solIdentity) }],
    },
  });
  assert.equal(missingDefaultOption.available, false);
  assert.equal(missingDefaultOption.reason, 'inconsistentCapability');

  // Stale catalog: duplicate profile IDs or multiple defaults fail closed.
  const dupCatalog = resolveConversationCapability({
    desktop: { chiefActions: true, messageCapability: capOk(defaultIdentity) },
    page: {
      available: true,
      messageCapability: capOk(defaultIdentity),
      profiles: [
        { id: '@default', provider: 'claude', model: 'claude-sonnet-5-5', default: true, messageCapability: capOk(defaultIdentity) },
        { id: '@default', provider: 'claude', model: 'claude-sonnet-5-5', default: false, messageCapability: capOk(defaultIdentity) },
      ],
    },
  });
  assert.equal(dupCatalog.available, false);
  assert.equal(dupCatalog.reason, 'inconsistentCapability');

  // Missing default does not fall back to profiles[0], while explicit bound selection works.
  const noDefImplicit = resolveConversationCapability({
    desktop: { chiefActions: false, messageCapability: noDefault },
    page: {
      available: false,
      messageCapability: noDefault,
      profiles: [{ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: capOk(solIdentity) }],
    },
  });
  assert.equal(noDefImplicit.available, false);
  assert.equal(noDefImplicit.reason, 'noDefaultProfile');
  assert.equal(noDefImplicit.activeProfile, undefined);

  const noDefExplicit = resolveConversationCapability({
    desktop: { chiefActions: false, messageCapability: unknownDefault },
    page: {
      available: false,
      messageCapability: unknownDefault,
      profiles: [{ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: capOk(solIdentity) }],
    },
    selection: { kind: 'bound', id: 'sol', fingerprint: solIdentity.fingerprint },
  });
  assert.equal(noDefExplicit.available, true);
  assert.deepEqual(noDefExplicit.effectiveIdentity, solIdentity);
});

test('S0b · bare v1 stored IDs, removed profiles, recycled IDs, and implicit default drift all require explicit reselection', () => {
  const profiles = [
    { id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', default: true, messageCapability: capOk(chiefIdentity) },
    { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: capOk(solIdentity) },
  ];
  const desktop = { chiefActions: true, messageCapability: capOk(chiefIdentity) };
  const page = { available: true, messageCapability: capOk(chiefIdentity), profiles };

  // Bare v1 stored ID parses as legacy and fails closed.
  const bareParsed = parseStoredProfileSelection('sol');
  assert.deepEqual(bareParsed, { kind: 'legacy', id: 'sol' });
  const bareResolved = resolveConversationCapability({ desktop, page, selection: bareParsed });
  assert.equal(bareResolved.available, false);
  assert.equal(bareResolved.reason, 'legacySelection');
  assert.equal(bareResolved.staleProfileId, 'sol');
  assert.equal(bareResolved.activeProfile, undefined);

  // Target-scoped v2 serialization round-trips id + fingerprint.
  const serialized = serializeStoredProfileSelection(solIdentity);
  assert.deepEqual(parseStoredProfileSelection(serialized), {
    kind: 'bound',
    id: 'sol',
    fingerprint: solIdentity.fingerprint,
  });

  // Removed profile fails closed without fallback.
  const removed = resolveConversationCapability({
    desktop,
    page,
    selection: { kind: 'bound', id: 'removed-profile', fingerprint: fp('removed') },
  });
  assert.equal(removed.available, false);
  assert.equal(removed.reason, 'staleProfile');
  assert.equal(removed.staleProfileId, 'removed-profile');
  assert.equal(removed.activeProfile, undefined);

  // Recycled ID (same name "sol", different fingerprint) fails closed without fallback.
  const recycled = resolveConversationCapability({
    desktop,
    page,
    selection: { kind: 'bound', id: 'sol', fingerprint: fp('old-sol-different-model') },
  });
  assert.equal(recycled.available, false);
  assert.equal(recycled.reason, 'changedProfile');
  assert.equal(recycled.staleProfileId, 'sol');
  assert.equal(recycled.activeProfile, undefined);

  // Implicit default cannot silently change underneath an active draft.
  const driftedSameId = resolveConversationCapability({
    desktop,
    page,
    selection: { kind: 'default' },
    hasDraft: true,
    draftDefaultAnchor: { id: 'chief', fingerprint: fp('chief:old-model') },
  });
  assert.equal(driftedSameId.available, false);
  assert.equal(driftedSameId.reason, 'changedDefault');
  assert.equal(driftedSameId.activeProfile, undefined);

  const driftedDifferentId = resolveConversationCapability({
    desktop,
    page,
    selection: { kind: 'default' },
    hasDraft: true,
    draftDefaultAnchor: { id: '@default', fingerprint: defaultIdentity.fingerprint },
  });
  assert.equal(driftedDifferentId.available, false);
  assert.equal(driftedDifferentId.reason, 'changedDefault');

  const driftedFromUnidentified = resolveConversationCapability({
    desktop,
    page,
    selection: { kind: 'default' },
    hasDraft: true,
    draftDefaultAnchor: null,
  });
  assert.equal(driftedFromUnidentified.available, false);
  assert.equal(driftedFromUnidentified.reason, 'changedDefault');

  // Matching anchor under active draft stays allowed.
  const anchoredOk = resolveConversationCapability({
    desktop,
    page,
    selection: { kind: 'default' },
    hasDraft: true,
    draftDefaultAnchor: { id: 'chief', fingerprint: chiefIdentity.fingerprint },
  });
  assert.equal(anchoredOk.available, true);
  assert.deepEqual(anchoredOk.effectiveIdentity, chiefIdentity);

  // Without a draft, implicit default adopts current default cleanly.
  const noDraftOk = resolveConversationCapability({
    desktop,
    page,
    selection: { kind: 'default' },
    hasDraft: false,
    draftDefaultAnchor: { id: '@default', fingerprint: defaultIdentity.fingerprint },
  });
  assert.equal(noDraftOk.available, true);
  assert.deepEqual(noDraftOk.effectiveIdentity, chiefIdentity);
});

test('S0b · verifyTurnReceipt confirms full v2 intent and keeps v92 null-identity unbound recovery safe', () => {
  const boundPending = {
    epoch: 'e1',
    conversation: 'global',
    operation: 'op-bound',
    previous: 2,
    message: 'Vérifie la migration',
    profile: solIdentity.id,
    fingerprint: solIdentity.fingerprint,
    profileIdentity: solIdentity,
    draft: 'Vérifie la migration',
  };
  const boundTurn = {
    seq: 3,
    operation: 'op-bound',
    conversation: 'global',
    previous: 2,
    message: 'Vérifie la migration',
    recipient: 'chief-of-staff',
    sent: 1000,
    state: 'answered',
    reply: 'OK',
    finished: 1001,
    profileIdentity: solIdentity,
  };

  assert.equal(verifyTurnReceipt(boundPending, boundTurn, 'global', 'e1').ok, true);
  for (const key of ['profile', 'fingerprint', 'profileIdentity']) {
    const incomplete = { ...boundPending };
    delete incomplete[key];
    assert.equal(verifyTurnReceipt(incomplete, boundTurn, 'global', 'e1').ok, false, key);
  }
  // Any mismatch in epoch, conversation, previous, message, or profileIdentity fails.
  assert.equal(verifyTurnReceipt(boundPending, boundTurn, 'global', 'e2').ok, false);
  assert.equal(verifyTurnReceipt(boundPending, { ...boundTurn, conversation: 'other' }, 'global', 'e1').ok, false);
  assert.equal(verifyTurnReceipt(boundPending, { ...boundTurn, previous: 1 }, 'global', 'e1').ok, false);
  assert.equal(verifyTurnReceipt(boundPending, { ...boundTurn, message: 'Autre' }, 'global', 'e1').ok, false);
  assert.equal(verifyTurnReceipt(boundPending, { ...boundTurn, profileIdentity: null }, 'global', 'e1').ok, false);
  assert.equal(
    verifyTurnReceipt(boundPending, { ...boundTurn, profileIdentity: { ...solIdentity, id: 'chief' } }, 'global', 'e1').ok,
    false,
  );
  assert.equal(
    verifyTurnReceipt(boundPending, { ...boundTurn, profileIdentity: { ...solIdentity, provider: 'claude' } }, 'global', 'e1').ok,
    false,
  );
  assert.equal(
    verifyTurnReceipt(boundPending, { ...boundTurn, profileIdentity: { ...solIdentity, model: 'other' } }, 'global', 'e1').ok,
    false,
  );
  assert.equal(
    verifyTurnReceipt(boundPending, { ...boundTurn, profileIdentity: { ...solIdentity, fingerprint: fp('different') } }, 'global', 'e1').ok,
    false,
  );

  // Legacy unbound pending record recovers v92 null-identity receipt safely, but rejects unexpected identity or mismatch.
  const legacyPending = {
    epoch: 'e1',
    conversation: 'global',
    operation: 'op-legacy',
    previous: 0,
    message: 'Classe le dossier',
  };
  const v92Turn = {
    seq: 1,
    operation: 'op-legacy',
    conversation: 'global',
    previous: 0,
    message: 'Classe le dossier',
    recipient: 'chief-of-staff',
    sent: 1000,
    state: 'answered',
    reply: 'Classé.',
    finished: 1001,
    profileIdentity: null,
  };
  assert.equal(verifyTurnReceipt(legacyPending, v92Turn, 'global', 'e1').ok, true);
  assert.equal(verifyTurnReceipt(legacyPending, { ...v92Turn, profileIdentity: undefined }, 'global', 'e1').ok, true);
  assert.equal(verifyTurnReceipt(legacyPending, { ...v92Turn, profileIdentity: solIdentity }, 'global', 'e1').ok, false);
  assert.equal(verifyTurnReceipt(legacyPending, { ...v92Turn, message: 'Modifié' }, 'global', 'e1').ok, false);
});

test('S0b · matchRecoveredDraft prevents substring clobbering while cleaning exact original drafts', () => {
  const base = {
    epoch: 'e1',
    conversation: 'global',
    operation: 'op-1',
    previous: 0,
  };

  assert.equal(
    matchRecoveredDraft({ ...base, message: 'Classe le dossier' }, 'dossier').clearDraft,
    false,
  );
  assert.equal(
    matchRecoveredDraft({ ...base, message: 'Classe le dossier', draft: 'Classe le dossier' }, 'dossier').clearDraft,
    false,
  );

  const quoted = '> Extrait cité\n\nClasse le dossier';
  const bodyWithRefAndFiles =
    'Réf : pr:atelier/portail#42\n\n' +
    quoted +
    '\n\n[Pièce jointe : screen.png (image/png, 1 Ko) -> /tmp/screen.png]';
  assert.deepEqual(extractOriginalDraftFromBody(bodyWithRefAndFiles), {
    text: quoted,
    reference: 'pr:atelier/portail#42',
  });
  assert.deepEqual(matchRecoveredDraft({ ...base, message: bodyWithRefAndFiles }, quoted), {
    clearDraft: true,
    clearReference: true,
    reference: 'pr:atelier/portail#42',
  });
  assert.deepEqual(matchRecoveredDraft({ ...base, message: bodyWithRefAndFiles }, 'dossier'), {
    clearDraft: false,
    clearReference: false,
    reference: 'pr:atelier/portail#42',
  });
});
