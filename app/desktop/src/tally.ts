import type { Check, ResultView } from './proofs';

const count = (n: number, one: string, many = one) => (n ? [n + ' ' + (n > 1 ? many : one)] : []);

/** The exact count of what was received, worst news included. The daemon lists at most 13 checks to repeat. */
export function tally(v: Pick<ResultView, 'current' | 'repeat'>) {
  const of = (result: Check['result']) => v.current.filter((p) => p.check.result === result).length;
  const again = v.repeat?.length ?? 0;
  return [
    ...(v.current.length ? [] : ['Aucun scénario vérifié sur cette révision']),
    ...count(of('passed'), 'réussi', 'réussis'),
    ...count(of('failed'), 'en échec'),
    ...count(of('blocked'), 'bloqué', 'bloqués'),
    ...count(of('untested'), 'à vérifier'),
    ...(again > 12 ? ['plus de 12 à rejouer'] : count(again, 'à rejouer')),
  ].join(' · ');
}
