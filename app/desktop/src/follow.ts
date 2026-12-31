/**
 * The ref of a part of the window whose height `style.css` needs, under this name. Hidden it has none, and the last one
 * that showed counts.
 */
export const follow = (name: string) => (part: HTMLElement | null) => {
  if (!part) return;
  const sizes = new ResizeObserver(() => {
    const { height } = part.getBoundingClientRect();
    if (height) document.documentElement.style.setProperty(name, `${height}px`);
  });
  sizes.observe(part, { box: 'border-box' });
  return () => sizes.disconnect();
};
