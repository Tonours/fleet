import { ArrowUpRight, ChevronRight } from 'lucide-react';
import { useCallback, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react';
import { CopyButton } from '#components/copy-button';
import { StatusLabel, StatusMark } from '#components/status-label';
import { Turning } from '#components/turning';
import { Button, useLate } from '#components/ui/button';
import { cn } from '#lib/utils';
import {
  checkLogKey,
  checkLogText,
  interpretCheckLogReply,
  resolveCheckLogLink,
  type CheckLogState,
  type CheckLogTarget,
} from './checkLogs';
import type { Scope } from './desktop';
import { composing, exchange } from './dialogue';
import { showBidi, stripBidi } from './pull';
import { useWebLink } from './WebLink';

export interface CheckLogNewer {
  label: string;
  act: () => void;
  disabled?: boolean;
}

const idle: CheckLogState = { kind: 'idle' };

function watchScroll(box: HTMLPreElement | null) {
  if (!box) return;
  box.scrollTop = box.scrollHeight;
  const read = () => {
    box.toggleAttribute('data-before', box.scrollLeft > 1);
    box.toggleAttribute('data-after', box.scrollWidth - box.clientWidth - box.scrollLeft > 1);
  };
  read();
  const resize = new ResizeObserver(read);
  resize.observe(box);
  if (box.firstElementChild) resize.observe(box.firstElementChild);
  box.addEventListener('scroll', read, { passive: true });
  return () => {
    resize.disconnect();
    box.removeEventListener('scroll', read);
  };
}

function DaemonLink({ url, name }: { url: string | null; name: string }) {
  const { item, activate, failure } = useWebLink(url ?? undefined);
  if (!item) return null;
  const label = item.host === 'github.com' ? 'Ouvrir sur GitHub' : `Ouvrir sur ${item.host}`;
  return (
    <>
      <span className="inline-flex max-w-full flex-wrap items-center gap-1">
        <Button variant="outline" role="link" onClick={activate}>
          {label}
          <ArrowUpRight aria-hidden className="size-3.5" />
        </Button>
        <CopyButton compact value={item.url} label={`Copier le lien de ${name}`} />
      </span>
      {failure}
    </>
  );
}

/** Untrusted log lines rendered as a single text node inside a horizontally scrollable monospace box. */
function LogCode({ lines, checkName }: { lines: readonly string[]; checkName: string }) {
  const text = checkLogText(lines);
  return (
    <div className="check-log-scroll">
      <pre
        ref={watchScroll}
        tabIndex={0}
        role="region"
        aria-label={`Journal de ${checkName}`}
        data-part="check-log-code"
        className="check-log-code"
      >
        <code>{text}</code>
      </pre>
    </div>
  );
}

/**
 * Expandable failed check row shared by `PersonalDetail` and `OrderFlow`: reads the bounded
 * log excerpt on demand once per head commit and run, keeps focus on the row button, and
 * renders untrusted log lines as plain text nodes only.
 */
export function FailedCheckRow({
  scope,
  target,
  name,
  status,
  url,
  sharedName = false,
  newer,
}: {
  scope: Scope;
  target: CheckLogTarget;
  name: string;
  status: string;
  url?: string | null;
  sharedName?: boolean;
  newer?: CheckLogNewer;
}) {
  const panelId = useId();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const { repo, number, head } = target;
  const key = checkLogKey({ target: scope.target, epoch }, target, name, url);
  const [open, setOpen] = useState(false);
  const [entry, setEntry] = useState<{ key: string; state: CheckLogState }>({ key, state: idle });
  const generation = useRef(0);
  const inFlight = useRef<string | null>(null);
  const lastKey = useRef(key);

  useLayoutEffect(() => {
    if (lastKey.current === key) return;
    lastKey.current = key;
    generation.current += 1;
    inFlight.current = null;
    setOpen(false);
    setEntry({ key, state: idle });
  }, [key]);

  const state = entry.key === key ? entry.state : idle;
  const late = useLate(state.kind === 'loading');
  const displayName = stripBidi(name) || showBidi(name);
  const { url: panelUrl, mismatch } = resolveCheckLogLink(state, url, sharedName);

  const fetchLog = useCallback(async () => {
    if (inFlight.current === key) return;
    if (scope.disabled) {
      setEntry({ key, state: { kind: 'unavailable', offline: true } });
      return;
    }
    const started = ++generation.current;
    inFlight.current = key;
    setEntry({ key, state: { kind: 'loading' } });
    try {
      const reply = await exchange(scope, 'personal', {
        repo,
        number,
        head,
        epoch,
        check: name,
      });
      if (started !== generation.current) return;
      setEntry({ key, state: interpretCheckLogReply(reply, { repo, number, head }) });
    } catch (error) {
      if (started !== generation.current) return;
      setEntry({
        key,
        state: error === 'refused' ? { kind: 'refused' } : { kind: 'unavailable', offline: scope.disabled },
      });
    } finally {
      if (started === generation.current && inFlight.current === key) {
        inFlight.current = null;
      }
    }
  }, [scope, repo, number, head, epoch, name, key]);

  function toggle() {
    if (open) {
      setOpen(false);
      return;
    }
    setOpen(true);
    if (state.kind === 'idle') void fetchLog();
  }

  function retry() {
    if (scope.disabled) return;
    triggerRef.current?.focus({ preventScroll: true });
    void fetchLog();
  }

  function onRowKeyDown(e: KeyboardEvent<HTMLLIElement>) {
    if (!open || e.key !== 'Escape' || e.defaultPrevented || composing(e.nativeEvent)) return;
    setOpen(false);
    triggerRef.current?.focus({ preventScroll: true });
    e.preventDefault();
    e.stopPropagation();
  }

  return (
    <li data-part="check-log-row" onKeyDown={onRowKeyDown}>
      <button
        ref={triggerRef}
        type="button"
        aria-expanded={open}
        aria-controls={panelId}
        data-part="check-log-trigger"
        className="check-log-trigger"
        onClick={toggle}
      >
        <StatusMark tone="destructive" />
        <span data-part="name">{displayName}</span>
        <span data-part="says">
          <span>{status}</span>
          <ChevronRight aria-hidden className="check-log-chevron size-3.5 shrink-0" />
        </span>
      </button>
      {open && (
        <div
          id={panelId}
          role="region"
          aria-label={`Journal du contrôle ${displayName}`}
          data-part="check-log-panel"
          data-state={state.kind}
          className="check-log-panel"
        >
          {mismatch === 'other' && (
            <StatusLabel as="p" tone="warning" data-part="check-log-mismatch" className="m-0 text-sm">
              Ce journal est celui d’un autre contrôle du même nom.
            </StatusLabel>
          )}
          {mismatch === 'ambiguous' && (
            <StatusLabel as="p" tone="warning" data-part="check-log-mismatch" className="m-0 text-sm">
              Plusieurs contrôles portent ce nom : ce journal peut être celui d’un autre.
            </StatusLabel>
          )}
          {state.kind === 'loading' && (
            <>
              <p role="status" data-part="check-log-loading" className="check-log-note">
                <span className={cn('inline-flex items-center gap-2', late ? 'appear' : 'invisible')}>
                  {late ? <Turning /> : <span aria-hidden className="inline-block size-3.5 shrink-0 phone:size-4" />}
                  <span>Lecture du journal…</span>
                </span>
              </p>
              <div className="check-log-acts empty:hidden">
                <DaemonLink url={panelUrl} name={displayName} />
              </div>
            </>
          )}
          {state.kind === 'ready' && (
            <>
              {state.log.step && (
                <p data-part="check-log-step" className="check-log-step">
                  <span>Étape en échec : </span>
                  <strong>{state.log.step}</strong>
                  {state.log.failedSteps.length > 1 && (
                    <span>
                      {' '}
                      (+{state.log.failedSteps.length - 1} autre{state.log.failedSteps.length > 2 ? 's' : ''})
                    </span>
                  )}
                </p>
              )}
              <LogCode lines={state.log.lines} checkName={displayName} />
              {state.log.truncated && (
                <p data-part="check-log-cut" className="check-log-cut">
                  Extrait coupé : seules les dernières lignes de l’étape sont affichées.
                </p>
              )}
              <div className="check-log-acts">
                <CopyButton value={checkLogText(state.log.lines)} label="Copier" inPlace />
                <DaemonLink url={panelUrl} name={displayName} />
              </div>
            </>
          )}
          {state.kind === 'no-actions' && (
            <>
              <p className="check-log-note">
                Ce contrôle ne vient pas de GitHub Actions : aucun journal n’est disponible ici.
              </p>
              <div className="check-log-acts empty:hidden">
                <DaemonLink url={panelUrl} name={displayName} />
              </div>
            </>
          )}
          {state.kind === 'empty' && (
            <>
              {state.log.step && (
                <p data-part="check-log-step" className="check-log-step">
                  <span>Étape en échec : </span>
                  <strong>{state.log.step}</strong>
                </p>
              )}
              <p className="check-log-note">
                {state.log.step
                  ? 'Aucune ligne de journal n’a été conservée pour cette étape.'
                  : 'Aucune ligne de journal n’a été conservée pour ce contrôle.'}
              </p>
              <div className="check-log-acts empty:hidden">
                <DaemonLink url={panelUrl} name={displayName} />
              </div>
            </>
          )}
          {state.kind === 'unavailable' && (
            <>
              <p role="alert" className="check-log-note">
                {scope.disabled
                  ? 'Fleet ne répond plus : impossible de lire le journal.'
                  : state.offline
                    ? 'Le journal n’a pas pu être lu pendant la coupure.'
                    : 'Journal indisponible : il a peut-être expiré ou GitHub est injoignable.'}
              </p>
              <div className="check-log-acts">
                <Button variant="outline" disabled={scope.disabled} onClick={retry}>
                  Réessayer
                </Button>
                <DaemonLink url={panelUrl} name={displayName} />
              </div>
            </>
          )}
          {state.kind === 'changed' && (
            <>
              <p role="status" className="check-log-note">
                La version a changé sur GitHub : ce journal n’est plus celui du dernier commit.
              </p>
              <div className="check-log-acts empty:hidden">
                {newer && (
                  <Button variant="outline" disabled={newer.disabled} onClick={newer.act}>
                    {newer.label}
                  </Button>
                )}
                <DaemonLink url={panelUrl} name={displayName} />
              </div>
            </>
          )}
          {state.kind === 'refused' && (
            <>
              <p role="status" className="check-log-note">
                Pas de journal à lire ici pour ce contrôle.
              </p>
              <div className="check-log-acts empty:hidden">
                <DaemonLink url={panelUrl} name={displayName} />
              </div>
            </>
          )}
        </div>
      )}
    </li>
  );
}
