import { useLayoutEffect, useRef, useState } from 'react';
import type { Personal, Scope } from './desktop';
import { exchange } from './dialogue';
import { stripBidi, type ChangedFile, type Checks } from './pull';

export type Discussion = {
  partial: boolean;
  items: { text: string; author: string | null; at: string | null; url: string | null }[];
};
export type PullDetail = {
  body: string;
  author: string;
  branch: string;
  baseBranch: string;
  changed: number;
  comments: Discussion;
  threads: {
    path: string;
    line: number | null;
    originalLine?: number | null;
    resolved: boolean | null;
    outdated: boolean | null;
    discussion: Discussion;
  }[];
  partial: boolean;
  checks: Checks;
};
export type CheckLog = {
  name: string;
  status: string;
  url: string | null;
  actions: boolean;
  step: string | null;
  failedSteps: string[];
  lines: string[];
  truncated: boolean;
};
type Detail = PullDetail;
type Page = {
  state: string;
  head?: string;
  base?: string;
  since?: string;
  rewritten?: boolean;
  total?: number;
  more?: boolean;
  truncated?: boolean;
  at?: string;
  detail?: Detail;
  files?: ChangedFile[];
  demo?: string | null;
  availability?: 'pending' | 'failed' | 'inactive' | null;
  log?: CheckLog;
};
export type PersonalRead = [
  {
    repo: string;
    number: number;
    head: string;
    epoch: string;
    base?: string;
    files?: number;
    demo?: boolean;
    check?: string;
    since?: string;
  },
  Page,
];

const noFiles: ChangedFile[] = [];

const cleanDiscussion = (discussion: Discussion): Discussion => ({
  ...discussion,
  items: discussion.items.map((row) => ({
    ...row,
    text: stripBidi(row.text),
    author: row.author == null ? null : stripBidi(row.author),
  })),
});

const cleanDetail = (detail: PullDetail): PullDetail => ({
  ...detail,
  body: stripBidi(detail.body),
  author: stripBidi(detail.author),
  branch: stripBidi(detail.branch),
  baseBranch: stripBidi(detail.baseBranch),
  comments: cleanDiscussion(detail.comments),
  threads: detail.threads.map((thread) => ({ ...thread, discussion: cleanDiscussion(thread.discussion) })),
  checks: {
    ...detail.checks,
    items: detail.checks.items.map((check) => ({
      ...check,
      rawName: check.name,
      name: stripBidi(check.name),
      status: stripBidi(check.status),
    })),
  },
});

/**
 * What GitHub says of a pull request at the commit the snapshot gives, read one part at a time.
 * Another commit drops what was read and the reply still on its way. A retargeted base needs fresh
 * detail even when the commit stays the same, so a part read on another one drops everything too.
 */
export function usePull(scope: Scope, pr: Pick<Personal, 'repo' | 'number' | 'head'>, paused = false) {
  const allowed = !!scope.board.desktop.personalDetail;
  const stale =
    !allowed || paused || scope.disabled || scope.board.sources.some((s) => s.name.toLowerCase() === 'github' && s.stale);
  const [page, setPage] = useState<Page>();
  const [files, list] = useState<ChangedFile[]>([]);
  const [fileTime, stamp] = useState('');
  const [demo, preview] = useState<Page>();
  const [busy, wait] = useState(false);
  const [problem, warn] = useState<'changed' | 'unavailable' | 'refused' | 'failed'>();
  const generation = useRef(0);
  const revision = useRef(pr.head);
  function replace(next?: Page) {
    setPage(next);
    list([]);
    stamp('');
    preview(undefined);
  }
  useLayoutEffect(() => {
    if (revision.current === pr.head) return;
    revision.current = pr.head;
    generation.current++;
    replace();
    warn(undefined);
    wait(false);
  }, [pr.head]);
  useLayoutEffect(() => {
    if (allowed) return;
    generation.current++;
    replace();
    warn(undefined);
    wait(false);
  }, [allowed]);
  /** A late reply about a newer commit must not replace the files that are still being read. */
  useLayoutEffect(() => {
    if (!paused) return;
    generation.current++;
    wait(false);
  }, [paused]);
  const detail = allowed && page?.head === pr.head ? page?.detail : undefined;
  /** With `keep`, a new detail leaves the files in place, unless their base or their number moved. */
  async function load(part: 'detail' | 'files' | 'demo', keep = false) {
    if (busy || !pr.head || stale) return;
    const started = generation.current;
    wait(true);
    try {
      const result = await exchange(scope, 'personal', {
        repo: pr.repo,
        number: pr.number,
        head: pr.head,
        epoch: scope.board.desktop.feed.cursor.epoch,
        ...(part === 'detail' ? {} : { base: page?.base }),
        ...(part === 'files' ? { files: files.length / 20 + 1 } : part === 'demo' ? { demo: true } : {}),
      });
      if (started !== generation.current) return;
      if (result.state === 'changed') {
        replace();
        warn(part === 'detail' ? 'changed' : undefined);
        return;
      }
      if (result.state === 'refused') {
        warn('refused');
        return;
      }
      if (result.state === 'unavailable') {
        warn('unavailable');
        return;
      }
      if (
        result.state !== 'ok' ||
        result.head !== pr.head ||
        !result.base ||
        !result.at ||
        (part !== 'detail' && page?.base !== result.base)
      )
        throw new Error();
      if (part === 'detail') {
        const next = result.detail;
        if (!next) throw new Error();
        const cleaned = { ...result, detail: cleanDetail(next) };
        if (keep && result.base === page?.base && next.changed === detail?.changed) setPage(cleaned);
        else replace(cleaned);
      } else if (part === 'files') {
        if (!result.files || !detail || result.files.length !== Math.min(20, detail.changed - files.length))
          throw new Error();
        list([...files, ...result.files]);
        stamp(result.at);
      } else preview(result);
      warn(undefined);
    } catch {
      if (started === generation.current) warn('failed');
    } finally {
      if (started === generation.current) wait(false);
    }
  }
  const valid = !!pr.head && /^[0-9a-f]{40}$/i.test(pr.head);
  const sameRevision = revision.current === pr.head;
  const matching = sameRevision && page?.head === pr.head;
  const currentPage = matching ? page : undefined;
  const currentDetail = currentPage?.detail;
  const currentFiles = matching ? files : noFiles;
  const currentFileTime = matching ? fileTime : '';
  const currentDemo = sameRevision && demo?.head === pr.head ? demo : undefined;
  const currentBusy = sameRevision ? busy : false;
  const currentProblem = sameRevision ? problem : undefined;
  /** True from the first frame, before the reading starts: what says so would move what is below it. */
  const unread = valid && !stale && !currentProblem && !currentBusy && !currentPage;
  return {
    page: currentPage,
    detail: currentDetail,
    files: currentFiles,
    fileTime: currentFileTime,
    demo: currentDemo,
    busy: currentBusy,
    stale,
    problem: currentProblem,
    valid,
    unread,
    load,
  };
}
