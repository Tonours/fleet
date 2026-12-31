import { kept } from './kept';

/**
 * The place along the top that a key leads to: `Alt` with a figure, 0 for the day. It is read by where the key is, with
 * or without Maj: a French keyboard writes its figures with it, and a Mac writes other signs with `Alt`.
 */
export function placeOfKey({ code, altKey, ctrlKey, metaKey }: Pick<KeyboardEvent, 'code' | 'altKey' | 'ctrlKey' | 'metaKey'>) {
  const figure = altKey && !ctrlKey && !metaKey && /^(?:Digit|Numpad)(\d)$/.exec(code);
  return figure ? Number(figure[1]) : undefined;
}

/** Speech input types letters: its users need to turn the one-key shortcuts off. */
export const { get: singleKeys, set: setSingleKeys, use: useSingleKeys } = kept('fleet:single-keys');
