export type Idea = { title: string; team: string; problem: string; criteria: string; scope: string };
export type Team = { key: string; state: string; project: string; token: string };
export type Entry = { id: string; identifier: string | null; title: string | null };
export type Mission = {
  id: string;
  identifier: string | null;
  managed: boolean;
  paused: boolean;
  abandoned: boolean;
  revision: number;
  creation: Idea | null;
  delivery: string;
  observed: string | null;
  status: string | null;
};
export type Ticket = {
  identifier: string;
  team: string;
  url: string;
  project: string;
  title: string;
  state: string;
  starts: number;
  stale: boolean;
  updated: string;
  note: string | null;
  moved: boolean;
  revision: number;
};
export type Plan = {
  revision: number;
  ticketRevision: number;
  start: number;
  branch: string;
  repo: string;
  destination: string | null;
  feedback: string | null;
  state: string;
  author: string | null;
  approved: string | null;
  fingerprint: string | null;
  content: {
    result: string;
    scope: string;
    risks: string;
    checks: string;
    unknowns: string;
    detail: string;
  } | null;
};
type Pr = { number: number; url: string; state: string };
type Worker = {
  thread: string;
  label: string | null;
  role: string;
  state: string | null;
  decision: string | null;
  pr: Pr | null;
};
export type View = {
  state: string;
  operation?: string;
  outcome?: string;
  missions?: Entry[];
  teams?: Team[];
  more?: boolean;
  mission?: Mission;
  ticket?: Ticket;
  stamp?: string;
  plan?: Plan;
  go?: { id: string; seen: string; text: string };
  history?: Plan[];
  workers?: Worker[];
  queued?: string[];
  prs?: Pr[];
};
export type TicketAction =
  'list' | 'teams' | 'detail' | 'operation' | 'import' | 'create' | 'check' | 'retry';
export type PlanAction = 'authorize' | 'propose' | 'modify' | 'approve' | 'pause' | 'resume' | 'abandon';
type Params = {
  epoch: string;
  operation?: string;
  id?: string;
  idea?: Idea;
  stamp?: string;
  feedback?: string;
  before?: number;
};
export type PlanningAPI = {
  ticket: [Params & { action: TicketAction }, View];
  plan: [Params & { action: PlanAction }, View];
};
const ticketId = /^[a-z][a-z0-9_]{0,31}-[1-9][0-9]{0,12}$/i;

/**
 * The first Linear ticket named in a message, under the rule the daemon applies to an import.
 * Inside a sentence a bare identifier must be in capitals, as Linear prints it.
 */
export function linearTicket(text: string): string | undefined {
  const words = text.split(/\s+/).filter(Boolean);
  for (const word of words) {
    const raw = word.replace(/^[(\[«"'“]+|[)\]»"'”.,;:!?…]+$/gu, '');
    const linked = raw.startsWith('https://linear.app/');
    const [workspace, kind, id] = raw.slice('https://linear.app/'.length).split(/[?#]/)[0].split('/');
    const found = linked ? (workspace && kind === 'issue' ? id : undefined) : raw;
    if (!found || !ticketId.test(found)) continue;
    if (linked || words.length === 1 || found === found.toUpperCase()) return found.toUpperCase();
  }
}

export const emptyIdea: Idea = { title: '', team: '', problem: '', criteria: '', scope: '' };
export function readLocal<T>(key: string): T | undefined {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : undefined;
  } catch {
    return undefined;
  }
}
export const phases: Record<string, string> = {
  waiting: 'En attente du tri',
  triaging: 'Analyse du ticket',
  shadowed: 'Projet en observation',
  asking: 'Décision attendue',
  trust: 'Accès au projet à confirmer',
  queued: 'En file',
  starting: 'Démarrage',
  started: 'En cours',
  stopping: 'Arrêt en cours',
  stopped: 'Arrêtée',
  done: 'Terminée',
  skipped: 'Écartée',
  failed: 'Échec',
  ready: 'À valider',
  preparing: 'Préparation du plan',
  interrupted: 'Préparation interrompue',
  approved: 'Validé',
  superseded: 'Remplacé',
  working: 'En activité',
  blocked: 'Attend une réponse',
  sleeping: 'En veille',
  resolved: 'Terminé',
  implementation: 'Développement',
  coordinator: 'Coordination',
  verification: 'Vérification',
  existing: 'Travail déjà engagé',
};
export const problems: Record<string, string> = {
  absent: 'Aucun ticket accessible sous cet identifiant.',
  unsupported: 'Ce ticket doit être attribué à ton compte, à faire et dans un projet actif.',
  changed: 'Le ticket ou le plan a changé. Recharge la mission avant de continuer.',
  unconfigured: 'La prise en charge de Linear est désactivée sur cette instance.',
  unavailable: 'Lecture de Linear indisponible. Réessaie plus tard.',
  notSent: 'Création non envoyée. Vérifie la connexion à Linear.',
  paused: 'Fleet ou la mission est en pause.',
};
