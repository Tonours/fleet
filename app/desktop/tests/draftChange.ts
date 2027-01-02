import type { DraftChangeFile, DraftChangeReply } from '../src/draftChanges';

export interface DraftFixture {
  files: DraftChangeFile[];
  uncommitted?: boolean;
  partial?: boolean;
  base?: string;
  head?: string;
  at?: string;
  total?: number;
}

export type DraftBehavior =
  | DraftFixture
  | { state: 'refused' | 'gone' | 'unavailable' }
  | 'timeout'
  | 'offline'
  | 'invalid'
  | 'refused'
  | 'tooLarge'
  | ((query: { epoch: string; thread: string; page?: number }) => DraftChangeReply | string);

const defaultBase = 'a'.repeat(40);
const defaultHead = 'b'.repeat(40);

/** Helper constructing a valid `DraftChangeFile` for synthetic daemon scenarios. */
export function draftFile(path: string, over: Partial<DraftChangeFile> = {}): DraftChangeFile {
  const secret = over.secret ?? false;
  const binary = over.binary ?? false;
  const tooLarge = over.tooLarge ?? false;
  const noLines = secret || binary || tooLarge;
  return {
    path,
    previousPath: null,
    status: 'modified',
    additions: noLines ? null : 2,
    deletions: noLines ? null : 1,
    partial: false,
    patch: noLines ? null : '@@ -1,2 +1,3 @@\n const keep = true;\n-const oldValue = 1;\n+const nextValue = 2;\n+export { nextValue };',
    binary,
    tooLarge,
    secret,
    ...over,
  };
}

/** Simulated `desktop-agent-change` daemon peer with pagination and per-thread scenarios. */
export function draftChangePeer(clock: () => number) {
  const calls: { epoch: string; thread: string; page?: number }[] = [];
  const byThread = new Map<string, DraftBehavior>();
  const fallback: DraftFixture = {
    uncommitted: true,
    files: [
      draftFile('src/draft/example.ts', {
        status: 'untracked',
        additions: 3,
        deletions: 0,
        patch: '@@ -0,0 +1,3 @@\n+export function draftGreeting() {\n+  return "bonjour";\n+}',
      }),
      draftFile('src/draft/helper.ts'),
    ],
  };

  function handle(query: { epoch: string; thread: string; page?: number }): DraftChangeReply | string {
    calls.push(query);
    const page = query.page ?? 1;
    if (!query.thread || page < 1 || page > 150) return 'invalid';
    const behavior = byThread.get(query.thread) ?? fallback;
    if (typeof behavior === 'string') return behavior;
    if (typeof behavior === 'function') return behavior(query);
    if ('state' in behavior) return { version: 1, state: behavior.state };
    const total = Math.min(3000, behavior.total ?? behavior.files.length);
    const start = (page - 1) * 20;
    const slice = behavior.files.slice(start, start + 20);
    return {
      version: 1,
      state: 'ok',
      at: behavior.at ?? new Date(clock()).toISOString(),
      base: behavior.base ?? defaultBase,
      head: behavior.head ?? defaultHead,
      uncommitted: behavior.uncommitted ?? false,
      page,
      total,
      more: start + slice.length < total && start + 20 < behavior.files.length,
      partial: behavior.partial ?? false,
      files: slice,
    };
  }

  return { calls, byThread, fallback, handle };
}
