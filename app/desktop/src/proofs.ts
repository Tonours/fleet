import type { Scope } from './desktop';
import { exchange } from './dialogue';

export type Pull = { repo: string; number: number };
export type ReviewResult = (pr: Pull) => void;
export type Check = {
  scenario: string;
  title: string;
  kind: 'ui' | 'api' | 'manual';
  result: 'passed' | 'failed' | 'blocked' | 'untested';
  steps: string;
  base?: string;
  data?: string;
  before?: string;
  after?: string;
  input?: string;
  output?: string;
  reason?: string;
};
type Media = { digest: string; bytes: number };
export type Proof = {
  id: number;
  head: string;
  check: Check;
  role: 'implementation' | 'verification' | 'owner';
  at: string;
  images?: [Media, Media];
  shared?: string;
  upload?: string;
  interrupted?: boolean;
};
export type Receipt = { state: string; operation: string; action: string; head: string; at: string };
export type ResultView = {
  state: string;
  head: string;
  seen: string;
  base: string;
  current: Proof[];
  history: Proof[];
  more: boolean;
  repeat: Pick<Check, 'scenario' | 'title' | 'steps'>[];
  visibility: string;
  held?: string;
  canCorrect: boolean;
  correction?: Receipt;
  publication?: Receipt;
};
export type Preview = {
  state: string;
  markdown?: string;
  reference?: string;
  preview: string;
  visibility: string;
};
export type Command = {
  action:
    'detail' | 'record' | 'prepare' | 'share' | 'preview' | 'publish' | 'correct' | 'operation' | 'release';
  operation?: string;
  head?: string;
  seen?: string;
  before?: number;
  check?: Check;
  images?: [string, string];
  request?: string;
  proof?: number;
  preview?: string;
  textOnly?: boolean;
};
type Side = 'before' | 'after';
type Chunk = { proof: number; side: Side; digest: string; offset: number };
type Target = Pull & { epoch: string };
export type ProofAPI = {
  proof: [Target & Command, ResultView & Preview & Receipt];
  'proof-file': [
    Target & Chunk & { action: 'file' },
    Chunk & { state: string; bytes: number; chunk: string },
  ];
};

export const visibility = (v: string) =>
  v === 'PUBLIC'
    ? 'Dépôt public · visible par tous'
    : v === 'PRIVATE'
      ? 'Dépôt privé · lecteurs du dépôt'
      : 'Dépôt interne · membres autorisés';

export const feedback: Record<string, string> = {
  unlinked: 'Cette PR n’est reliée à aucune mission. Les détails GitHub restent consultables sur la fiche de la PR.',
  ambiguous: 'Plusieurs missions revendiquent cette PR. Vérifie leurs liens avant de continuer.',
  changed: 'La révision, le texte ou les preuves ont changé. Relis le résultat avant de continuer.',
  conflict: 'La section gérée a été modifiée. Fleet a conservé le texte de la PR.',
  private: 'Un champ semble contenir des données privées ou un chemin local. Corrige-le avant publication.',
  unavailable: 'Impossible de vérifier cette PR sur GitHub.',
  mediaUnavailable: 'Impossible de vérifier les captures partagées. Réessaie ou prépare le texte seul.',
  closed: 'PR fermée · consultation seule.',
  paused: 'Mission en pause ou abandonnée · envoi suspendu.',
  unknown: 'Envoi à vérifier',
  released: 'Blocage levé. Prépare un nouvel aperçu avant publication.',
  uncertain: 'Délai dépassé. Vérifie l’opération avant toute autre tentative.',
  waiting: 'Correction enregistrée · en attente de réponse',
  answered: 'L’agent a répondu à la demande de correction.',
  unreachable: 'Le travailleur n’est plus disponible.',
  noWorker: 'Aucun travailleur unique disponible pour cette correction.',
  tooLong: 'La description et les vérifications dépassent 60 000 octets.',
  empty: 'Ajoute une observation avant publication.',
  full: 'Douze scénarios sont déjà enregistrés pour cette révision.',
  recorded: 'Observation enregistrée.',
  verified: 'Publication confirmée sur GitHub.',
  interrupted:
    'Transfert interrompu avant la création de la branche. Prépare le texte seul ou ajoute une nouvelle paire.',
  reserved: 'Un partage existe déjà pour cette paire.',
  rejected: 'Vérifie les champs et le format des captures.',
};
export const message = (state: string) =>
  feedback[state] ?? 'Lecture impossible. Réessaie.';

const CHUNK_BYTES = 48 * 1024;
const CHUNK_CONCURRENCY = 3;

export async function picture(scope: Scope, pr: Pull, p: Proof, side: Side, active: () => boolean) {
  const info = p.images![side === 'before' ? 0 : 1];
  if (!Number.isSafeInteger(info.bytes) || info.bytes < 1 || info.bytes > 300 * 1024) throw Error();
  const bytes = new Uint8Array(info.bytes);
  const count = Math.ceil(bytes.length / CHUNK_BYTES);
  const parts = new Array<string>(count);
  let next = 0;
  let failed = false;
  const worker = async () => {
    try {
      while (!failed) {
        const index = next++;
        if (index >= count) return;
        if (!active()) throw Error();
        const offset = index * CHUNK_BYTES;
        const res = await exchange(scope, 'proof-file', {
          repo: pr.repo,
          number: pr.number,
          action: 'file',
          epoch: scope.board.desktop.feed.cursor.epoch,
          proof: p.id,
          side,
          digest: info.digest,
          offset,
        });
        if (failed || !active()) throw Error();
        if (
          res.state !== 'ok' ||
          res.side !== side ||
          res.proof !== p.id ||
          res.offset !== offset ||
          res.digest !== info.digest ||
          res.bytes !== info.bytes
        )
          throw Error();
        const raw = atob(res.chunk);
        if (raw.length !== Math.min(CHUNK_BYTES, bytes.length - offset)) throw Error();
        for (let i = 0; i < raw.length; i++) bytes[offset + i] = raw.charCodeAt(i);
        parts[index] = raw;
      }
    } catch (error) {
      failed = true;
      throw error;
    }
  };
  await Promise.all(Array.from({ length: Math.min(CHUNK_CONCURRENCY, count) }, worker));
  if (!active()) throw Error();
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  if (Array.from(digest, (b) => b.toString(16).padStart(2, '0')).join('') !== info.digest) throw Error();
  return 'data:image/png;base64,' + btoa(parts.join(''));
}

export function asPng(file: File) {
  return new Promise<string>((resolve, reject) => {
    if (file.size > 300 * 1024 || file.type !== 'image/png') return reject(Error());
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(',')[1]);
    reader.onerror = () => reject(Error());
    reader.readAsDataURL(file);
  });
}
