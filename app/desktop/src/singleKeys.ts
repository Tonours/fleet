import { kept } from './kept';

/** Speech input types letters: its users need to turn the one-key shortcuts off. */
export const { get: singleKeys, set: setSingleKeys, use: useSingleKeys } = kept('fleet:single-keys');
