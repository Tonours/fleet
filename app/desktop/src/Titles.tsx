import type { Ref } from 'react';
import { listedPull, memberPull, type Mission, type Personal, type Reading } from './desktop';

import { identity } from './requests';
import { missionTitle, pullHeading, shortName } from './names';
import { questionAlone, restOf, watchdog } from './question';
export { missionTitle, watchdog };

/** Find a personal PR linked to any member of a mission. */
export function linkedPr(mission: Mission, board: Reading): Personal | undefined {
  const pulls = mission.members.map(memberPull).filter((pull) => pull !== null);
  if (new Set(pulls.map(identity)).size !== 1) return undefined;
  return listedPull(pulls[0], board)?.row;
}

/**
 * Human-readable title for a mission. When the mission name is a raw branch/task slug
 * (e.g. `conflict-10283`, `forestadmin-10519-ci`) and a linked PR carries a full title,
 * promote the PR subject and keep the slug as a subtle subtitle.
 */
export function missionDisplay(mission: Mission, board: Reading) {
  const fallback = missionTitle(mission.name);
  const pr = linkedPr(mission, board);
  const project = mission.members[0]?.project;
  const rawSlug = !/\s/.test(mission.name.trim()) && /[-_]/.test(mission.name);
  if (pr && rawSlug) {
    const { subject } = pullHeading(pr.title);
    return {
      title: subject,
      subtitle: `#${pr.number} · ${fallback}`,
      pr,
      project,
    };
  }
  return {
    title: fallback,
    subtitle: pr ? `#${pr.number}` : undefined,
    pr,
    project,
  };
}

export function PullTitle({ text, detail = false }: { text: string; detail?: boolean }) {
  const { subject, context } = pullHeading(text);
  const heading = detail ? (
    <h2 className="m-0 text-2xl font-semibold tracking-tight text-foreground">{subject}</h2>
  ) : (
    <strong>{subject}</strong>
  );
  if (!context) return heading;
  const Wrapper = detail ? 'div' : 'span';
  return (
    <Wrapper className="block min-w-0" title={text}>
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

export const decisionTitle =
  'mt-3 mb-4 text-2xl font-semibold tracking-[-0.035em] text-balance';

export function QuestionHeading({
  text,
  heading,
  compact = false,
  as: Tag = 'h1',
}: {
  text: string;
  heading?: Ref<HTMLHeadingElement>;
  compact?: boolean;
  as?: 'h1' | 'h2';
}) {
  const notice = watchdog(text);
  const alone = questionAlone(text);
  const whole = text.trim();
  const short = whole.length <= 140 && !whole.includes('\n');
  const title = notice?.title ?? alone?.question ?? (short ? whole : 'Question de l’agent');
  const body = notice?.body ?? (alone ? restOf(alone) : short ? '' : whole);
  return (
    <>
      <Tag
        ref={heading}
        tabIndex={heading ? -1 : undefined}
        className={
          compact
            ? 'm-0 text-2xl font-semibold tracking-[-0.02em] whitespace-pre-wrap text-foreground'
            : decisionTitle
        }
      >
        {title}
      </Tag>
      {body && (
        <p className="mb-3 max-w-[65ch] text-base whitespace-pre-wrap text-foreground">{body}</p>
      )}
      {notice && (
        <details key={text} className="mb-5 text-sm text-muted-foreground">
          <summary className="cursor-pointer text-muted-foreground">Rapport technique</summary>
          <p className="mt-2 whitespace-pre-wrap wrap-anywhere">{text}</p>
        </details>
      )}
    </>
  );
}
