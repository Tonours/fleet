import type { Reading } from '../src/desktop';
export function personal(board: Reading) {
  board.desktop.personalDetail = true;
  board.desktop.proofs = false;
  board.prs!.groups![0].items[0].head = 'a'.repeat(40);
}

export function personalPage(request: { head: string; files?: number; demo?: boolean }, now: number) {
  return {
    version: 1,
    state: 'ok',
    at: new Date(now).toISOString(),
    head: request.head,
    base: 'c'.repeat(40),
    ...(request.files
      ? { files: [{ path: 'icon.png', status: 'modified', partial: true, patch: null }] }
      : request.demo
        ? { demo: null }
        : {
            detail: {
              author: 'Alice',
              branch: 'fix',
              baseBranch: 'main',
              changed: 1,
              body: 'Les droits suivent le rôle.',
              checks: { partial: true, summary: null, items: [{ name: 'Build', status: 'SUCCESS' }] },
              comments: {
                partial: false,
                items: [
                  {
                    author: 'Pierre',
                    at: new Date(now).toISOString(),
                    text: 'Faut-il aussi masquer le raccourci ?',
                  },
                ],
              },
              threads: [
                {
                  path: 'menu.tsx',
                  line: null,
                  originalLine: 42,
                  resolved: true,
                  outdated: true,
                  discussion: { items: [], partial: false },
                },
              ],
              partial: false,
            },
          }),
  };
}
