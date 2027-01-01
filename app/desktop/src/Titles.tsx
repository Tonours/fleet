import type { Reading } from './desktop';
import { pullHeading, shortName } from './names';
import { stripBidi } from './pull';
import { questionAlone, watchdog } from './question';
export { watchdog };

export function PullTitle({ text, detail = false }: { text: string; detail?: boolean }) {
  const clean = stripBidi(text);
  const { subject, context } = pullHeading(clean);
  const heading = detail ? (
    <h2 className="m-0 text-2xl font-semibold tracking-tight text-foreground">{subject}</h2>
  ) : (
    <strong>{subject}</strong>
  );
  if (!context) return heading;
  const Wrapper = detail ? 'div' : 'span';
  return (
    <Wrapper className="block min-w-0" title={clean}>
      {heading}
      <span className="block text-xs font-normal tracking-normal text-muted-foreground">{context}</span>
    </Wrapper>
  );
}

/** One line for a question: what it asks, when one sentence says it. */
export function questionLabel(text: string, board: Reading) {
  const report = watchdog(text);
  return report ? report.title + ' · ' + shortName(report.slug, board) : (questionAlone(text)?.question ?? text);
}
