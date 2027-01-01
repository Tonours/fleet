import { createContext } from 'react';

/** Visit counter of a kept sheet while active, or `-1` while hidden. Primitive so hidden sheets never redraw. */
export const SheetMount = createContext(0);
