import { localKeys, localStore } from './localKeys';
import { useState } from 'react';
import { operationId } from './dialogue';
import type { Command } from './proofs';

type Pending = {
  key: string;
  operation: string;
  head: string;
  action: string;
  slot?: string;
  editId?: string;
  absent?: boolean;
};

export function read<T>(key: string): T | undefined {
  try {
    return JSON.parse(localStorage.getItem(key) ?? 'null') ?? undefined;
  } catch {
    return undefined;
  }
}

// An absent receipt may still arrive. Keep it addressable even when the
// owner switches to a different check, upload or revision.
export function useProofReceipts(prefix: string) {
  const [pending, set] = useState(() => {
    try {
      return localKeys()
        .filter((key) => key.startsWith(prefix) && key.endsWith(':pending'))
        .flatMap((key) => read<Pending>(key) ?? []);
    } catch {
      return [];
    }
  });
  const draft = (head: string, slot: string) => prefix + head + ':' + slot + ':draft';
  function reserve(q: Command, head: string, editor?: { slot: string; editId?: string }): Pending {
    const key = [prefix + head, q.action, editor?.slot ?? q.proof ?? '', 'pending'].join(':');
    const old = pending.find((p) => p.key === key);
    const entry: Pending = {
      key,
      operation: old?.operation ?? operationId(),
      head,
      action: q.action,
      slot: editor?.slot,
      // After an absent lookup, a later receipt can still describe
      // the original submission. It cannot acknowledge subsequent edits.
      editId: old?.editId ?? editor?.editId,
    };
    localStore.setItem(key, JSON.stringify(entry));
    set((all) => [...all.filter((p) => p.key !== key), entry]);
    // Only the direct response checks this exact payload's digest.
    return { ...entry, editId: editor?.editId };
  }
  function settle(outcome: string, entry: Pending) {
    if (outcome === 'uncertain') return;
    if (outcome === 'absent') {
      set((all) => all.map((p) => (p.operation === entry.operation ? { ...p, absent: true } : p)));
      return;
    }
    if (read<Pending>(entry.key)?.operation === entry.operation) {
      localStore.removeItem(entry.key);
      if (entry.slot && ['recorded', 'waiting', 'answered', 'unreachable'].includes(outcome)) {
        const key = draft(entry.head, entry.slot);
        if (read<{ editId: string }>(key)?.editId === entry.editId) localStore.removeItem(key);
      }
    }
    set((all) => all.filter((p) => p.operation !== entry.operation));
  }
  return { pending, reserve, settle, draft, unresolved: pending.some((p) => !p.absent) };
}
