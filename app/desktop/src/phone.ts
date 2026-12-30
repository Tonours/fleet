/** What Fleet runs on: null on a computer. A phone reads Fleet through the computer that it is paired with. */
export type Status = { paired: false } | { paired: true; name: string } | null;

/** The computer that this phone is paired with, known before the app is drawn. Undefined on a computer. */
export let host: string | undefined;

export function pairWith(name?: string) {
  host = name;
}

/** Anything else is a failure. A phone is never taken for a computer. */
export function statusOf(reply: unknown): Status {
  if (reply === null) return null;
  const { paired, name } = Object(reply) as { paired?: unknown; name?: unknown };
  if (paired === false) return { paired };
  if (paired === true && typeof name === 'string' && name) return { paired, name };
  throw 'invalid';
}
