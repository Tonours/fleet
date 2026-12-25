import { matchRecoveredDraft, type StoredPendingMessage } from './dialogueState.ts';

/** What another part of the app wants to talk about with the Chief. */
export interface ChatReference {
  /** Says it in « À propos de … ». */
  label: string;
  /** Says it to the Chief, on one line. */
  canonical: string;
  /** The first words, that the owner can change. */
  text?: string;
}

/** A text that the app proposed. It says what it is about, and never touches what the owner writes. */
export interface Proposal {
  label: string;
  canonical: string;
  proposed: string;
  text: string;
  /** The owner sent it. Until it arrives it is theirs, as if they had changed it. */
  sent?: boolean;
}

/** What waits to leave for the Chief: the text of the owner, and what the app proposed over it. The last one is in the field. */
export interface Writing {
  own: string;
  proposals: readonly Proposal[];
}

export const inField = ({ own, proposals }: Writing) => proposals.at(-1)?.text ?? own;

const isProposal = (one: unknown): one is Proposal =>
  !!one &&
  typeof one === 'object' &&
  ['label', 'canonical', 'proposed', 'text'].every((key) => typeof Reflect.get(one, key) === 'string');

/**
 * What this device keeps from one window to the next. An older app had one draft for all: what it `sent` about
 * something is no text of the owner.
 */
export function restored(own: string | null, proposals: string | null, sent?: StoredPendingMessage): Writing {
  if (proposals === null && sent?.reference && own === sent.draft) return { own: '', proposals: [] };
  let list: unknown;
  try {
    list = JSON.parse(proposals ?? '[]');
  } catch {
    list = [];
  }
  return { own: own ?? '', proposals: Array.isArray(list) ? list.filter(isProposal) : [] };
}

/** The keys that were pressed go to the text in the field, and to no other. */
export function typed({ own, proposals }: Writing, text: string): Writing {
  const last = proposals.at(-1);
  return last ? { own, proposals: [...proposals.slice(0, -1), { ...last, text }] } : { own: text, proposals };
}

/**
 * A message is on its way. What it was written in is not one that nobody touched. `kept` is what the device has:
 * another window may have written there since, and only the proposal that leaves is the one of this window.
 */
export function sending(shown: Writing, { reference }: StoredPendingMessage, kept = shown): Writing {
  const leaves = shown.proposals.find(({ canonical }) => canonical === reference);
  if (!leaves) return kept;
  return { own: kept.own, proposals: [...kept.proposals.filter(({ canonical }) => canonical !== reference), { ...leaves, sent: true }] };
}

/**
 * A new proposal takes the field. One that the owner changed, sent, or gave files to, waits under it: they find
 * it back when this one leaves. One that nobody touched makes room.
 */
export function propose({ own, proposals }: Writing, reference: ChatReference, files: readonly { about?: string }[]): Writing {
  const { label, canonical, text = '' } = reference;
  const touched = (one: Proposal) => one.sent || one.text !== one.proposed;
  const known = proposals.find((one) => one.canonical === canonical);
  const kept = proposals.filter(
    (one) => one !== known && (touched(one) || files.some(({ about }) => about === one.canonical)),
  );
  return { own, proposals: [...kept, known && touched(known) ? known : { label, canonical, proposed: text, text }] };
}

/** Each file with what it is for. One whose proposal has left without it waits in the field of the owner. */
export const housed = <File extends { about?: string }>(files: readonly File[], { proposals }: Writing): File[] =>
  files.map((file) =>
    file.about === undefined || proposals.some(({ canonical }) => canonical === file.about)
      ? file
      : { ...file, about: undefined },
  );

/** What is in the field goes, and what waited under it comes back. */
export const putAway = ({ own, proposals }: Writing): Writing =>
  proposals.length ? { own, proposals: proposals.slice(0, -1) } : { own: '', proposals };

/**
 * A message has left, and its own text with it. What was written since stays, and so does every other text:
 * one about a proposal that is gone takes nothing. When another window sent it, `files` are the ones of this
 * window: they did not leave, so the proposal that they are for stays with them, to send. Once `apart`, the text
 * of the owner is no more the one draft of an older app: what that app sent takes nothing of it. A message that
 * has its `draft` and no reference was that text, whichever window sent it: the windows share one, and the app that
 * opens again after a send that was cut has to clear it, or the owner would send it twice.
 */
export function received(
  { own, proposals }: Writing,
  sent: StoredPendingMessage,
  files: readonly { about?: string }[] = [],
  apart = false,
): Writing {
  const { reference } = matchRecoveredDraft(sent, null);
  const about = proposals.find(({ canonical }) => canonical === reference);
  if (!about && (sent.reference || (apart && sent.draft === undefined))) return { own, proposals };
  const { clearDraft } = matchRecoveredDraft(sent, about?.text ?? own);
  if (!clearDraft) return { own, proposals };
  if (about && files.some((file) => file.about === reference))
    return { own, proposals: proposals.map((one) => (one === about ? { ...one, sent: undefined } : one)) };
  return about ? { own, proposals: proposals.filter((one) => one !== about) } : { own: '', proposals };
}
