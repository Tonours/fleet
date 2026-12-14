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
    <section data-part="missions" className="flex min-h-0 flex-1 flex-col gap-3">
      <Button
        variant="outline"
        aria-expanded={expanded}
        className="self-start min-[64rem]:hidden"
        onClick={() => setExpanded(!expanded)}
      >
        {title} · {missions.length}
        {query.trim() ? ` (${rows.length})` : ''}{' '}
        <ChevronDown className={expanded ? 'size-4 rotate-180' : 'size-4'} />
      </Button>
      <h2 className="m-0 hidden min-[64rem]:flex justify-between text-sm font-semibold text-foreground">
        {title}
        <span aria-hidden className="font-normal text-muted-foreground tabular-nums">
          {query.trim() ? `${rows.length}/${missions.length}` : rows.length}
        </span>
      </h2>
      <div className={expanded ? 'flex min-h-0 flex-1 flex-col gap-3' : 'hidden min-h-0 flex-1 flex-col gap-3 min-[64rem]:flex'}>
        <div className="relative shrink-0">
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
        <div className="-mx-2 max-h-[30dvh] min-h-0 flex-1 overflow-y-auto overscroll-contain px-2 min-[64rem]:max-h-none">
          {!rows.length && <p role="status">Aucune mission trouvée.</p>}
          {rows.map((m) => {
            const name = missionTitle(m.name);
            const project = m.members[0]?.project;
            const showProject = !!project && plain(project) !== plain(name);
            return (
              <Button
                data-item
                key={m.id}
                title={m.name}
                variant="ghost"
                size="row"
                className="block rounded-md px-2 hover:shadow-none"
                onClick={() => discuss(m.id, m.name)}
              >
                <span className="block text-sm font-medium">{name}</span>
                {showProject && (
                  <span className="block text-xs text-muted-foreground">{project}</span>
                )}
              </Button>
            );
          })}
        </div>
      </div>
    </section>
  );
}
