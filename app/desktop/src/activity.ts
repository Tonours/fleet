import type { Mission, WorkActivity, WorkResult } from './desktop';

// Only change display strings. Routing, drafts and receipts keep their original keys.
export function missionTitle(name: string) {
  const match = /^((?:prd|eng|[A-Z][A-Z0-9]{1,9})-\d+)-([a-z0-9]+(?:-[a-z0-9]+)*)$/.exec(name);
  if (!match) return name;
  const [, ticket, slug] = match;
  const words = slug.replaceAll('-', ' ');
  return words[0].toUpperCase() + words.slice(1) + ' · ' + ticket.toUpperCase();
}

export const kinds: Record<string, string> = {
  source: 'Mise à jour',
  dependency: 'Attente déclarée',
  session: 'Session',
  wake: 'Reprise',
  ci: 'Vérifications',
  question: 'Décision',
  event: 'Changement',
  relay: 'Relais',
  tick: 'Exécution',
};

function timestamp(result: WorkResult, now: number) {
  const at = result.completed ?? result.observed;
  return Number.isSafeInteger(at) &&
    Number.isSafeInteger(result.observed) &&
    at > 0 &&
    Number.isFinite(new Date(at).getTime()) &&
    at <= result.observed &&
    result.observed <= now
    ? at
    : undefined;
}

export function activeMissions(missions: Mission[], now: number) {
  return missions
    .flatMap((mission) => {
      const active = mission.members.filter(
        (m) => !['failed', 'resolved'].includes(m.state) && m.stage !== 'done',
      );
      if (!active.length) return [];

      // A worker can finish while its verification is still the latest result of the mission.
      let success: WorkResult | undefined;
      let latest = 0;
      for (const { success: result } of [mission, ...mission.members]) {
        if (!result) continue;
        const at = timestamp(result, now);
        if (at && at > latest) {
          latest = at;
          success = result;
        }
      }
      const minutes = latest ? Math.floor((now - latest) / 60000) : undefined;
      const phases = (['code', 'tests', 'review'] as const).filter((phase) =>
        active.some((m) => m.state === 'working' && m.work?.phase === phase),
      );
      const waiting = active.every(
        (m) => m.work?.phase === 'waiting' || ['blocked', 'sleeping'].includes(m.state),
      );
      const correction = active.find((m) => m.state === 'working' && m.work?.correction)?.work?.correction;
      return [
        { mission, active, success, lastSuccess: latest || undefined, minutes, phases, waiting, correction },
      ];
    })
    .sort(
      (a, b) =>
        Number(a.waiting) - Number(b.waiting) ||
        (a.lastSuccess ?? Infinity) - (b.lastSuccess ?? Infinity) ||
        a.mission.id.localeCompare(b.mission.id),
    );
}

export function waitingFor(mission: Mission, dep: WorkActivity['dependencies'][number]) {
  if (dep.kind === 'internal') return 'Attend une décision interne';
  if (dep.kind === 'owner') return 'Attend ta réponse';
  if (dep.kind === 'external') return 'Attend ' + dep.target;
  const target = mission.members.find((m) => m.id === dep.target);
  const name = target?.pane?.agent || (target ? missionTitle(target.slug) : dep.target);
  return dep.failed ? 'Échec de ' + name : 'Attend ' + name;
}
