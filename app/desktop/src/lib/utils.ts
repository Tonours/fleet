import { clsx, type ClassValue } from 'clsx';
import { extendTailwindMerge } from 'tailwind-merge';

/** The sizes of the theme: without their names, one of them would be taken for a colour, and lost beside another. */
const twMerge = extendTailwindMerge({ extend: { theme: { text: ['fact', 'lead', 'title'] } } });

export const cn = (...inputs: ClassValue[]) => twMerge(clsx(inputs));
