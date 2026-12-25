import type { ObservedAgent } from '../agents';
import { phone, useMedia } from '../media';
import { capital, inWords } from '../waiting';
import { Door, joined } from './request';

/** Who works, when nothing waits for the owner. Too many for one line are counted: the number opens them, and only them. */
export function AtWork({
  agents,
  open,
  list,
}: {
  agents: readonly ObservedAgent[];
  open: (agent: ObservedAgent) => void;
  list: () => void;
}) {
  const most = useMedia(phone) ? 2 : 3;
  /** An agent followed by two missions works once. Two that have the same name are two. */
  const same = (one: ObservedAgent, other: ObservedAgent) =>
    one === other || (!!one.thread && one.thread.member === other.thread?.member);
  const each = agents.filter((agent, i) => i === agents.findIndex((other) => same(agent, other)));
  const alike = ({ name }: ObservedAgent) => each.filter((other) => other.name === name).length > 1;
  const all = each.length <= most;
  const names = joined(
    each.slice(0, all ? most : most - 1).map((agent) => (
      <Door key={agent.key} open={() => open(agent)}>
        {alike(agent) ? `${agent.name} (${agent.discriminator ?? agent.project ?? agent.sourceLabel})` : agent.name}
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
          <Door open={list}>{capital(inWords(each.length))} agents</Door> travaillent, dont {names}.
        </>
      )}
    </p>
  );
}
