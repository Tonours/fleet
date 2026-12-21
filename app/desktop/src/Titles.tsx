import type { Ref } from 'react';
import type { Mission, Personal, Reading } from './desktop';

import { memberPull } from './agents';
import { identity } from './requests';
import { missionTitle } from './activity';
export { missionTitle };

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
    <h2 className="m-0 text-2xl leading-tight font-semibold tracking-tight text-foreground">{subject}</h2>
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

// Match the daemon's envelope, not arbitrary mentions of the watchdog.
export function watchdog(text: string) {
  const report =
    /^Watchdog: ([^()\n]+) \(([^()\n]+)\) needs attention\. (.*) Inspect its task and current session before deciding how to continue\.$/s.exec(
      text,
    );
  if (!report) return;
  const reason = report[3];
  // The reason is free text. Only summarize the complete known observation.
  const review =
    /^(?:Both observations are identical(?: \(same fingerprint, same updatedAt, same screen\))?\. )?The agent reports it is done and waiting on an external re-review from @?([\w-]+)(?:, with no code left to write(?: and the pane idle, so there is no further progress and no running tool to justify a wait)?)?\.$/i.exec(
      reason,
    );
  return review
    ? {
        slug: report[1],
        title: 'Relecture externe en attente',
        body:
          'L’agent indique avoir terminé. Il attend une nouvelle relecture de la part de ' + review[1] + '.',
      }
    : { slug: report[1], title: 'Activité de l’agent à vérifier', body: reason };
}

export function questionLabel(text: string) {
  const report = watchdog(text);
  return report ? report.title + ' · ' + missionTitle(report.slug) : text;
}

export const decisionTitle =
  'mt-3 mb-4 text-[clamp(1.625rem,2.1cqw,2.5625rem)] leading-[1.18] font-semibold tracking-[-0.035em] text-balance';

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
  const full = text.trim();
  const long = full.length > 140 || full.includes('\n');
  const single = full.indexOf('?') === full.lastIndexOf('?');
  const lead = single && full.match(/^[^?\n]{1,94}\?(?=\s)/)?.[0];
  const last = single && full.match(/(?:^|\n)([^?\n]{1,94}\?)$/)?.[1];
  const question = lead || last;
  const standalone = question && !/^\s*(?:(?:\d+|[a-z])[.)]|\(\d+\)|[-*+•]|option \d+\s*:)\s/i.test(question);
  const title = notice?.title ?? (long ? (standalone ? question : 'Question de l’agent') : text);
  const context = standalone ? (lead ? full.slice(lead.length) : full.slice(0, -question.length)) : full;
  const body = notice?.body ?? (long ? context.trim() : '');
  return (
    <>
      <Tag
        ref={heading}
        tabIndex={heading ? -1 : undefined}
        className={
          compact
            ? 'm-0 text-[1.1875rem]/6 font-semibold tracking-[-0.025em] @max-[20rem]:text-base/6 whitespace-pre-wrap text-foreground'
            : decisionTitle
        }
      >
        {title}
      </Tag>
      {body && (
        <p className="mb-3 max-w-[65ch] text-[0.9375rem]/6 whitespace-pre-wrap text-foreground">{body}</p>
      )}
      {notice && (
        <details key={text} className="mb-5 text-sm text-muted-foreground">
          <summary className="cursor-pointer">Rapport technique</summary>
          <p className="mt-2 whitespace-pre-wrap wrap-anywhere">{text}</p>
        </details>
      )}
    </>
  );
}
