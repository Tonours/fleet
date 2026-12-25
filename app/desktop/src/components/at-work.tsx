import { exactSubjectKey, type ObservedAgent } from '../agents';
import { phone, useMedia } from '../media';
import { capital } from '../names';
import { inWords } from '../waiting';
import { Door, joined } from './request';

/** Who works, when nothing waits for the owner. Too many for one line are counted: the number opens them, and only them. */
export function AtWork({
  agents,
  open,
  list,
}: {
  agents: readonly ObservedAgent[];
  open: (agent: ObservedAgent) => void;
  /** Opens the ones that are counted. */
  list: (agents: readonly ObservedAgent[]) => void;
}) {
  const most = useMedia(phone) ? 2 : 3;
  /** In the catalogue two agents never have the same name in one project, but two names can read the same once cleaned. */
  const listed = ({ name, project }: ObservedAgent) =>
    agents.filter((one) => one.source === 'catalogue' && one.name === name && one.project === project).length;
  /**
   * Two of one name are two, unless one agent is read twice: in two missions, or in a mission and in the catalogue.
   * A pane outside the missions is always its own.
   */
  const same = (one: ObservedAgent, other: ObservedAgent) =>
    one === other ||
    (one.thread && other.thread
      ? one.exactRef && other.exactRef
        ? exactSubjectKey(one.exactRef) === exactSubjectKey(other.exactRef)
        : !one.exactRef &&
          !other.exactRef &&
          one.thread.member === other.thread.member &&
          one.thread.generation !== null &&
          one.thread.generation === other.thread.generation
      : [one.source, other.source].sort().join() === 'catalogue,member' &&
        one.name === other.name && one.project === other.project && listed(one) < 2);
  const each = agents.filter((agent, i) => i === agents.findIndex((other) => same(agent, other)));
  /** What tells it from the others of its name: its project, or its number when they share that too. */
  const mark = (agent: ObservedAgent) => {
    const alike = each.filter((other) => other !== agent && other.name === agent.name);
    if (!alike.length) return '';
    const { project, discriminator, sourceLabel } = agent;
    return ` · ${(alike.some((other) => other.project === project) ? discriminator : project) ?? sourceLabel}`;
  };
  const all = each.length <= most;
  const names = joined(
    each.slice(0, all ? most : most - 1).map((agent) => (
      <Door
        key={agent.key}
        open={() => open(agent)}
        subject={agent.exactRef ? exactSubjectKey(agent.exactRef) : undefined}
        title={agent.fullName ?? undefined}
      >
        {agent.name}
        {mark(agent)}
      </Door>
    )),
  );
  return (
    <p data-part="at-work" className="m-0 min-w-0">
      {all ? (
        <>
          {names} {each.length > 1 ? 'travaillent' : 'travaille'}.
        </>
      ) : (
        <>
          <Door open={() => list(each)}>{capital(inWords(each.length))} agents</Door> travaillent, dont {names}.
        </>
      )}
    </p>
  );
}
