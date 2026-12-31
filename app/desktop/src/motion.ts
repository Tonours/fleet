/** The times and the curves of `style.css`, for what a script moves. Nothing when the owner asked for stillness. */
export function moving() {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const style = getComputedStyle(document.documentElement);
  const read = (name: string) => style.getPropertyValue(`--${name}`).trim();
  return (time: 'leave' | 'settle', curve: 'in' | 'out') => {
    const length = read(time);
    return { duration: parseFloat(length) * (length.endsWith('ms') ? 1 : 1000), easing: read(curve) };
  };
}
