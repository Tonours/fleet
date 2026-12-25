import type { Ref } from 'react';
import type { Mission, Personal, Reading } from './desktop';

import { memberPull } from './agents';
import { identity } from './requests';
import { missionTitle } from './activity';
import { questionAlone, restOf, watchdog } from './question';
export { missionTitle, watchdog };

/** Find a personal PR linked to any member of a mission. */
export function linkedPr(mission: Mission, board: Reading): Personal | undefined {
  const pulls = new Set(mission.members.flatMap((member) => {
    const pull = memberPull(member);
    return pull ? [identity(pull)] : [];
  }));
  if (pulls.size !== 1) return undefined;
  return board.prs?.groups?.flatMap((g) => g.items).find((pr) => pulls.has(identity(pr)));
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

const facts = new Map([
  ['Answer question', 'Réponse attendue'],
  ['Checks failed', 'Contrôles en échec'],
  ['Awaiting review', 'En attente de relecture'],
  ['Ready to merge', 'Prête à fusionner'],
  ['Draft', 'Brouillon'],
  ['Conflicts with base', 'Conflits avec la branche de base'],
  ['Blocked by branch rules', 'Fusion bloquée par les règles de la branche'],
  ['Working', 'En cours'],
  ['Starting', 'Démarrage'],
  ['Queued', 'En file'],
  ['Done', 'Terminé'],
  ['Failed', 'En échec'],
  ['Stopped', 'Arrêté'],
  ['Approved', 'Approuvée'],
  ['No review required', 'Aucune relecture requise'],
  ['Changes requested', 'Modifications demandées'],
  ['Review required', 'Relecture requise'],
  ['Mergeable', 'Fusion possible'],
  ['Waiting', 'En attente'],
  ['no checks', 'Aucun contrôle'],
  ['blocked by branch rules', 'Fusion bloquée par les règles de la branche'],
]);

export function statusText(text: string) {
  return text
    .split(' · ')
    .map((part) => facts.get(part) ?? part.replace(/^Checks failed: /, 'Contrôles en échec · '))
    .join(' · ');
}

const kinds = new Map([
  ['fix', 'Correction'],
  ['feat', 'Fonctionnalité'],
  ['docs', 'Documentation'],
  ['chore', 'Maintenance'],
  ['refactor', 'Refactorisation'],
  ['test', 'Tests'],
  ['perf', 'Performance'],
  ['ci', 'CI'],
  ['build', 'Compilation'],
  ['style', 'Style'],
]);

export function pullHeading(text: string) {
  const match = /^([a-z]+)(?:\(([^()]+)\))?(!)?:\s+(.+)$/.exec(text);
  const kind = match && kinds.get(match[1]);
  if (!match || !kind) return { subject: text };
  const context = [kind, match[2], match[3] && 'Changement incompatible'].filter(Boolean).join(' · ');
  return { subject: match[4], context };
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

export function questionLabel(text: string) {
  const report = watchdog(text);
  return report ? report.title + ' · ' + missionTitle(report.slug) : text;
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
