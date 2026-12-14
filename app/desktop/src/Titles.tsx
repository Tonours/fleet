import type { Ref } from 'react';

// Only change display strings. Routing, drafts and receipts keep their original keys.
export function missionTitle(name: string) {
  const match = /^([a-zA-Z][a-zA-Z0-9]{1,9}-\d+)-([a-z0-9]+(?:-[a-z0-9]+)*)$/.exec(name);
  if (!match) return name;
  const [, ticket, slug] = match;
  const words = slug.replaceAll('-', ' ');
  return words[0].toUpperCase() + words.slice(1) + ' · ' + ticket.toUpperCase();
}

const facts = new Map([
  ['Answer question', 'Réponse attendue'],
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
    .map((part) => facts.get(part) ?? part)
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
  const heading = detail ? <h2 className="text-2xl font-semibold">{subject}</h2> : <strong>{subject}</strong>;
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
  const review =
    /(?:^|[.!?]\s+)The agent reports it is done and waiting on an external re-review from @?([\w-]+)(?=,|\.$|$)/i.exec(
      reason,
    );
  return review
    ? {
        slug: report[1],
        title: 'Relecture externe en attente',
        body: 'L’agent indique avoir terminé. Il attend que ' + review[1] + ' relise ses modifications.',
      }
    : { slug: report[1], title: 'Activité de l’agent à vérifier', body: reason };
}

export function questionLabel(text: string) {
  const report = watchdog(text);
  return report ? report.title + ' · ' + missionTitle(report.slug) : text;
}

export const decisionTitle =
  'mt-3 mb-4 text-[clamp(1.625rem,2.1vw,2.5625rem)] leading-[1.18] font-semibold tracking-[-0.035em] text-balance';

export function QuestionHeading({
  text,
  heading,
  compact = false,
}: {
  text: string;
  heading?: Ref<HTMLHeadingElement>;
  compact?: boolean;
}) {
  const notice = watchdog(text);
  const full = text.trim();
  const long = full.length > 140 || full.includes('\n');
  const lead = full.match(/^[^.!?\n]{1,94}\?(?=\s)/)?.[0];
  const last = full.match(/(?:[.!][ \t]+|\n)([^.!?\n]{1,94}\?)$/)?.[1];
  const title = notice?.title ?? (long ? lead || last || 'Question de l’agent' : text);
  const context = lead ? full.slice(lead.length) : last ? full.slice(0, -last.length) : full;
  const body = notice?.body ?? (long ? context.trim() : '');
  return (
    <>
      <h1
        ref={heading}
        tabIndex={heading ? -1 : undefined}
        className={compact ? 'm-0 text-base/6 font-semibold text-foreground' : decisionTitle}
      >
        {title}
      </h1>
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
