// Cache names only. Drafts and receipts are always read from storage.
let keys: readonly string[] | undefined;
function invalidate() {
  keys = undefined;
}
if (typeof window !== 'undefined') window.addEventListener('storage', invalidate);

const none: readonly string[] = [];
/** None when this device refuses its storage. */
export function localKeys() {
  try {
    if (!keys || keys.length !== localStorage.length) keys = Object.keys(localStorage);
    return keys;
  } catch {
    return none;
  }
}

export const localStore = {
  setItem(key: string, value: string) {
    localStorage.setItem(key, value);
    invalidate();
  },
  removeItem(key: string) {
    localStorage.removeItem(key);
    invalidate();
  },
};

// Keep only the latest selection for each consumer. Never cache receipt values.
export function keySelection<T>(select: (names: readonly string[], prefix: string) => T) {
  let saved: { names: readonly string[]; prefix: string; value: T } | undefined;
  return (prefix: string) => {
    const names = localKeys();
    if (!saved || names !== saved.names || prefix !== saved.prefix)
      saved = { names, prefix, value: select(names, prefix) };
    return saved.value;
  };
}
