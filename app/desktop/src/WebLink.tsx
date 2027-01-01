import { Tooltip } from '@base-ui/react/tooltip';
import { invoke } from '@tauri-apps/api/core';
import { ArrowUpRight, CircleDot, GitPullRequest } from 'lucide-react';
import { createContext, useContext, useMemo, useState, type ReactNode } from 'react';
import { cn } from '#lib/utils';
import { describe, pullUrl, referenceIndex, textReferences, webUrl, type Reference } from './references';
import type { Reading } from './desktop';

const Snapshot = createContext(referenceIndex());

export function ReferenceScope({ board, children }: { board: Reading; children: ReactNode }) {
  // A late state carries its hour, which takes its date on another day.
  const index = useMemo(() => referenceIndex(board), [board, new Date().toDateString()]);
  return <Snapshot.Provider value={index}>{children}</Snapshot.Provider>;
}

function Preview({ item, caption }: { item: Reference; caption?: string }) {
  const Icon = item.kind === 'pull' ? GitPullRequest : CircleDot;
  const title = caption || item.title;
  return (
    <span className="flex min-w-0 items-start gap-2 text-left text-sm text-foreground">
      <span className="flex size-8 shrink-0 items-center justify-center rounded-sm bg-secondary">
        {item.kind === 'linear' ? (
          <svg aria-hidden viewBox="0 0 20 20" className="size-4 fill-current">
            <path d="M2 5.7a9 9 0 0 1 12.3 12.3ZM1.25 8l10.7 10.7a9 9 0 0 1-2.5.2L1.1 10.55A9 9 0 0 1 1.25 8ZM1.8 13.7l4.5 4.5a9 9 0 0 1-4.5-4.5Z" />
          </svg>
        ) : <Icon aria-hidden className="size-4" />}
      </span>
      <span className="min-w-0 flex-1 wrap-anywhere">
        <span className="block text-xs text-muted-foreground">
          {item.kind === 'linear' ? 'Linear' : 'GitHub'} · {item.label}
        </span>
        {title && <span className="block font-medium">{title}</span>}
        {item.status && <span className="block text-xs text-muted-foreground">{item.status}</span>}
      </span>
      <ArrowUpRight aria-hidden className="mt-0.5 size-3.5 shrink-0 text-muted-foreground" />
    </span>
  );
}

/** A destination in the scope of the snapshot, what opens it, and what to say when that fails. */
export function useWebLink(href?: string) {
  const index = useContext(Snapshot);
  const [failed, setFailed] = useState('');
  const item = href ? describe(href, index) : undefined;
  return {
    item,
    activate() {
      setFailed('');
      if (item) invoke('open_web_link', { url: item.url }).catch(() => setFailed(item.url));
    },
    failure: item && failed === item.url && (
      <span role="status" className="block text-xs text-destructive select-text wrap-anywhere">Ouverture impossible · {item.url}</span>
    ),
  };
}

// Keep the webview on Fleet. Only an explicit activation invokes the native HTTPS opener.
export function WebLink({ href, text, label, standalone = false, explicit = false, className }: {
  href?: string;
  text: string;
  /** Says where the link leads, in place of the host after its words. */
  label?: string;
  standalone?: boolean;
  explicit?: boolean;
  className?: string;
}) {
  const { item, activate, failure } = useWebLink(href);
  if (!item) {
    // Preserve the author's original destination even when the work scope makes it inert.
    const show = explicit && href && href !== text && webUrl(href);
    return <>{text}{show && <span className="text-sm text-muted-foreground"> ({href})</span>}</>;
  }
  const caption = text !== href && text !== item.url ? text : undefined;
  const card = standalone && item.kind !== 'web';
  const trigger = (
    <button
      type="button"
      data-part="web-link"
      role="link"
      aria-label={label}
      onClick={activate}
      className={cn(
        card
          ? 'my-1 inline-block w-[min(100%,24rem)] cursor-pointer rounded-xl border p-3 align-middle hover:bg-accent'
          : 'inline cursor-pointer rounded-sm text-left font-medium text-foreground underline decoration-muted-foreground/60 underline-offset-[3px] hover:decoration-current',
        className,
      )}
    >
      {card ? <Preview item={item} caption={caption} /> : caption ?? item.label}
      {item.kind === 'web' && caption && !label && (
        <span className="text-xs text-muted-foreground"> ↗ <bdi>{item.host}</bdi></span>
      )}
    </button>
  );
  return (
    <>
      {card ? trigger : (
        <Tooltip.Root>
          <Tooltip.Trigger delay={180} render={trigger} />
          <Tooltip.Portal>
            <Tooltip.Positioner sideOffset={7} className="z-50 max-w-[min(21rem,var(--available-width))]">
              <Tooltip.Popup role="tooltip" className="reference-preview rounded-xl bg-popover p-3 text-xs wrap-anywhere whitespace-normal shadow-overlay">
                {item.kind === 'web' ? <bdi>{item.url}</bdi> : <Preview item={item} />}
              </Tooltip.Popup>
            </Tooltip.Positioner>
          </Tooltip.Portal>
        </Tooltip.Root>
      )}
      {failure}
    </>
  );
}

export function PullLink({ repo, number, className }: { repo: string; number: number; className?: string }) {
  return <WebLink href={pullUrl(repo, number)} text={'#' + number} className={className} />;
}

export function References({ text, repo }: { text: string; repo?: string }) {
  const index = useContext(Snapshot);
  return textReferences(text, index, repo).map((part, i) =>
    typeof part === 'string' ? part : <WebLink key={i} href={part.url} text={part.text} />,
  );
}
