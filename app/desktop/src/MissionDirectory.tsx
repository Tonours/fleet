import { useState } from 'react';
import { ChevronDown, Search } from 'lucide-react';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { missionTitle } from './activity';
import type { Mission, Discuss } from './desktop';

const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

export function MissionDirectory({
  missions,
  discuss,
  title,
  query,
  setQuery,
}: {
  missions: Mission[];
  discuss: Discuss;
  title: string;
  query: string;
  setQuery: (value: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const words = plain(query).split(/\s+/).filter(Boolean);
  const rows = missions.filter((m) => {
    const text = plain([m.name, missionTitle(m.name), ...m.members.map((a) => a.project)].join(' '));
    return words.every((w) => text.includes(w));
  });
  return (
    <section data-part="missions" className="flex min-h-0 flex-col gap-3">
      <Button
        variant="outline"
        aria-expanded={expanded}
        className="self-start min-[64rem]:hidden"
        onClick={() => setExpanded(!expanded)}
      >
        {title} · {missions.length} <ChevronDown className={expanded ? 'size-4 rotate-180' : 'size-4'} />
      </Button>
      <h2 className="m-0 hidden min-[64rem]:flex justify-between text-sm font-semibold text-foreground">
        {title}
        <span aria-hidden className="font-normal text-muted-foreground tabular-nums">
          {rows.length}
        </span>
      </h2>
      <div className={expanded ? 'grid gap-3' : 'hidden gap-3 min-[64rem]:grid'}>
        <div className="relative">
          <Search
            aria-hidden
            className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
          />
          <Input
            type="search"
            aria-label="Filtrer les missions"
            placeholder="Filtrer les missions…"
            className="pl-8"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        <div className="-mx-2 max-h-[20dvh] overflow-y-auto overscroll-contain px-2 min-[64rem]:max-h-[max(8rem,calc(100dvh-16rem))]">
          {!rows.length && <p role="status">Aucune mission trouvée.</p>}
          {rows.map((m) => (
            <Button
              data-item
              key={m.id}
              title={m.name}
              variant="ghost"
              size="row"
              className="block rounded-md px-2 hover:shadow-none"
              onClick={() => discuss(m.id, m.name)}
            >
              <span className="block text-sm font-medium">{missionTitle(m.name)}</span>
              {m.members[0]?.project && (
                <span className="block text-xs text-muted-foreground">{m.members[0].project}</span>
              )}
            </Button>
          ))}
        </div>
      </div>
    </section>
  );
}
