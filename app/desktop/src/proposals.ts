import type { Tone } from '#components/status-label';

export type ProposalStatus =
  | 'pending'
  | 'rejected'
  | 'expired'
  | 'approved'
  | 'executing'
  | 'done'
  | 'failed'
  | 'unknown';

/** One proposal as the daemon keeps it. Its id pins what it asks: the daemon never rewrites it. */
export interface Proposal {
  id: string;
  agent: string;
  project: string | null;
  tool: string;
  args: unknown;
  /** The words of the agent. Nobody checked them. */
  summary: string;
  preconditions: unknown[];
  status: ProposalStatus;
  createdAt: string;
  expiresAt: string;
  /** What came of a configuration just written: `restarting`, `reloaded`, `unchanged`, or why it is not in use. */
  restart?: string;
}

export const reasons = {
  wrong: 'Incorrecte',
  unneeded: 'Inutile',
  style: 'Forme à revoir',
  other: 'Autre raison',
};
export type RejectReason = keyof typeof reasons;

export type Verdict = { act: 'approve' } | { act: 'reject'; reason: RejectReason; note?: string };
export type ProposalAPI = { proposal: [{ id: string } & ({ act: 'read' } | Verdict), Proposal] };

const invisible =
  /([\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u2800]|(?! )\p{Zs})/u;

/** A text cut around what would not show. A line break shows by itself. */
export const pieces = (text: string) =>
  text
    .split(new RegExp(invisible, 'gu'))
    .filter(Boolean)
    .map((part) =>
      part !== '\n' && [...part].length === 1 && invisible.test(part)
        ? { text: `U+${part.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0')}`, named: true }
        : { text: part, named: false },
    );

const parses = (text: string) => {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
};

const shown = (value: unknown) => ({
  text: typeof value === 'string' ? value : JSON.stringify(value, null, 2),
  note:
    value === ''
      ? 'texte vide'
      : typeof value === 'string'
        ? [parses(value) && 'texte', / $/m.test(value) && 'espaces en fin de ligne'].filter(Boolean).join(', ')
        : undefined,
});

/**
 * Every argument, in its own order. A text that reads like another kind of value says it is one.
 * What is not a set of named arguments has no name, so it never reads as one.
 */
export function argumentsOf(args: unknown): { name?: string; text: string; note?: string }[] {
  if (args && typeof args === 'object' && !Array.isArray(args))
    return Object.entries(args).map(([name, value]) => ({
      // Quoted, a name shows the spaces and line breaks it holds.
      name: /^[\w.-]+$/.test(name) ? name : JSON.stringify(name),
      ...shown(value),
    }));
  const { text, note } = shown(args);
  return [{ text, note: ['valeur seule, sans nom d’argument', note].filter(Boolean).join(', ') }];
}

const effects: Record<string, string> = {
  'fleet.remember': 'Fleet garde cette ligne en mémoire.',
  'fleet.config': 'Fleet change ce fichier de configuration, puis la recharge ou redémarre pour l’appliquer.',
  'fleet.project': 'Fleet ajoute ce projet, puis recharge sa configuration ou redémarre pour l’appliquer.',
};
/** What the approval sets off, in the words of the owner. */
export const effectOf = (tool: string) =>
  effects[tool] ?? `Fleet exécute ${tool} avec ces arguments, si les conditions tiennent encore.`;

/** Only a restart takes the lists away with it. */
export const restarts = ({ restart }: Proposal) => restart === 'restarting';

/**
 * What became of a proposal after a verdict, read from what the daemon says of it.
 * Without the reply to the verdict itself, the proposal was read again: somebody else may have decided it.
 */
export function outcomeOf(
  act: Verdict['act'],
  { status, restart, tool }: Proposal,
  reply: 'given' | 'refused' | 'lost',
): { tone: Tone; text: string } {
  if (status === 'rejected' && act === 'reject' && reply !== 'given')
    return { tone: 'warning', text: 'Cette proposition est refusée. Rien ne confirme que ta raison a été gardée.' };
  if (status === 'pending' && reply === 'lost')
    return {
      tone: 'warning',
      text: 'Fleet n’a pas répondu, et la proposition attend encore. Recharge la liste avant de décider à nouveau.',
    };
  if (status === 'pending' && act === 'approve' && reply === 'refused')
    return {
      tone: 'warning',
      text: 'Fleet refuse de l’appliquer en l’état, et la proposition attend toujours. Si ce qu’elle modifie a changé depuis, l’agent doit la proposer à nouveau.',
    };
  if (status === 'rejected')
    return act === 'reject'
      ? { tone: 'success', text: 'Proposition refusée.' }
      : { tone: 'warning', text: 'Cette proposition avait déjà été refusée. Rien n’a été approuvé.' };
  if (status === 'expired')
    return { tone: 'warning', text: 'Cette proposition a expiré. Rien n’a été décidé.' };
  if (status === 'pending')
    return { tone: 'warning', text: 'Fleet n’a pas pris cette décision. La proposition attend toujours.' };
  if (act === 'reject')
    return { tone: 'warning', text: 'Cette proposition avait déjà été approuvée. Le refus n’a rien changé.' };
  if (status === 'failed') return { tone: 'destructive', text: 'Proposition approuvée, mais son action a échoué.' };
  if (status === 'unknown')
    return { tone: 'warning', text: 'Proposition approuvée. L’effet de son action reste à vérifier.' };
  if (status === 'approved')
    return { tone: 'success', text: 'Proposition approuvée. Son action attend que Fleet l’exécute.' };
  if (status !== 'done') return { tone: 'success', text: 'Proposition approuvée. Fleet exécute son action.' };
  if (restart === 'restarting')
    return { tone: 'success', text: 'Proposition approuvée. Fleet redémarre pour l’appliquer.' };
  if (restart && !['reloaded', 'unchanged'].includes(restart))
    return {
      tone: 'warning',
      text: `Proposition approuvée et écrite, mais Fleet ne l’utilise pas encore. Sa réponse : ${restart}`,
    };
  // Read again after a lost reply, the proposal no longer says whether its configuration is in use.
  if (!restart && ['fleet.config', 'fleet.project'].includes(tool))
    return {
      tone: 'warning',
      text: 'Proposition approuvée et écrite. Rien ne confirme encore que Fleet l’utilise.',
    };
  return { tone: 'success', text: 'Proposition approuvée et appliquée.' };
}
