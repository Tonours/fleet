import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  evaluateCapability,
  extractOriginalDraftFromBody,
  isDesktopMessageAvailable,
  matchRecoveredDraft,
  resolveConversationCapability,
} from '../src/dialogueState.ts';

const eligible = { version: 1, available: true };
const unverified = { version: 1, available: false, reason: 'isolationUnverified' };
const noDefault = { version: 1, available: false, reason: 'noDefaultProfile' };

test('S0a · evaluateCapability fails closed on missing, unknown version, or inconsistent payloads', () => {
  assert.deepEqual(evaluateCapability(undefined, true), { available: false, reason: 'missingCapability' });
  assert.deepEqual(evaluateCapability(null, true), { available: false, reason: 'missingCapability' });
  assert.deepEqual(evaluateCapability({ version: 2, available: true }, true), {
    available: false,
    reason: 'unsupportedVersion',
  });
  assert.deepEqual(evaluateCapability({ version: 0, available: true }, true), {
    available: false,
    reason: 'unsupportedVersion',
  });
  assert.deepEqual(
    evaluateCapability({ version: 1, available: true, reason: 'isolationUnverified' }, true),
    { available: false, reason: 'inconsistentCapability' },
  );
  assert.deepEqual(evaluateCapability(eligible, false), {
    available: false,
    reason: 'inconsistentCapability',
  });
  assert.deepEqual(evaluateCapability(unverified, true), {
    available: false,
    reason: 'isolationUnverified',
  });
  assert.deepEqual(evaluateCapability({ version: 1, available: false, reason: 'futureReason' }, true), {
    available: false,
    reason: 'unknown',
  });
  assert.deepEqual(evaluateCapability(eligible, true), { available: true });
});

test('S0a · isDesktopMessageAvailable requires valid v1 capability and consistent chiefActions', () => {
  assert.equal(isDesktopMessageAvailable({ chiefActions: true }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: true, messageCapability: unverified }), false);
  assert.equal(isDesktopMessageAvailable({ chiefActions: false, messageCapability: eligible }), false);
  assert.equal(
    isDesktopMessageAvailable({ chiefActions: true, messageCapability: { version: 2, available: true } }),
    false,
  );
  assert.equal(isDesktopMessageAvailable({ chiefActions: true, messageCapability: eligible }), true);
});

test('S0a · resolveConversationCapability never silently falls back on stale ID or missing default', () => {
  const profiles = [
    { id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', default: true, messageCapability: eligible },
    { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: eligible },
  ];

  // Stale stored ID fails closed even when eligible default & first profiles exist.
  const stale = resolveConversationCapability({
    desktop: { chiefActions: true, messageCapability: eligible },
    page: { available: true, messageCapability: eligible, profiles },
    selectedProfileId: 'removed-profile',
  });
  assert.equal(stale.available, false);
  assert.equal(stale.reason, 'staleProfile');
  assert.equal(stale.activeProfile, undefined);
  assert.equal(stale.staleProfileId, 'removed-profile');

  // Missing default does not pick profiles[0].
  const missingDefault = resolveConversationCapability({
    desktop: { chiefActions: false, messageCapability: noDefault },
    page: {
      available: false,
      messageCapability: noDefault,
      profiles: [{ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: eligible }],
    },
    selectedProfileId: undefined,
  });
  assert.equal(missingDefault.available, false);
  assert.equal(missingDefault.reason, 'noDefaultProfile');
  assert.equal(missingDefault.activeProfile, undefined);

  // Explicit selection of eligible non-default profile succeeds.
  const explicit = resolveConversationCapability({
    desktop: { chiefActions: false, messageCapability: noDefault },
    page: {
      available: false,
      messageCapability: noDefault,
      profiles: [{ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', default: false, messageCapability: eligible }],
    },
    selectedProfileId: 'sol',
  });
  assert.equal(explicit.available, true);
  assert.equal(explicit.activeProfile?.id, 'sol');

  // Missing capability on page blocks even if a profile claims available: true.
  const legacyPage = resolveConversationCapability({
    desktop: { chiefActions: true, messageCapability: eligible },
    page: { available: true, profiles },
    selectedProfileId: 'sol',
  });
  assert.equal(legacyPage.available, false);
  assert.equal(legacyPage.reason, 'missingCapability');
});

test('S0a · matchRecoveredDraft prevents substring clobbering while cleaning exact original drafts', () => {
  const base = {
    epoch: 'e1',
    conversation: 'global',
    operation: 'op-1',
    previous: 0,
  };

  // Substring draft MUST survive (legacy record without .draft and modern record with .draft).
  assert.equal(
    matchRecoveredDraft({ ...base, message: 'Classe le dossier' }, 'dossier').clearDraft,
    false,
  );
  assert.equal(
    matchRecoveredDraft({ ...base, message: 'Intro\n\ndossier' }, 'dossier').clearDraft,
    false,
  );
  assert.equal(
    matchRecoveredDraft({ ...base, message: 'Classe le dossier', draft: 'Classe le dossier' }, 'dossier').clearDraft,
    false,
  );

  // Exact original draft with quoted text, canonical reference and attachments IS cleared.
  const quoted = '> Extrait cité\n\nClasse le dossier';
  const bodyWithRefAndFiles =
    'Réf : pr:atelier/portail#42\n\n' +
    quoted +
    '\n\n[Pièce jointe : screen.png (image/png, 1 Ko) -> /tmp/screen.png]\n' +
    '[Pièce jointe : trace.log (text/plain, 2 Ko) -> /tmp/trace.log]';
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

  // Attachment-only send (empty draft) does not clear a newer draft typed later.
  assert.equal(
    matchRecoveredDraft(
      {
        ...base,
        message: 'Analyse les pièces jointes.\n\n[Pièce jointe : a.png (image/png, 1 Ko) -> /tmp/a.png]',
        draft: '',
      },
      'Analyse les pièces jointes.',
    ).clearDraft,
    false,
  );
});

test('a selected profile cannot override incompatible snapshot and page capabilities', () => {
  const page = {
    available: true, messageCapability: eligible,
    profiles: [{ id: 'named', provider: 'pi', model: 'test', messageCapability: eligible }],
  };
  for (const desktop of [
    { chiefActions: true, messageCapability: unverified },
    { chiefActions: false, messageCapability: noDefault },
    { chiefActions: true, messageCapability: { version: 1, available: false, reason: 'future' } },
  ]) {
    assert.equal(resolveConversationCapability({ desktop, page, selectedProfileId: 'named' }).available, false);
  }
});
