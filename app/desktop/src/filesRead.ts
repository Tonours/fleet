import { saved } from './kept';

const store = saved<ReadonlySet<string>>(
  'fleet:files-read',
  (text) => new Set(text ? text.split(' ') : []),
  (versions) => [...versions].join(' ') || null,
);

/** The versions of files that the owner read on this device, the last one marked at the end. */
export const { get: filesRead, use: useFilesRead } = store;

/** What this window marked or put back, in this order, and this device did not keep. */
const unkept: [version: string, on: boolean][] = [];

/** Marks these versions as read, or as to read again. The oldest marks leave: a pull request has 3,000 files at most here. */
export function markRead(versions: string[], on: boolean) {
  for (const version of versions) unkept.push([version, on]);
  store.change((stored) => {
    const marks = new Set(stored);
    for (const [version, on] of unkept) {
      marks.delete(version);
      if (on) marks.add(version);
    }
    return new Set([...marks].slice(-4000));
  });
  if (!store.refused()) unkept.length = 0;
}
