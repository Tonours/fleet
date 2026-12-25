import { useEffect } from 'react';
import type { Reading, Scope, Space } from './desktop';
import { localStore } from './localKeys';
import { identity } from './requests';

const places = ['personal', 'reviews'] as const;
type Place = (typeof places)[number];

/** What is marked for the owner in a space. Undefined when its last reading failed: it says nothing new. */
export function marked(board: Reading, place: Place): string[] | undefined {
  if (board.sources.some((source) => source.stale && source.name.toLowerCase() === 'github')) return;
  const rows =
    place === 'reviews'
      ? board.prs?.requests
      : board.prs?.groups?.flatMap((group) => group.items).filter((pr) => pr.forYou);
  return rows?.map(identity);
}

const key = (scope: Scope, place: Place) => `fleet:seen:${scope.target}:${place}`;

function seen(name: string): string[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(name) ?? '[]');
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
}

/** Whether a space holds something marked for the owner that was not there at their last visit, per source. */
export function useNews(scope: Scope, space: Space): Record<Place, boolean> {
  const { board, disabled } = scope;
  useEffect(() => {
    const place = places.find((id) => id === space);
    const rows = place && !disabled && marked(board, place);
    if (!rows) return;
    try {
      localStore.setItem(key(scope, place), JSON.stringify(rows));
    } catch {
      // Refused or full storage: the dot comes back, nothing is lost.
    }
  }, [scope.target, board, disabled, space]);
  const fresh = (place: Place) => {
    const rows = place !== space && !disabled && marked(board, place);
    if (!rows || !rows.length) return false;
    const known = seen(key(scope, place));
    return rows.some((id) => !known.includes(id));
  };
  return { personal: fresh('personal'), reviews: fresh('reviews') };
}
