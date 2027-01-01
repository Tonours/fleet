import { extractOriginalDraftFromBody, matchRecoveredDraft, type StoredPendingMessage } from './dialogueState.ts';
import { localStore } from './localKeys.ts';

/** What another part of the app wants to talk about, with the Chief or with an agent. */
export interface ChatReference {
  /** Says it in « À propos de … ». */
  label: string;
  /** Says it to who reads the message, on one line. */
  canonical: string;
  /** The first words, that the owner can change. */
  text?: string;
  /** They only start a sentence. Alone they are no message. */
  unfinished?: boolean;
  /** What the owner wrote already, in the place of these words. */
  wrote?: string;
  /** Takes what they wrote out of the field where it was, once this one holds it. */
  taken?: () => void;
  /** Why the Chief has it, and not the agent it is about. */
  note?: string;
}

/** A text that the app proposed. It says what it is about, and never touches what the owner writes. */
export interface Proposal {
  label: string;
  canonical: string;
  proposed: string;
  text: string;
  /** What was proposed only starts a sentence. */
  unfinished?: boolean;
  /** The owner sent it. Until it arrives it is theirs, as if they had changed it. */
  sent?: boolean;
  note?: string;
}

/** What waits to leave for the Chief or an agent: the text of the owner, and what the app proposed over it. The last one is in the field. */
export interface Writing {
  own: string;
  proposals: readonly Proposal[];
}

export const inField = ({ own, proposals }: Writing) => proposals.at(-1)?.text ?? own;

/** What the owner says in a proposal. A sentence that the app started says nothing until they go on with it. */
const said = ({ unfinished, proposed, text }: Proposal) => (unfinished && proposed.startsWith(text.trim()) ? '' : text);

/** What can leave of it. */
export function toSend({ own, proposals }: Writing) {
  const top = proposals.at(-1);
  return top ? said(top) : own;
}

const isProposal = (one: unknown): one is Proposal =>
  !!one &&
  typeof one === 'object' &&
  ['label', 'canonical', 'proposed', 'text'].every((key) => typeof Reflect.get(one, key) === 'string') &&
  ['string', 'undefined'].includes(typeof Reflect.get(one, 'note'));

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

export const readWriting = (key: string) =>
  restored(localStorage.getItem(key + ':draft'), localStorage.getItem(key + ':about:draft'));

/** Throws when this device refuses to keep it. */
export function keepWriting(key: string, { own, proposals }: Writing) {
  /** A text of the owner has its list beside it, even empty: without one it would pass for the one draft of an older app. */
  const kept = own || proposals.length > 0;
  for (const [name, text] of [
    [':draft', own],
    [':about:draft', kept ? JSON.stringify(proposals) : ''],
  ]) {
    if (text) localStore.setItem(key + name, text);
    else localStore.removeItem(key + name);
  }
}

/** What was typed while a message left goes on from what stays in its field. */
export const goingOn = (stays: string, ahead: string) => [stays, ahead].filter(Boolean).join('\n\n');

/** The keys that were pressed go to the text in the field, and to no other. */
export function typed({ own, proposals }: Writing, text: string): Writing {
  const last = proposals.at(-1);
  return last ? { own, proposals: [...proposals.slice(0, -1), { ...last, text }] } : { own: text, proposals };
}

/** The question, the check or the order that a proposal is about: its id stays when its words change. Without an id, its words are all there is. */
const subjectOf = (canonical: string) => /^(?:question:\S+|check:[^\s:]+:\S+|order:\S+)(?= )/.exec(canonical)?.[0] ?? canonical;

/**
 * A message is on its way. What it was written in is not one that nobody touched. `kept` is what the device has:
 * another window may have written there since, and only the proposal that leaves is the one of this window. When the
 * device has other words for that one, another window wrote them later: they did not leave, and they stay.
 */
export function sending(shown: Writing, { reference }: Pick<StoredPendingMessage, 'reference'>, kept = shown): Writing {
  const leaves = shown.proposals.find(({ canonical }) => canonical === reference);
  if (!leaves) return kept;
  const subject = subjectOf(leaves.canonical);
  if (kept.proposals.some(({ canonical, text }) => subjectOf(canonical) === subject && text !== leaves.text)) return kept;
  return {
    own: kept.own,
    proposals: [...kept.proposals.filter(({ canonical }) => subjectOf(canonical) !== subject), { ...leaves, sent: true }],
  };
}

/**
 * A new proposal takes the field. One that the owner changed, sent, or gave files to, waits under it: they find
 * it back when this one leaves. One that nobody touched makes room. What they wrote already joins what they wrote
 * here about the same thing.
 */
export function propose({ own, proposals }: Writing, reference: ChatReference, files: readonly { about?: string }[]): Writing {
  const { label, canonical, text = '', unfinished, wrote, note } = reference;
  const hasFile = (one: Proposal) => files.some(({ about }) => about === one.canonical);
  const touched = (one: Proposal) => one.sent || one.text !== one.proposed || hasFile(one);
  const known = proposals.find((one) => subjectOf(one.canonical) === subjectOf(canonical));
  const kept = proposals.filter((one) => one !== known && touched(one));
  const merged = known && wrote ? [...new Set([said(known), wrote])].filter(Boolean).join('\n\n') : known?.text;
  const keepKnown = known && (known.sent || hasFile(known) || (touched(known) && !!merged?.trim()));
  const last = keepKnown
    ? known.sent || hasFile(known)
      ? { ...known, text: merged ?? known.text }
      : { ...known, label, canonical, text: merged ?? known.text }
    : { label, canonical, proposed: text, text: wrote ?? text, ...(unfinished && { unfinished }) };
  return { own, proposals: [...kept, { ...last, ...(note && { note }) }] };
}

/** Whether a reference targets a proposal already in the field. While that one is on its way it waits so its receipt does not consume the new reference. */
export const joins = ({ proposals }: Writing, { canonical }: ChatReference) =>
  proposals.some((one) => subjectOf(one.canonical) === subjectOf(canonical));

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

/** The same without the proposals on top that the owner emptied: what is under them waits too. */
export const uncovered = (writing: Writing): Writing =>
  writing.proposals.length && !inField(writing).trim() ? uncovered(putAway(writing)) : writing;

/** Which text a message is about: the proposal that it answers when it is still there, else the text of the owner. */
export const answers = ({ proposals }: Writing, sent: StoredPendingMessage) => {
  const { reference } = matchRecoveredDraft(sent, null);
  return reference === undefined
    ? undefined
    : proposals.find(({ canonical }) => subjectOf(canonical) === subjectOf(reference))?.canonical;
};

/**
 * What this window has goes over what the `device` keeps, for the texts that the owner `wrote` here: `undefined` is
 * their own. The one in the field stays in the field.
 */
export function over(device: Writing, shown: Writing, wrote: ReadonlySet<string | undefined>): Writing {
  const here = shown.proposals.filter(({ canonical }) => wrote.has(canonical));
  const inFront = here.filter((one) => one === shown.proposals.at(-1));
  const missing = here.filter(
    (one) => !device.proposals.some(({ canonical }) => subjectOf(canonical) === subjectOf(one.canonical)),
  );
  return {
    own: wrote.has(undefined) ? shown.own : device.own,
    proposals: [
      ...missing.filter((one) => !inFront.includes(one)),
      ...device.proposals
        .filter((one) => !inFront.some(({ canonical }) => subjectOf(canonical) === subjectOf(one.canonical)))
        .map((one) => here.find(({ canonical }) => subjectOf(canonical) === subjectOf(one.canonical)) ?? one),
      ...inFront,
    ],
  };
}

/** What leaves when the owner sends files without writing any words. */
export const attachmentOnly = 'Analyse les pièces jointes.';

/**
 * Without a receipt left to read, a text has left when the device no longer keeps it and the conversation has a
 * message with its very words, about the same thing. Another window sent it: this one would send it again. The device
 * alone does not say it, since an older window can write over what it keeps. What is `here` is of this window.
 */
export function remaining(
  { own, proposals }: Writing,
  device: Writing,
  messages: readonly string[],
  here: (about?: string) => boolean,
): Writing {
  const sent = messages.map(extractOriginalDraftFromBody);
  const subject = (about?: string) => about && subjectOf(about);
  const left = (words: string, about?: string, fallback?: string) =>
    !here(about) &&
    sent.some(
      ({ text, reference }) =>
        (text === words || (fallback !== undefined && text === fallback)) && subject(reference) === subject(about),
    );
  return {
    own: !device.own && left(own) ? '' : own,
    proposals: proposals.filter(
      (one) =>
        device.proposals.some((kept) => subjectOf(kept.canonical) === subjectOf(one.canonical)) ||
        !left(one.text, one.canonical, said(one) ? undefined : attachmentOnly),
    ),
  };
}

const encoder = new TextEncoder();

/** Where a text stands to its limit, for its field to say. */
export interface Limit {
  /** Its end, past the limit. */
  past: string;
  /** Where that starts, when more can follow it. */
  from?: number;
  /** Nothing, until it comes near its limit. */
  says?: string;
}

const figures = new Intl.NumberFormat('fr-FR');
const counted = (count: number, one: string) => `${figures.format(count)} ${one}${count > 1 ? 's' : ''}`;
export const characters = (count: number) => counted(count, 'caractère');

/**
 * The daemon counts some texts in characters, others in bytes. `taken` is what goes with the text. What is left is
 * told in the last 6 % of the limit, in what is counted: the next letter can take two bytes. What is too long is there
 * to read, and told in characters.
 */
export function limited(text: string, most: { characters: number } | { bytes: number }, taken = 0): Limit {
  const limit = 'bytes' in most ? most.bytes : most.characters;
  let past, left;
  if ('bytes' in most) {
    const { read, written } = encoder.encodeInto(text, new Uint8Array(Math.max(0, limit - taken)));
    past = text.slice(read);
    left = Math.max(0, limit - taken - written);
  } else {
    const all = Array.from(text);
    left = limit - taken - all.length;
    past = left < 0 ? all.slice(left).join('') : '';
  }
  if (past) {
    const all = 'characters' in most ? figures.format(limit) : limit % 1024 ? `${figures.format(limit)} octets` : `${limit / 1024} Ko`;
    return { past, says: `${characters(Array.from(past).length)} de trop, ${all} au plus` };
  }
  return left > 0.06 * limit ? { past } : { past, says: `Encore ${counted(left, 'bytes' in most ? 'octet' : 'caractère')}` };
}

/** What the daemon takes on one line, from a field where the owner can start several. It takes no character of control. */
export const inOne = (text: string) =>
  text.replace(/[\s\p{Cc}]+/gu, (blank) => (/[\p{Cc}\u2028\u2029]/u.test(blank) ? ' ' : blank)).trim();

/** Where what is `past` its limit starts in a text. When it was counted without some blanks, its letters tell. */
export function startOf(text: string, past: string) {
  if (text.endsWith(past)) return text.length - past.length;
  let letters = past.replace(/[\s\p{Cc}]/gu, '').length;
  let start = text.length;
  while (letters && start) if (/[^\s\p{Cc}]/u.test(text[--start])) letters--;
  return start;
}

/** How the words of another end, without their marks nor their code: the last sentence, and those before it that fit in two short lines. */
export function endOf(body: string) {
  const sentences = body
    .replace(/^ *(```|~~~)[^]*?^ *\1.*$/gm, '')
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/^ *(?:#+|[-+>]|\d+[.)]) +/gm, '')
    .replace(/[*`]/g, '')
    .trim()
    .split(/(?<=[.?!…]) +|\s*\n\s*/);
  let end = sentences.pop()!;
  while (sentences.length && sentences.at(-1)!.length + end.length < 104) end = `${sentences.pop()} ${end}`;
  return sentences.length ? `… ${end}` : end;
}

/** The most that a message holds, for the Chief as for an agent. */
const bytes = 8192;
const weight = (text: string) => encoder.encode(text).length;
/** The least that is told of a subject: its first 200 characters, or all of it when that is no longer. */
function least(canonical: string) {
  const id = /^(?:question:\S+|check:[^\s:]+:\S+|thread:\S+|order:\S+) /.exec(canonical)?.[0].length ?? 0;
  const cut = Array.from(canonical).slice(0, Math.max(200, id + 20)).join('') + '…';
  return weight(cut) < weight(canonical) ? cut : canonical;
}

/**
 * What leaves: what it is about on a line of its own, then the words and the files. When they do not fit together
 * the end of a long subject gives way, and « … » shows it. Null when it is too long all the same.
 */
export function letter(about: Pick<Proposal, 'canonical'> | undefined, ...parts: string[]) {
  const told = (subject = '') => [subject && `Réf : ${subject}`, ...parts].filter(Boolean).join('\n\n');
  const room = (body: string) => bytes - weight(body);
  const { canonical = '' } = about ?? {};
  if (room(told(canonical)) >= 0) return told(canonical);
  if (room(told(least(canonical))) < 0) return null;
  // TextEncoder.encodeInto().read counts UTF-16 code units (matching String.slice), not UTF-8 bytes.
  const { read } = encoder.encodeInto(canonical, new Uint8Array(room(told('…'))));
  return told(canonical.slice(0, read) + '…');
}

/** Where the words of the owner stand to a letter with its `files`, once its subject has given all it can. */
export function surplus(about: Pick<Proposal, 'canonical'> | undefined, words: string, files = '') {
  const rest = [about && `Réf : ${least(about.canonical)}`, files].filter(Boolean).join('\n\n');
  return limited(words, { bytes }, weight(rest && rest + '\n\n'));
}

/**
 * An agent has a message, and its receipt holds nothing else: the text that made it has left. What was `told` over it, as
 * the corrections that it goes with, is no text of its field.
 */
export function delivered({ own, proposals }: Writing, message: string, told = ''): Writing {
  const left = proposals.find((one) => letter(one, told, one.text) === message);
  if (left) return { own, proposals: proposals.filter((one) => one !== left) };
  return { own: letter(undefined, told, own) === message ? '' : own, proposals };
}

/**
 * A message has left, and its own text with it. What was written since stays, and so does every other text:
 * one about a proposal that is gone takes nothing. When another window sent it, `files` are the ones of this
 * window: they did not leave, so the proposal that they are for stays with them, to send. Once `apart`, the text
 * of the owner is no more the one draft of an older app: what that app sent takes nothing of it. What the owner
 * `keeps` stays too, even with the very words that were sent: what was typed in this window, and their own text when
 * another window has sent the message. That one clears the draft that both have, and `remaining` follows it here.
 */
export function received(
  { own, proposals }: Writing,
  sent: StoredPendingMessage,
  files: readonly { about?: string }[] = [],
  apart = false,
  keeps = false,
): Writing {
  const { reference } = matchRecoveredDraft(sent, null);
  const about =
    reference === undefined
      ? undefined
      : proposals.find(({ canonical }) => subjectOf(canonical) === subjectOf(reference));
  if (keeps || (!about && (sent.reference || (apart && sent.draft === undefined)))) return { own, proposals };
  const { clearDraft } = matchRecoveredDraft(sent, about?.text ?? own);
  if (!clearDraft) return { own, proposals };
  if (about && files.some((file) => file.about === about.canonical || file.about === reference))
    return { own, proposals: proposals.map((one) => (one === about ? { ...one, sent: undefined } : one)) };
  return about ? { own, proposals: proposals.filter((one) => one !== about) } : { own: '', proposals };
}
