import { StatusLabel } from '#components/status-label';
import { cn } from '#lib/utils';
import { saved } from './kept';

type Draft<T> = ReturnType<typeof saved<T | null>>;
const drafts = new Map<string, Draft<unknown>>();

/**
 * What the owner wrote and has not sent, or null. This device keeps it under a key of `cachePrefix` that ends with
 * `:draft`: it outlives its page, a reload and a crash, and every view of it shows the same.
 */
export function draftAt<T>(key: string) {
  const known = drafts.get(key);
  if (known) return known as Draft<T>;
  const draft = saved<T | null>(key, (text) => text && JSON.parse(text), (value) => (value ? JSON.stringify(value) : null));
  drafts.set(key, draft as Draft<unknown>);
  return draft;
}

/** Beside a text that this device, full or closed, has refused to keep. */
export const Unkept = ({ className }: { className?: string }) => (
  <StatusLabel as="p" role="alert" tone="warning" className={cn('m-0', className)}>
    Le brouillon reste seulement dans cette fenêtre.
  </StatusLabel>
);
