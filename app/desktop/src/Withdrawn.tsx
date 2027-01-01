import { flushSync } from 'react-dom';
import { Undo } from '#components/undo';
import { correctionsOf } from './corrections';
import type { Scope } from './desktop';
import { leadTo } from './lead';
import type { Pull } from './proofs';

/** The way back to the correction that the owner has just withdrawn: its words, its number and its line. */
export function Withdrawn({ scope, pull, shown }: { scope: Scope; pull: Pull; shown: boolean }) {
  const desk = correctionsOf(scope, pull);
  const gone = desk.gone.use();
  return (
    <Undo
      done={
        gone && {
          of: gone.one.id,
          says: `Correction ${gone.one.n} retirée`,
          act: () => {
            flushSync(() => desk.write(gone.one, gone.words));
            leadTo(gone.one, pull);
          },
        }
      }
      over={() => desk.gone.set(undefined)}
      shown={shown}
    />
  );
}
