import { saved } from './kept';

const store = saved<ReadonlySet<string>>(
  'fleet:files-read',
  (text) => new Set(text ? text.split(' ') : []),
  (versions) => [...versions].join(' ') || null,
);

/** The versions of files that the owner read on this device, the last one marked at the end. */
export const { get: filesRead, use: useFilesRead } = store;

/** Marks these versions as read, or as to read again. The oldest marks leave: a pull request has 3,000 files at most here. */
export function markRead(versions: string[], on: boolean) {
  const marks = new Set(store.get());
  for (const version of versions) {
    marks.delete(version);
    if (on) marks.add(version);
  }
  store.set(new Set([...marks].slice(-4000)));
}
