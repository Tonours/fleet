/**
 * The presses that ask for a reading somebody else does: an effect, or the regular reading of the board. Another one
 * can take the place of the one they asked for. They all wait for the first that ends.
 */
export function presses() {
  const waiting: (() => void)[] = [];
  return {
    get some() {
      return waiting.length > 0;
    },
    wait: () => new Promise<void>((done) => waiting.push(done)),
    end() {
      for (const done of waiting.splice(0)) done();
    },
  };
}
