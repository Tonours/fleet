/**
 * What holds an order until its owner does something: one cause, where it was read and when, then the ways out, the
 * likeliest first. The daemon says it in one sentence, written for a terminal, and this file alone reads that sentence.
 */
import type { Member } from './desktop';
import type { StepPhase } from './flow';
import { isContested, isGiven, knownHoldKind, objectionsOf, pieceName, say, slow, type FullOrder, type OrderRow, type Piece } from './factory.ts';
import { capital } from './names.ts';
import { inWords } from './waiting.ts';

/** Only a working agent whose last sign Fleet dates needs a nudge. A blocked terminal needs an answer there. */
export const silentSince = (member?: Member) =>
  member?.activity?.stalled && member.state === 'working' && member.pane?.state !== 'blocked' ? member.activity.at : undefined;

type Kind = 'stalled' | 'reserved' | 'unread' | 'moving' | 'closed' | 'several' | 'unchecked' | 'unruled' | 'lost' | 'terminal' | 'paused' | 'slow' | 'unknown';

/** What every place says of it: its line, its tab and its page. A list tells as much of it as its own reading. */
export interface Cause {
  kind: Kind;
  /** Two or three words, which hold on one line. */
  word: string;
  title: string;
  /** What is said of its agent. */
  head: string;
}

const small = (words: string) => words[0].toLowerCase() + words.slice(1);
const cause = (kind: Kind, word: string, title: string, short = small(title)): Cause => ({ kind, word, title, head: `Bloqué : ${short}` });
const counted = (n: number, one: string, many: string) => (n > 1 ? `${capital(inWords(n))} ${many}` : `Un ${one}`);
const times = (n: number) => `${n > 1 ? inWords(n) : 'une'} fois`;
const list = new Intl.ListFormat('fr');

/**
 * What its agent has to give, in the order that a change goes. What a review found comes after what can hold beside it:
 * a list does not say that its agent answered it, and that is its owner's to settle.
 */
const owed = ['plan.ready', 'paths.reserved', 'checks.local', 'checks.required', 'step', 'review.spec', 'review.attack_tests', 'review.logic', 'review.threat', 'plan.archived', 'base.current'];
const rank = ({ name }: Piece) => owed.indexOf(owed.includes(name) ? name : 'step');
/** What a stall is about: all that its agent has to give and did not. */
const lacking = ({ evidence }: OrderRow) =>
  evidence.filter((piece) => piece.state === 'missing' && !isContested(piece)).sort((a, b) => rank(a) - rank(b));

const titles: Record<string, string> = {
  'plan.ready': 'Son plan n’arrive pas',
  'checks.local': 'Sa version n’est pas remise',
  'review.spec': 'Sa réponse au plan manque',
  'review.attack_tests': 'Des tests d’attaque manquent',
  'review.logic': 'La relecture attend sa réponse',
  'review.threat': 'La relecture attend sa réponse',
  'plan.archived': 'Son plan n’est pas archivé',
  'base.current': 'Sa branche n’est pas à jour',
};
/** How checks did not pass, the worst first. */
const refusals = [
  { state: 'failed', one: 'contrôle échoue encore', many: 'contrôles échouent encore', says: 'en échec' },
  { state: 'skipped', one: 'contrôle a été sauté', many: 'contrôles ont été sautés', says: 'sauté' },
  { state: 'missing', one: 'contrôle n’a pas tourné', many: 'contrôles n’ont pas tourné', says: 'pas lancé' },
] as const;
const refusedOf = ({ pr }: OrderRow) =>
  refusals
    .map((how) => ({ ...how, names: (pr?.checks ?? []).filter(({ state }) => state === how.state).map(({ name }) => name) }))
    .find(({ names }) => names.length);

function stalled(order: OrderRow, n: string): Cause {
  const name = lacking(order)[0]?.name;
  const says = (title: string) => cause('stalled', 'Bloqué', title);
  if (name === 'paths.reserved') return cause('reserved', 'Fichier réservé', 'Il lui faut un fichier réservé');
  if (!order.pr && name !== 'plan.ready') return says('Sa PR n’arrive pas');
  if (name === 'checks.required') {
    const checks = refusedOf(order);
    return says(checks ? counted(checks.names.length, checks.one, checks.many) : 'Ses contrôles ne passent pas');
  }
  if (name?.startsWith('step.')) return says(`${pieceName(name)} : rien n’est venu`);
  return says(titles[name] ?? `${capital(times(Number(n) || 1))} réveillé, sans rien de nouveau`);
}
function several(n: string, from: string) {
  const all = `${inWords(Number(n))} PR ouvertes`;
  return cause('several', capital(all), `${capital(all)} viennent de ${from}`, all);
}

/** How the daemon says what the page of an order takes apart: `orders/judge.rs`, `review.rs`, `drive.rs` and `orders.rs`. */
const woken = /^its agent was woken (?:once|(\d+) times) and brought nothing new: /;
const failed = /^the (\w+) review failed (\d+) times: (.+)\. Mend it, then `fleet order retry /s;
const moves = /^the change still moves after (\d+) (\w+) reviews\. /;
const folder = /^(\d+) open PRs come from its folder: (.+)\. Only #(\d+) carries the order\. /s;
const silent = /^no check ran on PR #\d+ and (.+) requires none, so nothing proves the change\. /s;
/** An older daemon names none of the PRs, and holds every order of a branch that has no rule. */
const older = { several: /^its branch has (\d+) open PRs: /, unruled: /^(.+) requires no status check, so nothing proves the change: / };

const causes: [RegExp, (order: OrderRow, ...values: string[]) => Cause][] = [
  [/^PR #\d+ is closed: /, () => cause('closed', 'PR fermée', 'Sa PR a été fermée sans être fusionnée', 'sa PR est fermée')],
  [folder, (_, n) => several(n, 'son dossier')],
  [older.several, (_, n) => several(n, 'sa branche')],
  [silent, () => cause('unchecked', 'Sans contrôle', 'Aucun contrôle n’a tourné')],
  [older.unruled, () => cause('unruled', 'Sans contrôle', 'Sa base n’exige aucun contrôle')],
  [moves, (_, n) => cause('moving', 'Bouge encore', `${capital(inWords(Number(n)))} relectures, et le changement bouge encore`, 'le changement bouge encore')],
  [failed, (_, __, n) => cause('unread', 'Relecture en panne', `La relecture n’a pas pu se faire, ${times(Number(n))}`, 'personne n’a pu relire')],
  [woken, stalled],
  [/^its thread is gone: /, () => cause('lost', 'Agent perdu', 'Son agent n’existe plus', 'son fil n’existe plus')],
  [/^its thread is resolved: /, () => cause('lost', 'Agent perdu', 'Le fil de son agent a été clos', 'son fil a été clos')],
  [/^its thread failed: /, () => cause('lost', 'Agent perdu', 'Son agent s’est arrêté sur un échec', 'arrêté sur un échec')],
  [/^its agent is blocked: /, () => ({ kind: 'terminal', word: 'Au terminal', title: 'Il attend dans son terminal', head: 'Attend au terminal' })],
  [/^Fleet is paused: /, () => ({ kind: 'paused', word: 'En pause', title: 'Fleet est en pause', head: 'Fleet est en pause' })],
  [slow, () => ({ kind: 'slow', word: 'Longue attente', title: 'GitHub n’a pas fini ses contrôles', head: 'Attend GitHub' })],
];
/** What the daemon says of it. The same words are the same hold. */
export const sentence = ({ hold, action }: OrderRow) => hold ?? action;
/** Its agent waits elsewhere, GitHub takes long, or all of Fleet is paused: nothing of the work itself is held. */
export const blocks = ({ kind }: Cause) => kind !== 'terminal' && kind !== 'paused' && kind !== 'slow';
export const waysOut = (n: number) => `${capital(n > 1 ? inWords(n) : 'une')} ${n > 1 ? 'façons' : 'façon'} de repartir`;

/** What holds an order whose owner has the next move, when they have nothing to answer, settle or merge. An agent that starts is not held. */
export function causeOf(order: OrderRow): Cause | undefined {
  const { held } = order;
  if (held && knownHoldKind(held.kind)) {
    switch (held.kind) {
      case 'closed':
        return cause('closed', 'PR fermée', 'Sa PR a été fermée sans être fusionnée', 'sa PR est fermée');
      case 'several':
        return several(String(held.count ?? (held.pulls?.length || 2)), 'son dossier');
      case 'unchecked':
        return cause('unchecked', 'Sans contrôle', 'Aucun contrôle n’a tourné');
      case 'moving': {
        const n = held.count ?? 1;
        return cause('moving', 'Bouge encore', `${capital(inWords(n))} relectures, et le changement bouge encore`, 'le changement bouge encore');
      }
      case 'unread':
        return cause('unread', 'Relecture en panne', `La relecture n’a pas pu se faire, ${times(held.count ?? 1)}`, 'personne n’a pu relire');
      case 'reserved':
        return cause('reserved', 'Fichier réservé', 'Il lui faut un fichier réservé');
      case 'stalled':
        return stalled(order, String(held.count ?? 1));
      case 'threadGone':
        return cause('lost', 'Agent perdu', 'Son agent n’existe plus', 'son fil n’existe plus');
      case 'threadResolved':
        return cause('lost', 'Agent perdu', 'Le fil de son agent a été clos', 'son fil a été clos');
      case 'threadFailed':
        return cause('lost', 'Agent perdu', 'Son agent s’est arrêté sur un échec', 'arrêté sur un échec');
      case 'terminal':
        return { kind: 'terminal', word: 'Au terminal', title: 'Il attend dans son terminal', head: 'Attend au terminal' };
      case 'paused':
        return { kind: 'paused', word: 'En pause', title: 'Fleet est en pause', head: 'Fleet est en pause' };
      case 'contested':
      case 'command':
        return undefined;
    }
  }
  const said = sentence(order);
  if (/^its agent is starting; /.test(said)) return;
  for (const [says, of] of causes) {
    const found = says.exec(said);
    if (found) return of(order, ...found.slice(1));
  }
  return cause('unknown', 'À débloquer', 'Fleet l’a arrêté, sans que cette fenêtre sache pourquoi', 'cette fenêtre ne sait pas pourquoi');
}

/** What the page of an order does for one way out. */
export type Does =
  /** Tells its agent something, then has it go on. */
  | { act: 'hint'; tip: string; says: string; proposes?: string }
  | { act: 'retry'; label: string; says: string }
  /** `alone`: the work goes on, and Fleet no more follows it. */
  | { act: 'abandon'; label: string; reason?: string; alone?: boolean }
  | { act: 'open'; label: string; url: string }
  | { act: 'jump' }
  | { act: 'start' }
  /** Reads the order again, once the command has run. */
  | { act: 'look' };
export interface Way {
  name: string;
  says?: string;
  /** Whole: it runs as it is copied. Empty until what it names is read. */
  command?: string;
  does?: Does;
}
export interface Proof {
  tone: 'destructive' | 'warning' | 'success';
  name: string;
  says: string;
}
export interface Hold {
  /** The file, the check or the PR that it is about. */
  place?: string;
  why: string;
  /** Word for word, what this window cannot say better. */
  quote?: string;
  proofs: Proof[];
  /** Who told it and when, with the page or the part of this one that has it. */
  seen: { says: string; url?: string; step?: StepPhase };
  /** What it went through before. */
  after?: string;
  ways: Way[];
}

/** What is known around an order, and what this window can do of it. */
export interface Around {
  /** Its agent, by its name. */
  by: string;
  host: string;
  /** An hour as a sentence says it: « à 09:48 », « hier, 09:48 ». */
  at: (ms: number) => string;
  /** When the order was read. */
  read: number;
  acts: boolean;
  /** Its agent can be written to. */
  writes: boolean;
  /** A new work can start. */
  starts: boolean;
  /** The terminal of its agent, when it has one, and whether this window shows it. */
  session?: string;
  jumps: boolean;
  phone: boolean;
}

/** Control characters, Unicode line separators and bidirectional marks that cannot be pasted safely into a terminal. */
const unsafeTerminal = /[\u0000-\u001F\u007F-\u009F\u061C\u200E\u200F\u2028\u2029\u202A-\u202E\u2066-\u2069]/;
const unsafeAll = new RegExp(unsafeTerminal.source, 'g');
const cantPaste = 'La commande ne peut pas être donnée\u00a0: ce nom contient des caractères qui ne peuvent pas être collés sans risque.';

/** Makes control and bidirectional characters visible so a name can be read without hiding them. */
export const visible = (text: string) =>
  text.replace(unsafeAll, (ch) => {
    if (ch === '\n') return '\\n';
    if (ch === '\r') return '\\r';
    if (ch === '\t') return '\\t';
    const code = ch.codePointAt(0)!;
    return code < 0x100 ? `\\x${code.toString(16).padStart(2, '0')}` : `\\u${code.toString(16).padStart(4, '0')}`;
  });

/** Any text as one word of a command, or `undefined` when it holds control or bidirectional characters unsafe to paste. */
export const quoted = (text: string): string | undefined =>
  unsafeTerminal.test(text) ? undefined : /^[\w./@%+=:,-]+$/.test(text) ? text : `'${text.replaceAll("'", `'\\''`)}'`;

interface Tool {
  name: string;
  /** The command that signs it in. */
  signs?: string;
}
/** The tools that review, by the names that Etabli's `run-reviewer` gives them. Pi signs in with a provider that nothing here names. */
const tools: Record<string, Tool> = { codex: { name: 'Codex', signs: 'codex login' }, claude: { name: 'Claude', signs: 'claude auth login' }, pi: { name: 'Pi' } };
/**
 * The words of the reviewer, from its own `REVIEWER_<KIND>:` line on. The owner's request stands before them in the
 * command line, and the report that it refused can follow: either can quote such a line.
 */
function reviewerWords(raw: string): string {
  const marks = /^REVIEWER_[A-Z]+:/;
  if (marks.test(raw)) return raw.trim();
  const lines = raw.split('\n');
  const tail = lines[0].includes('Command failed:') ? lines.slice(1) : lines;
  const started = tail.findIndex((line) => / started, deadline in \d+ s\s*$/.test(line));
  const said = tail.slice(started + 1);
  const marked = said.map((line) => marks.test(line));
  const at = started < 0 ? marked.lastIndexOf(true) : marked.indexOf(true);
  return (at < 0 ? tail : said.slice(at)).join('\n').trim();
}
/** What stopped the last review that failed, reading `REVIEWER_<KIND>:` before looking for any word. */
function trouble(rawReason: string, host: string, command?: string): { says: string; quote?: string; tool?: Tool; over?: 'signed out' | 'spent' | 'slow' } {
  const reason = reviewerWords(rawReason);
  if (!reason || reason === 'no reason given') return { says: 'personne n’a dit pourquoi.' };
  const [, kind, rest] = /^REVIEWER_([A-Z]+):\s*([\s\S]*)$/.exec(reason) ?? [];
  if (kind === 'TIMEOUT') {
    const [, slow, seconds] = /^(\w+) was stopped after (\d+) s/.exec(rest) ?? [];
    const tool = tools[slow ?? command ?? ''];
    if (tool && seconds) return { says: `${tool.name} n’avait pas fini au bout de ${inWords(Math.round(Number(seconds) / 60))} minutes.`, tool, over: 'slow' };
    return { says: tool ? `${tool.name} n’avait pas fini à temps :` : 'elle n’avait pas fini à temps :', quote: rest, ...(tool && { tool }), over: 'slow' };
  }
  if (kind === 'VOID') {
    const tool = tools[command ?? ''];
    return { says: tool ? `la réponse de ${tool.name} n’a pas pu être retenue :` : 'sa réponse n’a pas pu être retenue :', quote: rest, ...(tool && { tool }) };
  }
  if (kind === 'UNAVAILABLE') {
    const [, starts, ended] = /^(?:cannot start (\w+)|(\w+) ended with exit)/.exec(rest) ?? [];
    const tool = tools[starts ?? ended ?? command ?? ''];
    const quote = rest.replace(/^\w+ ended with exit \d+ and no answer: /, '');
    if (!tool) return { says: 'elle s’est arrêtée avec ces mots :', quote };
    if (starts) return { says: `${tool.name} ne s’est pas lancé sur ${host} :`, quote, tool };
    if (/\blog(?:ged)?[ -]?(?:in|out)\b|\bsign(?:ed)?[ -]?(?:in|out)\b|\bauth|unauthori[sz]ed|\b401\b|\bexpired\b|credential/i.test(quote))
      return { says: `${tool.name} n’était plus connecté sur ${host}.`, tool, over: 'signed out' };
    if (/usage limit|rate.?limit|\b429\b|quota/i.test(quote)) return { says: `${tool.name} avait atteint sa limite d’usage.`, tool, over: 'spent' };
    return { says: `${tool.name} s’est arrêté sans rien rendre, avec ces mots :`, quote, tool };
  }
  return { says: 'elle s’est arrêtée avec ces mots :', quote: rest ?? reason };
}

/** All that the page of an order says of what holds it. `full` is its own reading, which has the hours and the whys. */
export function holdOf(cause: Cause, order: OrderRow, full: FullOrder | undefined, around: Around): Hold {
  const { id, pr } = order;
  const { by, host, at, read, acts, writes, starts, session, jumps, phone } = around;
  const said = sentence(order);
  const agent = by === 'Son agent' ? 'son agent' : by;
  const repo = pr?.url.replace(/\/pull\/\d+$/, '');
  const facts = full?.facts ?? [];
  /** An order that was started again is judged by what came since. */
  const since = facts.slice(facts.map(({ kind }) => kind).lastIndexOf('retry') + 1);
  const seen = (who: string, kind?: string, axis?: string) =>
    `${who} ${at((kind && facts.filter((fact) => fact.kind === kind && (!axis || fact.axis === axis)).at(-1)?.at) || (order.waitsSince ?? read))}`;
  const github = (url?: string) => ({ says: seen('Lu sur GitHub', 'pull'), url });
  const review = (axis?: string) => ({ says: seen('Dit par la relecture', 'review_end', axis), step: 'reviewing' as const });
  /** The daemon adds it to its sentence: what it read of the PR can be over. */
  const unread = /; its PR was not read: (.+)$/s.exec(order.action)?.[1];
  const tells = (...sentences: (string | false | undefined)[]) =>
    [...sentences, unread && `Fleet n’a pas pu relire sa PR depuis : ${unread}.`].filter(Boolean).join(' ');

  const there = `Dans un terminal sur ${host} :`;
  const safeId = quoted(id);
  const typed = (name: string, command: string): Way => ({ name, says: there, command, does: { act: 'look' } });
  const cant = (name: string, note?: string): Way => ({ name, says: [note, cantPaste].filter(Boolean).join(' ') });
  const drops: Way = acts
    ? { name: 'Laisser tomber', says: pr ? 'La branche et la PR restent comme elles sont.' : 'Sa branche reste comme elle est.', does: { act: 'abandon', label: 'Abandonner…' } }
    : safeId ? typed('Laisser tomber', `fleet order abandon ${safeId} --reason 'Abandonné par moi'`) : cant('Laisser tomber');
  const again = (tip: string, says = 'Fleet relance son agent. Tu peux aller ailleurs.'): Way => {
    if (!acts) return safeId ? typed(`Relancer ${agent}`, `fleet order retry ${safeId}`) : cant(`Relancer ${agent}`);
    if (writes) return { name: 'Donner un indice et relancer', does: { act: 'hint', tip, says } };
    return { name: `Relancer ${agent}`, says: 'Fleet lui redit ce qui manque.', does: { act: 'retry', label: 'Relancer', says } };
  };
  const terminal = (name: string, then: string): Way | undefined => {
    if (!session) return;
    if (phone) return { name, says: `Son terminal s’ouvre sur ${host}, pas depuis un téléphone.` };
    if (jumps) return { name, says: `Ouvre son terminal sur ${host}. ${then}`, does: { act: 'jump' } };
    const safeSession = quoted(session);
    return safeSession ? typed(name, `fleet jump ${safeSession}`) : cant(name);
  };
  const opens = (name: string, says: string, label: string, url?: string): Way | undefined => (url ? { name, says, does: { act: 'open', label, url } } : undefined);
  const reads = opens('La relire toi-même', 'Lis le changement, puis fusionne-le sur GitHub s’il te va.', 'Ouvrir la PR', pr?.url);
  const some = (...ways: (Way | undefined)[]) => {
    const all = ways.filter((way) => !!way);
    return all.length ? all.slice(0, 3) : [drops];
  };

  const { held } = order;
  const knownHeld = held && knownHoldKind(held.kind) ? held : undefined;
  const lacks = lacking(order);
  const wakes = (knownHeld?.kind === 'stalled' ? knownHeld.count : undefined) ?? Number(woken.exec(said)?.[1] ?? 1);
  const waked = since.filter(({ kind }) => kind === 'wake').at(-1)?.at;
  const vain = `Fleet a réveillé ${agent}${wakes > 1 ? ` ${times(wakes)}${waked ? ', la dernière fois' : ''}` : ''}${waked ? ` ${at(waked)}` : ''}, et rien de nouveau n’est venu.`;
  const after = `après ${wakes > 1 ? `${inWords(wakes)} réveils` : 'un réveil'}`;

  switch (cause.kind) {
    case 'stalled': {
      const [first, ...rest] = pr ? lacks : lacks[0]?.name === 'plan.ready' ? [lacks[0]] : [];
      const checks = first?.name === 'checks.required' ? refusedOf(order) : undefined;
      const why = !checks && first?.why && first.why !== 'missing' && !['plan.ready', 'checks.local', 'plan.archived'].includes(first.name) ? first.why : '';
      const others = rest.filter(({ name }) => !['plan.archived', 'base.current'].includes(name)).map(({ name }) => small(pieceName(name)));
      const axis = /^review\.(logic|threat)$/.exec(first?.name ?? '')?.[1];
      return {
        place: checks?.names.length === 1 ? checks.names[0] : undefined,
        why: tells(say(why) !== why && `${say(why)}.`, vain, others.length > 0 && `Il manque aussi : ${list.format(others)}.`),
        proofs: checks && checks.names.length > 1 ? checks.names.map((name) => ({ tone: 'destructive', name, says: checks.says })) : [],
        seen: /^review\.(?!spec)/.test(first?.name ?? '') ? review(axis) : pr && (checks || first?.name === 'base.current') ? github(`${pr.url}/checks`) : { says: seen('Vu par Fleet', 'stalled') },
        after,
        ways: some(again('Dis-lui ce qu’il n’a pas vu. Sans indice, il reprend tel quel.'), terminal('Prendre la main', `Fleet reprend dès que ${agent} apporte du nouveau.`), drops),
      };
    }
    case 'reserved': {
      const [, legacyPath, legacyBase] = /^it changes ([\s\S]+), which no order may: put it back as it is on (\S+?)(?:\. |\.?$)/.exec(lacks[0]?.why ?? '') ?? [];
      const path = (knownHeld?.kind === 'reserved' ? knownHeld.file : undefined) ?? legacyPath;
      const base = (knownHeld?.kind === 'reserved' ? knownHeld.base : undefined) ?? legacyBase;
      const shownPath = path ? visible(path) : undefined;
      const safePath = path ? quoted(path) : undefined;
      const threatNote = 'Une relecture de sécurité s’ajoute alors à chaque version.';
      const allowWay: Way = !safeId || (path && !safePath)
        ? cant('Donner ton accord pour ce fichier', threatNote)
        : {
            ...typed(
              'Donner ton accord pour ce fichier',
              path && safePath ? `fleet order retry ${safeId} ${path.startsWith('-') ? `--allow=${safePath}` : `--allow ${safePath}`}` : '',
            ),
            says: `${threatNote} ${there}`,
          };
      return {
        place: shownPath,
        why: tells(`${by} l’a changé. Sans ton accord, ce fichier doit rester intact.`),
        proofs: [],
        seen: { says: seen('Vu par Fleet', 'stalled') },
        ways: some(
          allowWay,
          acts && writes
            ? {
                name: 'Faire sans',
                says: `${by} remet le fichier comme avant, et cherche autre chose.`,
                does: {
                  act: 'hint',
                  tip: 'Un texte de départ, à corriger si besoin.',
                  says: 'Fleet relance son agent. Tu peux aller ailleurs.',
                  proposes: shownPath && (base ? `Remets ${shownPath} comme il est sur ${base}, et trouve une solution qui n’y touche pas.` : `Remets ${shownPath} comme avant, et trouve une solution qui n’y touche pas.`),
                },
              }
            : again(''),
          acts
            ? { name: 'Continuer sans Fleet', says: 'Son agent, sa branche et sa PR restent. La relecture et la fusion sont alors à toi.', does: { act: 'abandon', label: 'Continuer sans Fleet…', alone: true, reason: shownPath && `Il lui faut ${shownPath}, qui est réservé.` } }
            : drops,
        ),
      };
    }
    case 'unread': {
      const legacy = knownHeld?.kind === 'unread' ? undefined : failed.exec(said);
      const axis = (knownHeld?.kind === 'unread' ? knownHeld.axis : undefined) ?? legacy?.[1] ?? 'logic';
      const n = (knownHeld?.kind === 'unread' ? knownHeld.count : undefined) ?? Number(legacy?.[2] ?? 1);
      const reason = (knownHeld?.kind === 'unread' ? knownHeld.reason : undefined) ?? legacy?.[3] ?? 'no reason given';
      const { says, quote, tool, over } = trouble(reason, host, knownHeld?.kind === 'unread' ? knownHeld.command : undefined);
      const ends = since.filter((fact) => fact.kind === 'review_end' && fact.axis === axis && fact.status === 'void').slice(-n);
      const later = [`review.${axis}`, 'review.attack_tests', 'plan.archived', 'base.current'];
      const label = 'Relancer la relecture';
      const retry = { act: 'retry', label, says: 'Fleet relance la relecture. Tu peux aller ailleurs.' } as const;
      const signs = over === 'signed out' ? tool!.signs : undefined;
      const first = {
        'signed out': `Reconnecte d’abord ${tool?.name}, dans un terminal sur ${host}.`,
        spent: `Quand la limite de ${tool?.name} est levée.`,
        slow: 'Elle a le même temps pour finir.',
        '': 'Une fois la cause réparée. Le même relecteur est demandé d’abord.',
      }[over ?? ''];
      return {
        place: pieceName(`review.${axis}`),
        why: tells(order.evidence.every((piece) => isGiven(piece) || later.includes(piece.name)) && 'Tout le reste est prêt.', `Au dernier essai, ${says}`),
        quote,
        proofs: ends.map((end, i) => ({ tone: 'destructive', name: `Essai ${i + 1}`, says: `sans résultat, ${at(end.at!)}` })),
        seen: { says: seen('Vu par Fleet', 'review_end', axis) },
        after: `après ${inWords(n)} essais`,
        ways: some(
          signs
            ? acts
              ? { name: `Reconnecter ${tool!.name}, puis relancer`, says: there, command: signs, does: retry }
              : safeId
                ? { name: `Reconnecter ${tool!.name}, puis relancer`, says: there, command: `${signs} && fleet order retry ${safeId}`, does: { act: 'look' } }
                : cant(`Reconnecter ${tool!.name}, puis relancer`)
            : acts ? { name: label, says: first, does: retry } : safeId ? typed(label, `fleet order retry ${safeId}`) : cant(label),
          reads,
          drops,
        ),
      };
    }
    case 'moving': {
      const legacy = knownHeld?.kind === 'moving' ? undefined : moves.exec(said);
      const n = (knownHeld?.kind === 'moving' ? knownHeld.count : undefined) ?? Number(legacy?.[1] ?? 1);
      const axis = (knownHeld?.kind === 'moving' ? knownHeld.axis : undefined) ?? legacy?.[2] ?? 'logic';
      const ends = facts.filter((fact) => fact.kind === 'review_end' && fact.axis === axis && fact.status === 'complete').slice(-n);
      const found = (blocking?: number) => (blocking === undefined ? 'rendue' : blocking ? objectionsOf(blocking) : 'rien de bloquant');
      return {
        place: pieceName(`review.${axis}`),
        why: tells('Chaque correction a demandé une relecture de plus. Fleet s’arrête là et te laisse choisir.'),
        proofs: ends.map((end, i) => ({ tone: end.blocking ? 'destructive' : 'success', name: `Relecture ${i + 1}`, says: `${found(end.blocking)}, ${at(end.at!)}` })),
        seen: review(axis),
        after: `après ${inWords(n)} relectures`,
        ways: some(again('Dis-lui où s’arrêter. Sans indice, la relecture reprend telle quelle.', 'Fleet relance la relecture. Tu peux aller ailleurs.'), reads, drops),
      };
    }
    case 'closed':
      return {
        place: pr ? `PR #${pr.number}` : undefined,
        why: tells('Fleet ne sait pas si c’est voulu, alors il attend. Ni son agent ni la relecture ne repartent d’ici là.'),
        proofs: [],
        seen: github(pr?.url),
        ways: some(opens('La rouvrir', 'Sur GitHub. Le travail reprend là où il en était.', 'Ouvrir la PR', pr?.url), drops),
      };
    case 'several': {
      const legacy = knownHeld?.kind === 'several' ? undefined : folder.exec(said);
      const own = legacy?.[3] ?? String(pr?.number ?? '');
      const all =
        knownHeld?.kind === 'several'
          ? (knownHeld.pulls ?? []).map(({ number, branch }) => ({ n: String(number), branch }))
          : [...(legacy?.[2] ?? '').matchAll(/#(\d+)(?: \(([^)]*)\))?/g)].map(([, n, branch]) => ({ n, branch }));
      const others = all.filter(({ n }) => n !== own);
      const one = others.length === 1 ? others[0].n : undefined;
      const open = repo && `${repo}/pulls`;
      return {
        why: tells(own && `Ce travail ne porte que la #${own}.`, `Fusionner ${one ? 'l’autre' : 'une autre'} le terminerait à sa place, sans ses contrôles ni sa relecture.`),
        proofs: all.map(({ n, branch }) => ({ tone: n === own ? 'success' : 'warning', name: `#${n}`, says: [branch, n === own ? 'la sienne' : 'à fermer'].filter(Boolean).join(', ') })),
        seen: github(open),
        ways: some(
          opens(one ? `Fermer la #${one}, sans la fusionner` : 'Fermer les autres, sans les fusionner', 'Le travail repart seul dès qu’il n’en reste qu’une.', one ? `Ouvrir la #${one}` : 'Voir les PR ouvertes', one ? `${repo}/pull/${one}` : open),
          starts ? { name: `Garder ce qu’${one ? 'elle contient' : 'elles contiennent'}`, says: 'Un nouveau travail le reprend, sur une branche que ce dossier n’a jamais eue.', does: { act: 'start' } } : drops,
        ),
      };
    }
    case 'unchecked': {
      const base = (knownHeld?.kind === 'unchecked' ? knownHeld.base : undefined) ?? silent.exec(said)?.[1] ?? 'sa base';
      return {
        place: pr ? `PR #${pr.number}` : undefined,
        why: tells(`${base} n’en demande aucun, et ${pr?.checks?.length ? 'tous ceux de la PR ont été sautés' : 'aucun n’a démarré sur sa branche'}. Rien ne prouve encore que le changement marche.`),
        proofs: [],
        seen: github(pr ? `${pr.url}/checks` : undefined),
        ways: some(
          opens('Sortir la PR du brouillon', 'Si elle y est, ses contrôles l’attendent peut-être.', 'Ouvrir la PR', pr?.url),
          opens('Lancer un contrôle à la main', 'Depuis GitHub, sur sa branche. Le travail repart seul dès qu’il répond.', 'Ouvrir les contrôles', repo && `${repo}/actions`),
        ),
      };
    }
    case 'unruled': {
      const [, base] = older.unruled.exec(said)!;
      return {
        place: base,
        why: tells('Rien ne prouve donc que le changement marche.'),
        proofs: [],
        seen: github(pr?.url),
        ways: some(opens('Exiger un contrôle', `Une règle de GitHub le demande avant chaque fusion dans ${base}.`, 'Ouvrir les règles', repo && `${repo}/settings/rules`), reads, drops),
      };
    }
    case 'lost': {
      const thread = knownHeld
        ? knownHeld.kind === 'threadFailed'
          ? order.threadId
          : undefined
        : /^its thread failed: `fleet thread resolve ([^`]+)`/.exec(said)?.[1];
      const safeThread = thread ? quoted(thread) : undefined;
      const frees = safeThread ? `fleet thread resolve ${safeThread}` : undefined;
      const unsafeThread = !!thread && !safeThread;
      const name = 'L’abandonner, puis recommencer';
      const freed = 'Son nom redevient libre pour un nouveau travail.';
      return {
        why: tells('Personne ne continue plus ce travail.'),
        proofs: [],
        seen: { says: seen('Vu par Fleet') },
        ways: some(
          acts
            ? {
                name,
                says: unsafeThread ? cantPaste : frees ? `${freed} Clos d’abord son fil, dans un terminal sur ${host} :` : freed,
                ...(frees && { command: frees }),
                does: { act: 'abandon', label: 'Abandonner…', reason: `${cause.title}.` },
              }
            : unsafeThread || !safeId
              ? cant(name)
              : typed(name, [frees, `fleet order abandon ${safeId} --reason 'Son agent est perdu'`].filter(Boolean).join(' && ')),
          reads && { ...reads, name: 'Finir sans lui' },
        ),
      };
    }
    case 'terminal':
      return {
        why: tells(`Fleet voit que ${agent} est arrêté, sans pouvoir lire ce qu’il demande. C’est le plus souvent une commande à permettre, ou un dossier à ouvrir.`),
        proofs: [],
        seen: { says: seen('Vu par Fleet') },
        ways: some(terminal('Lui répondre dans son terminal', 'Fleet reprend dès qu’il repart.'), drops),
      };
    case 'paused':
      return {
        why: tells('Tant que la pause dure, Fleet ne réveille pas son agent et ne lance pas de relecture.'),
        proofs: [],
        seen: { says: seen('Dit par Fleet') },
        ways: [typed('Reprendre Fleet', 'fleet resume')],
      };
    case 'slow': {
      const began = Date.parse(slow.exec(said)![1]);
      return {
        place: pr ? `PR #${pr.number}` : undefined,
        why: tells('La CI n’a pas fini sur son dernier commit, et son agent l’attend aussi.', !Number.isNaN(began) && `L’attente a commencé ${at(began)}.`),
        proofs: [],
        seen: github(pr ? `${pr.url}/checks` : undefined),
        ways: some(opens('Regarder ses contrôles', 'Sur GitHub. Le travail repart seul dès qu’ils finissent.', 'Ouvrir les contrôles', pr ? `${pr.url}/checks` : undefined)),
      };
    }
    default:
      return {
        why: tells('Voici ce qu’il en dit :'),
        quote: said,
        proofs: [],
        seen: { says: seen('Dit par Fleet') },
        ways: some(
          said.includes('`fleet order retry ') ? again('Dis-lui ce qui a changé. Sans indice, il reprend tel quel.') : undefined,
          safeId ? typed('Lire tout ce que Fleet en sait', `fleet order show ${safeId}`) : cant('Lire tout ce que Fleet en sait'),
          terminal('Voir son terminal', 'Ce qu’il attend y est peut-être.'),
          drops,
        ),
      };
  }
}
