/** A name on the screen: what opens a subject, or a line of a list. */
export interface Name {
  subject?: string;
  /** A line of a list, not a name inside a sentence. */
  row?: boolean;
}

/** The active pane when a key is pressed. */
export interface Place {
  /** In the order they are read. */
  names: readonly Name[];
  /** The name that has the focus, -1 without one. */
  focus: number;
  /** The words of the field that has the focus. */
  draft?: string;
  /** The subject that shows, or null when a list or conversation shows. */
  subject: string | null;
  /** « Tous les sujets », in their order. */
  every: readonly string[];
}

/** No key of this module closes a page, moves the conversation or its field. */
type Move =
  /** The focus goes to this name. */
  | { name: number }
  /** The page of the agent shows this subject instead, and Escape still goes back to what opened it. */
  | { subject: string };

function step({ names, focus }: Place, by: 1 | -1): Move | null {
  const next = focus < 0 ? (by > 0 ? 0 : names.length - 1) : focus + by;
  return next >= 0 && next < names.length ? { name: next } : null;
}

/** What a key does from here. Null leaves it to the page: it writes, or it scrolls. */
export function walk(key: string, place: Place): Move | null {
  const { names, focus, draft, subject, every } = place;
  if (draft) return null;
  switch (key) {
    case 'j':
    case 'k':
      return draft === undefined ? step(place, key === 'j' ? 1 : -1) : null;
    case 'ArrowDown':
    case 'ArrowUp': {
      const by = key === 'ArrowDown' ? 1 : -1;
      if (names[focus]?.row) return step(place, by);
      const at = subject !== null ? every.indexOf(subject) : -1;
      const next = at < 0 ? undefined : every[at + by];
      return next === undefined ? null : { subject: next };
    }
    default:
      return null;
  }
}
