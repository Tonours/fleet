/**
 * The rows of a new reading, each one that says the same kept as it was. A reading that brings nothing gives the very
 * list that it had: nothing is drawn again for it, under the hand of an owner who writes.
 */
export function renewed<T>(previous: T[], next: T[], key: (row: T) => unknown): T[] {
  const known = new Map(previous.map((row) => [key(row), row]));
  const rows = next.map((row) => {
    const was = known.get(key(row));
    return was && (was === row || JSON.stringify(was) === JSON.stringify(row)) ? was : row;
  });
  return rows.length === previous.length && rows.every((row, i) => row === previous[i]) ? previous : rows;
}
