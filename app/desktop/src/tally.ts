import type { BadgeTone } from '#components/status-label';
import type { Check, ResultView } from './proofs';

type Part = { text: string; tone: BadgeTone };

const count = (tone: BadgeTone, n: number, one: string, many = one): Part[] =>
  n ? [{ text: n + ' ' + (n > 1 ? many : one), tone }] : [];

/** The exact count of what was received, worst news included. The daemon lists at most 13 checks to repeat. */
export function parts(v: Pick<ResultView, 'current' | 'repeat'>): Part[] {
  const of = (result: Check['result']) => v.current.filter((p) => p.check.result === result).length;
  const again = v.repeat?.length ?? 0;
  const none: Part = { text: 'Aucun scénario vérifié sur cette révision', tone: 'muted' };
  return [
    ...(v.current.length ? [] : [none]),
    ...count('success', of('passed'), 'réussi', 'réussis'),
    ...count('destructive', of('failed'), 'en échec'),
    ...count('warning', of('blocked'), 'bloqué', 'bloqués'),
    ...count('muted', of('untested'), 'à vérifier'),
    ...(again > 12
      ? [{ text: 'plus de 12 à rejouer', tone: 'muted' } satisfies Part]
      : count('muted', again, 'à rejouer')),
  ];
}

/** The same count in one sentence. */
export const tally = (v: Pick<ResultView, 'current' | 'repeat'>) =>
  parts(v)
    .map((part) => part.text)
    .join(' · ');
