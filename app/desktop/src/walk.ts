/** A name on the screen: what opens a subject, or a number, a decision, an activity, which show nothing beside. */
export interface Name {
  column: number;
  subject?: string;
  /** A line of a list, not a name inside a sentence. */
  row?: boolean;
}

/** The screen when a key is pressed. Columns count from 0, one page is column 0. */
export interface Place {
  columns: 1 | 2 | 3;
  /** The one that has the keyboard. */
  column: number;
  /** In the order they are read, column after column. */
  names: readonly Name[];
  /** The name that has the focus, -1 without one. */
  focus: number;
  /** The words of the field that has the focus. */
  draft?: string;
  /** The subject beside the conversation, or in its place on one page. Null while a list or nothing is there. */
  subject: string | null;
  /** The column of the name that opened it. */
  from?: number;
  /** The index in `names` of the name that opened it, when still visible. */
  opener?: number;
  /** « Tous les sujets », in their order. */
  every: readonly string[];
}

/** No key of this module closes a page, moves the conversation or its field. */
type Move =
  /** The focus goes to this name. The second column shows `beside` when there is one. */
  | { name: number; beside?: string }
  /** The page of the agent shows this subject instead, and Escape still goes back to what opened it. */
  | { subject: string }
  /** The focus goes to the title of this column. */
  | { column: number }
  /** In this subject. */
  | { enter: string };

function step({ columns, column, names, focus, subject, from, opener }: Place, by: 1 | -1): Move | null {
  const inList = column === 1 && names.some((name) => name.column === 1);
  const walked = [...names.keys()].filter((name) => (names[name].column === 1) === inList);
  const find = (test: (name: Name) => boolean) => walked.findIndex((name) => test(names[name]));
  let at = walked.indexOf(focus);
  if (at < 0 && column === 1 && subject !== null) {
    const exact =
      opener !== undefined &&
      names[opener]?.subject === subject &&
      (from === undefined || names[opener].column === from)
        ? walked.indexOf(opener)
        : -1;
    at = exact >= 0 ? exact : find((name) => name.subject === subject && (from === undefined || name.column === from));
  } else if (at < 0 && column === 2) {
    at = find((name) => name.column === 2) - (by > 0 ? 1 : 0);
  }
  const name = walked[at + by];
  if (name === undefined) return null;
  const beside = columns > 1 && !inList ? names[name].subject : undefined;
  return beside === undefined ? { name } : { name, beside };
}

/** What a key does from here. Null leaves it to the page: it writes, or it scrolls. */
export function walk(key: string, place: Place): Move | null {
  const { columns, column, names, focus, draft, subject, opener, every } = place;
  if (draft) return null;
  switch (key) {
    case 'j':
    case 'k':
      return draft === undefined ? step(place, key === 'j' ? 1 : -1) : null;
    case 'ArrowDown':
    case 'ArrowUp': {
      const by = key === 'ArrowDown' ? 1 : -1;
      if (names[focus]?.row) return step(place, by);
      const at = subject !== null && column === (columns === 1 ? 0 : 1) ? every.indexOf(subject) : -1;
      const next = at < 0 ? undefined : every[at + by];
      return next === undefined ? null : { subject: next };
    }
    case 'ArrowLeft':
    case 'ArrowRight': {
      const to = column + (key === 'ArrowRight' ? 1 : -1);
      if (to < 0 || to >= columns) return null;
      const met = to === 1 && column === 0 ? names[focus]?.subject : undefined;
      if (met !== undefined) return { enter: met };
      const remembered =
        opener !== undefined && names[opener]?.column === 0 && names[opener]?.subject === subject ? opener : -1;
      const name =
        to === 0 && subject !== null
          ? remembered >= 0
            ? remembered
            : names.findIndex((x) => x.column === 0 && x.subject === subject)
          : -1;
      return name < 0 ? { column: to } : { name };
    }
    default:
      return null;
  }
}
