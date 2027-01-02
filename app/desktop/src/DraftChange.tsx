import { RefreshCw, X } from 'lucide-react';
import { useCallback, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { StatusLabel } from '#components/status-label';
import { Turning } from '#components/turning';
import { Button, useLate } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dated } from './board';
import type { Member, Scope } from './desktop';
import { composing, exchange } from './dialogue';
import {
  agentDraftOffer,
  draftBinding,
  draftCountLabel,
  draftFileBadge,
  draftFileNotice,
  draftLineTotals,
  draftProblemMessage,
  hasDraftPageDrift,
  interpretDraftChangeReply,
  isAgentDraftGone,
  isOrderDraftGone,
  MAX_DRAFT_FILES,
  mergeDraftPage,
  orderDraftOffer,
  syncDraftOpenRows,
  type DraftChangeFile,
  type DraftChangeOk,
  type DraftMode,
} from './draftChanges';
import type { OrderRow } from './factory';
import { phone, useMedia } from './media';
import { byFolder, figure, folderRow, showBidi, type ChangedFile, type Group } from './pull';
import { Fold, Name, ReadOnlyDiff } from './PullFiles';

type DraftProblem = {
  kind: 'refused' | 'gone' | 'unavailable' | 'error';
  offline?: boolean;
  error?: unknown;
};

function DraftSize({ additions, deletions, complete = true }: { additions: number; deletions: number; complete?: boolean }) {
  return (
    <span className="shrink-0 whitespace-nowrap tabular-nums">
      {!complete && 'au moins '}
      <span className="text-success">+{figure(additions)}</span>{' '}
      <span className="text-destructive">−{figure(deletions)}</span>
    </span>
  );
}

function asChangedFiles(files: readonly DraftChangeFile[]): ChangedFile[] {
  return files.map((file) => ({
    path: file.path,
    previousPath: file.previousPath ?? undefined,
    status: file.status,
    patch: file.patch,
    partial: file.partial,
  }));
}

function initialOpenRows(
  files: readonly DraftChangeFile[],
  total: number,
  opens: number,
): Map<string, boolean> {
  const rows = new Map<string, boolean>();
  if (opens <= 0) return rows;
  const groups = byFolder(asChangedFiles(files), total);
  const byPath = new Map(files.map((file) => [file.path, file]));
  const folders = groups.some(({ folder }) => folder !== undefined);
  const candidates = groups.flatMap((group) =>
    group.made
      ? []
      : group.files
          .filter((file) => {
            const raw = byPath.get(file.path);
            return !!raw && !raw.secret && !raw.binary && !raw.tooLarge && !!raw.patch;
          })
          .map((file) => ({ group, file })),
  );
  for (const { group, file } of candidates.slice(0, folders ? Math.min(opens, 1) : opens)) {
    if (folders) rows.set(folderRow(group), true);
    rows.set(file.path, true);
  }
  return rows;
}

/**
 * On-demand, read-only draft worktree viewer shared by order sheets and standalone agent pages.
 * Reuses the file row and diff primitives from `PullFiles`, never polls, never stores file text,
 * and exposes no read-marking, review judgement, merge or GitHub line-comment controls.
 */
export function DraftChange({
  scope,
  thread,
  mode,
  opens,
  gone = false,
  standalone = false,
  remote = false,
}: {
  scope: Scope;
  thread: string;
  mode: DraftMode;
  /** Number of diff files unfolded automatically when the draft opens. */
  opens: number;
  /** True when the already-read board/order shows the worktree or order is gone/closed. */
  gone?: boolean;
  /** True on an agent page where the draft is its own top-level block rather than inside `Change`. */
  standalone?: boolean;
  /** True when the work runs on another machine, whose silence has its own causes. */
  remote?: boolean;
}) {
  const headingId = useId();
  const rootRef = useRef<HTMLElement | null>(null);
  const hostFallbackRef = useRef<HTMLElement | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const setRoot = useCallback((el: HTMLElement | null) => {
    const prev = rootRef.current;
    rootRef.current = el;
    if (el) {
      hostFallbackRef.current =
        el.closest<HTMLElement>('[data-part=order-part]')?.querySelector<HTMLElement>('h2') ??
        el.closest<HTMLElement>('[data-part=sheet]')?.querySelector<HTMLElement>('h1') ??
        el.closest<HTMLElement>('[data-part=subject]') ??
        null;
      return;
    }
    if (prev?.contains(document.activeElement)) {
      const fallback = hostFallbackRef.current;
      queueMicrotask(() => {
        if (document.activeElement === document.body && fallback?.isConnected) {
          fallback.focus({ preventScroll: true });
        }
      });
    }
  }, []);
  const isTouch = useMedia(phone);
  const initialOpens = isTouch ? 0 : opens;
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const agentKey = `${scope.target}\0${thread}`;
  const binding = draftBinding(scope.target, epoch, thread);

  const [open, setOpen] = useState(false);
  const [data, setData] = useState<DraftChangeOk | null>(null);
  const [drifted, setDrifted] = useState(false);
  const [problem, setProblem] = useState<DraftProblem | null>(null);
  const [loading, setLoading] = useState<'open' | 'refresh' | 'more' | null>(null);
  const [chosen, setChosen] = useState<ReadonlyMap<string, boolean>>(() => new Map());

  const requestGen = useRef(0);
  const openRef = useRef(false);
  const dataRef = useRef<DraftChangeOk | null>(null);
  const loadingRef = useRef<'open' | 'refresh' | 'more' | null>(null);
  const agentKeyRef = useRef(agentKey);
  const bindingRef = useRef(binding);
  const disabledRef = useRef(scope.disabled);
  const goneRef = useRef(gone);
  const focusDriftRef = useRef(false);
  const pendingFocusRef = useRef<{ kind: 'row'; row: string; inPre: boolean } | { kind: 'heading' } | null>(null);
  const closeFallbackRef = useRef<HTMLElement | null>(null);
  const restoreOnCloseRef = useRef(false);
  const focusOnOpenRef = useRef(false);

  useLayoutEffect(() => {
    disabledRef.current = scope.disabled;
    goneRef.current = gone;
  }, [scope.disabled, gone]);

  useLayoutEffect(() => {
    openRef.current = open;
    dataRef.current = data;
    loadingRef.current = loading;
  }, [open, data, loading]);

  useLayoutEffect(() => {
    if (open) {
      if (focusOnOpenRef.current) {
        focusOnOpenRef.current = false;
        headingRef.current?.focus({ preventScroll: true });
      }
      return;
    }
    if (restoreOnCloseRef.current) {
      restoreOnCloseRef.current = false;
      const fallback = closeFallbackRef.current ?? hostFallbackRef.current;
      closeFallbackRef.current = null;
      (triggerRef.current ?? fallback)?.focus({ preventScroll: true });
    }
  }, [open]);

  useLayoutEffect(() => {
    if (!open || !gone) return;
    requestGen.current += 1;
    if (document.activeElement instanceof Element && rootRef.current?.contains(document.activeElement)) {
      pendingFocusRef.current = { kind: 'heading' };
    }
    setData(null);
    setDrifted(false);
    setLoading(null);
    setChosen(new Map());
    setProblem({ kind: 'gone' });
  }, [open, gone]);

  useLayoutEffect(() => {
    if (agentKeyRef.current !== agentKey) {
      const hadFocus = document.activeElement instanceof Element && !!rootRef.current?.contains(document.activeElement);
      agentKeyRef.current = agentKey;
      bindingRef.current = binding;
      requestGen.current += 1;
      openRef.current = false;
      pendingFocusRef.current = null;
      if (hadFocus) restoreOnCloseRef.current = true;
      setOpen(false);
      setData(null);
      setDrifted(false);
      setProblem(null);
      setLoading(null);
      setChosen(new Map());
      return;
    }
    if (bindingRef.current === binding) return;
    bindingRef.current = binding;
    requestGen.current += 1;
    if (loadingRef.current !== null) {
      setLoading(null);
      if (openRef.current && !dataRef.current) setProblem({ kind: 'unavailable' });
    }
  }, [agentKey, binding]);

  useLayoutEffect(() => {
    if (!drifted || !focusDriftRef.current) return;
    focusDriftRef.current = false;
    if (document.activeElement === document.body || !rootRef.current?.contains(document.activeElement)) {
      rootRef.current?.querySelector<HTMLElement>('[data-part=draft-drift-refresh]')?.focus({ preventScroll: true });
    }
  }, [drifted]);

  useLayoutEffect(() => {
    const target = pendingFocusRef.current;
    if (!target || !open) return;
    if (target.kind === 'row' && !data) return;
    pendingFocusRef.current = null;
    if (document.activeElement !== document.body && rootRef.current?.contains(document.activeElement)) return;
    if (target.kind === 'row') {
      const rowEl = rootRef.current?.querySelector<HTMLElement>(`[data-row="${CSS.escape(target.row)}"]`);
      const folderKey = target.row.includes('/') ? `${target.row.slice(0, target.row.lastIndexOf('/'))}/` : '';
      const folderEl =
        !rowEl && folderKey ? rootRef.current?.querySelector<HTMLElement>(`[data-row="${CSS.escape(folderKey)}"]`) : null;
      const nextEl =
        (target.inPre ? rowEl?.querySelector<HTMLElement>('pre') : null) ??
        rowEl?.querySelector<HTMLElement>('summary') ??
        folderEl?.querySelector<HTMLElement>('summary') ??
        headingRef.current;
      nextEl?.focus({ preventScroll: true });
    } else {
      headingRef.current?.focus({ preventScroll: true });
    }
  }, [open, data, chosen, problem]);

  const readPages = useCallback(
    async (kind: 'open' | 'refresh', pagesToRead: number) => {
      if (disabledRef.current) {
        setProblem({ kind: 'error', offline: true });
        setLoading(null);
        return;
      }
      const reqId = ++requestGen.current;
      const startedBinding = bindingRef.current;
      const stale = () =>
        reqId !== requestGen.current || bindingRef.current !== startedBinding || !openRef.current || goneRef.current;
      setLoading(kind);
      if (kind === 'open') {
        setProblem(null);
        setDrifted(false);
      }

      try {
        let combined: DraftChangeOk | null = null;
        let pageDrifted = false;
        for (let page = 1; page <= pagesToRead; page += 1) {
          const reply = await exchange(scope, 'agent-change', { epoch, thread, page });
          if (stale()) return;
          const interpreted = interpretDraftChangeReply(reply, page);
          if (interpreted.kind !== 'ok') {
            if (interpreted.kind === 'refused' || interpreted.kind === 'gone') {
              if (document.activeElement instanceof Element && rootRef.current?.contains(document.activeElement)) {
                pendingFocusRef.current = { kind: 'heading' };
              }
              setData(null);
              setDrifted(false);
              setChosen(new Map());
            }
            setProblem(interpreted);
            return;
          }
          if (!combined) {
            combined = interpreted.data;
            if (!combined.more && combined.files.length < combined.total && combined.files.length < MAX_DRAFT_FILES) {
              pageDrifted = true;
              break;
            }
          } else {
            if (hasDraftPageDrift(combined, interpreted.data)) {
              pageDrifted = true;
              break;
            }
            combined = {
              ...interpreted.data,
              partial: combined.partial || interpreted.data.partial,
              files: mergeDraftPage(combined.files, interpreted.data.files),
            };
          }
          if (!interpreted.data.more) break;
        }
        if (stale() || !combined) return;
        const hadData = dataRef.current !== null;
        const active = document.activeElement;
        if (active instanceof Element && rootRef.current?.contains(active)) {
          const rowEl = active.closest<HTMLElement>('[data-row]');
          if (rowEl?.dataset.row) {
            pendingFocusRef.current = {
              kind: 'row',
              row: rowEl.dataset.row,
              inPre: active.tagName === 'PRE' || !!active.closest('pre'),
            };
          } else if (active.closest('[data-part=draft-problem]') || active.closest('[data-part=draft-drifted]')) {
            pendingFocusRef.current = { kind: 'heading' };
          }
        }
        setData(combined);
        setDrifted(pageDrifted);
        if (kind === 'open' || !hadData) {
          setChosen(initialOpenRows(combined.files, combined.total, initialOpens));
        } else {
          setChosen((prev) => syncDraftOpenRows(prev, combined.files, combined.total));
        }
        setProblem(null);
      } catch (error) {
        if (stale()) return;
        setProblem({ kind: 'error', offline: disabledRef.current || error === 'offline', error });
      } finally {
        if (!stale()) setLoading(null);
      }
    },
    [epoch, initialOpens, scope, thread],
  );

  const loadMore = useCallback(async () => {
    if (!data || !data.more || drifted || goneRef.current || loading !== null || disabledRef.current) return;
    const nextPage = data.page + 1;
    const reqId = ++requestGen.current;
    const startedBinding = bindingRef.current;
    const stale = () =>
      reqId !== requestGen.current || bindingRef.current !== startedBinding || !openRef.current || goneRef.current;
    setLoading('more');
    try {
      const reply = await exchange(scope, 'agent-change', { epoch, thread, page: nextPage });
      if (stale()) return;
      const interpreted = interpretDraftChangeReply(reply, nextPage);
      if (interpreted.kind !== 'ok') {
        if (interpreted.kind === 'refused' || interpreted.kind === 'gone') {
          if (document.activeElement instanceof Element && rootRef.current?.contains(document.activeElement)) {
            pendingFocusRef.current = { kind: 'heading' };
          }
          setData(null);
          setDrifted(false);
          setChosen(new Map());
        }
        setProblem(interpreted);
        return;
      }
      if (hasDraftPageDrift(data, interpreted.data)) {
        focusDriftRef.current = !!document.activeElement?.closest('[data-part=draft-more]');
        setDrifted(true);
        setProblem(null);
        return;
      }
      const mergedFiles = mergeDraftPage(data.files, interpreted.data.files);
      if (
        document.activeElement?.closest('[data-part=draft-more]') &&
        (!interpreted.data.more || mergedFiles.length >= MAX_DRAFT_FILES)
      ) {
        const firstNew = interpreted.data.files[0]?.path;
        pendingFocusRef.current = firstNew ? { kind: 'row', row: firstNew, inPre: false } : { kind: 'heading' };
      }
      setData((current) =>
        current
          ? {
              ...interpreted.data,
              partial: current.partial || interpreted.data.partial,
              files: mergeDraftPage(current.files, interpreted.data.files),
            }
          : interpreted.data,
      );
      setDrifted(false);
      setProblem(null);
    } catch (error) {
      if (stale()) return;
      setProblem({ kind: 'error', offline: disabledRef.current || error === 'offline', error });
    } finally {
      if (!stale()) setLoading(null);
    }
  }, [data, drifted, epoch, loading, scope, thread]);

  const openDraft = () => {
    if (openRef.current) return;
    openRef.current = true;
    focusOnOpenRef.current = true;
    setOpen(true);
    setData(null);
    setDrifted(false);
    setProblem(null);
    setChosen(new Map());
    void readPages('open', 1);
  };

  const closeDraft = () => {
    closeFallbackRef.current =
      rootRef.current?.closest<HTMLElement>('[data-part=order-part]')?.querySelector<HTMLElement>('h2') ??
      rootRef.current?.closest<HTMLElement>('[data-part=sheet]')?.querySelector<HTMLElement>('h1') ??
      rootRef.current?.closest<HTMLElement>('[data-part=subject]') ??
      null;
    restoreOnCloseRef.current = true;
    requestGen.current += 1;
    openRef.current = false;
    pendingFocusRef.current = null;
    setOpen(false);
    setData(null);
    setDrifted(false);
    setProblem(null);
    setLoading(null);
    setChosen(new Map());
  };

  const refreshDraft = () => {
    if (gone || loading !== null || scope.disabled) return;
    void readPages('refresh', Math.max(1, data?.page ?? 1));
  };

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (!open || e.defaultPrevented || composing(e.nativeEvent)) return;
    if (e.key === 'Escape') {
      closeDraft();
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (!e.altKey && !e.ctrlKey && !e.metaKey && /^[ljkcb]$/i.test(e.key)) {
      e.preventDefault();
      e.stopPropagation();
    }
  };

  const files = data?.files ?? [];
  const byPath = useMemo(() => new Map(files.map((file) => [file.path, file])), [files]);
  const groups = useMemo(() => byFolder(asChangedFiles(files), data?.total ?? 0), [files, data?.total]);
  const openRows = useMemo(() => {
    const rows = new Set<string>();
    for (const [row, unfolded] of chosen) if (unfolded) rows.add(row);
    return rows;
  }, [chosen]);
  const fold = useCallback((rows: [string, boolean][]) => {
    setChosen((prev) => {
      const next = new Map(prev);
      for (const [row, unfolded] of rows) next.set(row, unfolded);
      return next;
    });
  }, []);

  const late = useLate(loading === 'open');
  const totals = useMemo(
    () => (data ? draftLineTotals(data.files, data.total, data.partial) : null),
    [data],
  );

  if (!open) {
    if (mode === 'none') return null;
    if (standalone) {
      return (
        <section
          ref={setRoot}
          aria-labelledby={headingId}
          data-part="draft-change"
          data-mode={mode}
          className="draft-change draft-standalone"
        >
          <div className="draft-offer">
            <h3 id={headingId} className="m-0 text-base font-semibold text-foreground">
              Brouillon
            </h3>
            <p className="m-0 text-sm text-muted-foreground">
              {mode === 'secondary'
                ? 'Changements locaux non publiés dans son dossier de travail.'
                : 'Changements en cours dans son dossier de travail, avant tout push.'}
            </p>
            <Button
              ref={triggerRef}
              variant={mode === 'secondary' ? 'ghost' : 'outline'}
              data-part="draft-open"
              className={cn('ml-auto shrink-0 phone:min-h-11', mode === 'secondary' && '-mr-2')}
              onClick={openDraft}
            >
              Voir le brouillon
            </Button>
          </div>
        </section>
      );
    }
    return (
      <section
        ref={setRoot}
        aria-label="Brouillon"
        data-part="draft-change"
        data-mode={mode}
        className={cn('draft-entry', mode === 'secondary' && 'draft-discreet')}
      >
        {mode === 'secondary' && (
          <span className="text-sm text-muted-foreground">Brouillon en cours sur sa machine</span>
        )}
        <Button
          ref={triggerRef}
          variant={mode === 'secondary' ? 'ghost' : 'outline'}
          data-part="draft-open"
          className={cn('w-fit phone:min-h-11', mode === 'secondary' && '-mx-2 text-sm text-muted-foreground hover:text-foreground')}
          onClick={openDraft}
        >
          Voir le brouillon
        </Button>
      </section>
    );
  }

  const renderFileRow = (group: Group) => (changed: ChangedFile) => {
    const file = byPath.get(changed.path);
    if (!file) return null;
    const { path } = file;
    const base = path.lastIndexOf('/') + 1;
    const inside = group.folder !== undefined;
    const badge = draftFileBadge(file);
    const notice = draftFileNotice(file);
    const canShowCounts =
      !file.secret &&
      !file.binary &&
      file.additions !== null &&
      file.deletions !== null &&
      (file.patch !== null || file.additions > 0 || file.deletions > 0);
    return (
      <Fold
        key={path}
        row={path}
        open={openRows.has(path)}
        fold={fold}
        inside={inside}
        targetPrefix="draft:"
        head={
          <>
            <Name folder={inside && !group.made ? undefined : showBidi(path.slice(0, base))} title={showBidi(path)}>
              {showBidi(path.slice(base))}
            </Name>
            {!file.secret && file.previousPath && (file.status === 'renamed' || file.status === 'copied') && (
              <span data-part="draft-previous-path" className="text-muted-foreground">
                depuis {showBidi(file.previousPath)}
              </span>
            )}
            {canShowCounts && <DraftSize additions={file.additions!} deletions={file.deletions!} />}
            {file.patch !== null && file.partial && !file.secret && !file.binary && !file.tooLarge && (
              <span>extrait</span>
            )}
          </>
        }
        state={
          <span className="ml-auto shrink-0 text-muted-foreground">
            {badge ?? (group.made && !inside ? 'écrit par un outil' : null)}
          </span>
        }
      >
        {!file.secret && !file.binary && !file.tooLarge && file.patch && (
          <ReadOnlyDiff path={path} patch={file.patch} />
        )}
        {notice && (
          <p data-part="draft-file-note" className={cn('m-0 px-(--inset) py-2 text-sm text-muted-foreground', (!file.patch || file.secret || file.binary || file.tooLarge) && 'border-t')}>
            {notice}
          </p>
        )}
      </Fold>
    );
  };

  return (
    <section
      ref={setRoot}
      aria-labelledby={headingId}
      data-part="draft-change"
      data-mode={mode}
      data-open=""
      onKeyDown={onKeyDown}
      className={cn('draft-change -mx-(--inset)', standalone && 'border-t')}
    >
      <div data-target="draft-head" className="draft-head">
        <div className="draft-title-row">
          <h3 ref={headingRef} id={headingId} tabIndex={-1} className="m-0 text-base font-semibold text-foreground outline-none">
            Brouillon
          </h3>
          {data?.uncommitted && (
            <span data-part="draft-uncommitted" className="draft-pill">
              pas encore commité
            </span>
          )}
          <div className="draft-actions">
            {!(gone || (!data && (problem?.kind === 'gone' || problem?.kind === 'refused'))) && (
              <Button
                variant="ghost"
                data-part="draft-refresh"
                aria-disabled={loading !== null || scope.disabled}
                during="Relecture…"
                className="phone:min-h-11"
                onClick={refreshDraft}
              >
                <RefreshCw aria-hidden className="size-3.5" />
                Relire
              </Button>
            )}
            <Button
              variant="ghost"
              data-part="draft-close"
              aria-label="Fermer le brouillon"
              className="-mr-2 phone:min-h-11"
              onClick={closeDraft}
            >
              <X aria-hidden className="size-4" />
              Fermer
            </Button>
          </div>
        </div>
        {data && (
          <div data-part="draft-meta" className="draft-meta">
            <span>{draftCountLabel(data.total, data.partial)}</span>
            {totals?.hasCounts && (
              <DraftSize additions={totals.additions} deletions={totals.deletions} complete={totals.complete} />
            )}
            <span className="tabular-nums">lu {dated('à', data.at, scope.board.at)}</span>
          </div>
        )}
        {data?.partial && (
          <StatusLabel as="p" tone="warning" data-part="draft-partial" className="m-0 text-sm">
            Liste partielle : certains fichiers ou extraits n’ont pas pu être lus.
          </StatusLabel>
        )}
        {problem && data && (
          <StatusLabel as="p" tone="warning" role="alert" data-part="draft-problem" className="m-0 text-sm">
            {draftProblemMessage(problem.kind, { ...problem, remote })}
          </StatusLabel>
        )}
      </div>

      {loading === 'open' && !data && !problem && (
        <p role="status" data-part="draft-loading" className="m-0 px-(--inset) pb-3 text-sm text-muted-foreground">
          <span className={cn('inline-flex items-center gap-2', late ? 'appear' : 'invisible')}>
            {late ? <Turning /> : <span aria-hidden className="inline-block size-3.5 shrink-0 phone:size-4" />}
            <span>Lecture du brouillon…</span>
          </span>
        </p>
      )}

      {problem && !data && (
        <div data-part="draft-problem" data-state={problem.kind} className="draft-problem">
          <p role="alert" className="m-0 text-sm text-muted-foreground">
            {draftProblemMessage(problem.kind, { ...problem, remote })}
          </p>
          <div className="draft-problem-acts">
            {(problem.kind === 'unavailable' || problem.kind === 'error') && (
              <Button
                variant="outline"
                aria-disabled={loading !== null || scope.disabled}
                className="phone:min-h-11"
                onClick={refreshDraft}
              >
                Relire
              </Button>
            )}
            <Button variant="ghost" className="phone:min-h-11" onClick={closeDraft}>
              Fermer le brouillon
            </Button>
          </div>
        </div>
      )}

      {data && data.files.length === 0 && !data.partial && (
        <p data-part="draft-empty" className="m-0 px-(--inset) pb-4 text-sm text-muted-foreground">
          Aucun changement dans le dossier de travail pour le moment.
        </p>
      )}

      {data && data.files.length > 0 && (
        <ul aria-label="Fichiers du brouillon" className="m-0 list-none border-b p-0">
          {groups.map((group) => {
            if (group.folder === undefined) return group.files.map(renderFileRow(group));
            const name = folderRow(group);
            const rawFiles = group.files.flatMap((file) => {
              const raw = byPath.get(file.path);
              return raw ? [raw] : [];
            });
            const groupTotals = draftLineTotals(rawFiles, rawFiles.length, false);
            return (
              <Fold
                key={name}
                row={name}
                open={openRows.has(name)}
                fold={fold}
                targetPrefix="draft:"
                head={
                  <>
                    <Name>{group.made ? 'Écrits par un outil' : showBidi(group.folder) || 'À la racine'}</Name>
                    <span>
                      {figure(group.files.length)} fichier{group.files.length > 1 && 's'}
                    </span>
                    {groupTotals.hasCounts && (
                      <DraftSize
                        additions={groupTotals.additions}
                        deletions={groupTotals.deletions}
                        complete={groupTotals.complete && !data.partial && data.files.length >= data.total}
                      />
                    )}
                  </>
                }
                state={group.made ? <span className="ml-auto shrink-0 text-muted-foreground">écrits par un outil</span> : null}
              >
                <ul className="m-0 list-none p-0">{group.files.map(renderFileRow(group))}</ul>
              </Fold>
            );
          })}
        </ul>
      )}

      {data && drifted && (
        <div data-part="draft-drifted" role="alert" className="flex flex-wrap items-center gap-3 px-(--inset) pt-3 pb-4">
          <StatusLabel as="p" tone="warning" className="m-0 text-sm">
            Le dossier de travail a changé entre deux pages. Relis le brouillon pour voir la liste à jour.
          </StatusLabel>
          <Button
            variant="outline"
            data-part="draft-drift-refresh"
            aria-disabled={loading !== null || scope.disabled}
            during="Relecture…"
            className="phone:min-h-11"
            onClick={refreshDraft}
          >
            Relire le brouillon
          </Button>
        </div>
      )}

      {data && !drifted && data.more && (
        <div className="flex flex-wrap items-center gap-3 px-(--inset) pt-3 pb-4">
          {data.files.length >= MAX_DRAFT_FILES ? (
            <p className="m-0 text-sm text-muted-foreground">Limite de 3 000 fichiers atteinte.</p>
          ) : (
            <>
              <Button
                variant="outline"
                data-part="draft-more"
                aria-disabled={loading !== null || scope.disabled}
                during="Lecture…"
                className="phone:min-h-11"
                onClick={() => void loadMore()}
              >
                Lire la suite
              </Button>
              <span className="text-sm text-muted-foreground tabular-nums">
                {figure(data.files.length)} fichiers sur {figure(data.total)}
              </span>
            </>
          )}
        </div>
      )}
    </section>
  );
}

/** Order sheet entry point for « Brouillon », keeping `Sheet.tsx` minimal. */
export function OrderDraftChange({
  scope,
  order,
  member,
  opens,
}: {
  scope: Scope;
  order: OrderRow;
  member?: Member;
  opens: number;
}) {
  const lastThreadRef = useRef<{ orderId: string; thread?: string }>({ orderId: order.id });
  if (lastThreadRef.current.orderId !== order.id) {
    lastThreadRef.current = { orderId: order.id };
  }
  const offer = orderDraftOffer(scope.board.desktop, order, member);
  const currentThread = offer?.thread ?? order.threadId ?? member?.id;
  if (currentThread) lastThreadRef.current.thread = currentThread;
  if (!scope.board.desktop.agentChange) return null;
  const thread = currentThread ?? lastThreadRef.current.thread;
  if (!thread) return null;
  return (
    <DraftChange
      scope={scope}
      thread={thread}
      mode={offer?.mode ?? 'none'}
      gone={isOrderDraftGone(order, member)}
      opens={opens}
    />
  );
}

/** Standalone agent page entry point for « Brouillon ». */
export function AgentDraftChange({
  scope,
  member,
  hasPull,
  opens,
}: {
  scope: Scope;
  member: Member;
  hasPull: boolean;
  opens: number;
}) {
  if (!scope.board.desktop.agentChange) return null;
  const offer = agentDraftOffer(scope.board.desktop, member, hasPull);
  return (
    <DraftChange
      scope={scope}
      thread={offer?.thread ?? member.id}
      mode={offer?.mode ?? 'none'}
      gone={isAgentDraftGone(member)}
      opens={opens}
      standalone
      remote={member.remote}
    />
  );
}
