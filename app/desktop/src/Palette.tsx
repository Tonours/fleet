import { questionLabel } from './Titles';
import { Command } from 'cmdk';
import { Search, X } from 'lucide-react';
import { StatusMark } from '#components/status-label';
import { Button } from '#components/ui/button';
import { useRef, useState } from 'react';
import { Dialog } from '#components/ui/dialog';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import type { Tool } from '#components/tool-menu';
import { observedAgents, type AgentExactRef } from './agents';
import { present, type Question, type Target } from './board';
import { keyOf, pullKey, spaces, spacesOf, type Reading, type Space } from './desktop';
import { composing } from './dialogue';
import { pullState } from './facts';
import { pullHeading, shortName, wholeName } from './names';
import { host } from './phone';
import { Ring } from './Ring';
import { useSingleKeys } from './singleKeys';
import { waitingList } from './waiting';
import type { Day, Work } from './works';

export interface VerificationGoal {
  /** The check, by its key in the list of what waits. Without one, what this reading leaves out. */
  key?: string;
  target: Target;
  epoch: string;
}

/** Where the palette leads: a space, a work, and the row, card, or dated local view to reach. */
export interface Goal {
  space: Space;
  /** A work of the day, opened on its own page. */
  work?: Work;
  /** A tool of the menu, by its name. It opens over the page and moves nothing. */
  tool?: string;
  /** The `data-target` of that row. */
  target?: string;
  /** The decision that Fleet must show first. */
  question?: Question;
  /** An unidentified verification from the frozen board snapshot, revalidated before focusing. */
  verification?: VerificationGoal;
  /** A shared project label identifies only the list, never a repository. */
  accessList?: { target: Target; epoch: string; connection: string | null };
  /** An exact unambiguous mission worker to inspect locally after revalidation. */
  agentRef?: AgentExactRef;
  /** An activity that belongs to no subject: « Tous les sujets » holds it. */
  agentsSection?: boolean;
  /** Opens a project page (or study-only page when empty string). */
  project?: string;
}

export interface ProjectEntry {
  /** Project name, or empty string for study-only mode when no project exists. */
  id: string;
  name: string;
  detail?: string;
}

/** A pull request indexed for search, with optional author and current state or causes. */
export interface Loaded {
  repo: string;
  number: number;
  title?: string;
  author?: string;
  state?: string;
}

interface Entry extends Goal {
  id: string;
  name: string;
  /** What tells this entry from its namesakes. Shown, and searched too. */
  detail?: string;
  /** Searched, never shown. */
  also?: string;
  /** Where an entry without a page leads. Shown, never searched. */
  leads?: string;
}

function list(
  board: Reading,
  works: Day,
  loaded: Loaded[],
  target: Target,
  connection: string | null,
  offline: boolean,
  tools: Tool[],
  committed?: readonly string[],
  projectEntries: readonly ProjectEntry[] = [],
): [string, Entry[]][] {
  const isWork = (work: Work) => !!(work.order || work.thread || work.pr);
  const ofWork = (work: Work, finished = false): Entry => ({
    id: 'work:' + work.key,
    space: 'day',
    work,
    name: work.name,
    detail: finished ? [work.project, work.word.toLowerCase()].filter(Boolean).join(', ') : work.project,
    also: [work.whole, work.pull && '#' + work.pull, work.pr, work.pr?.replace('#', ' #'), work.order, work.word, work.says].filter(Boolean).join(' '),
  });
  const view = present(board, { committed });
  const epoch = board.desktop.feed.cursor.epoch;
  /** The ones that sleep and the ones that have finished have a page too. */
  const roster = observedAgents(board, { offline, target, connection, sleeping: true, finished: true });
  const datedLabel = roster.stale ? `Dernier relevé ${roster.timeLabel}` : `Relevé ${roster.timeLabel}`;

  const pull = (space: 'personal' | 'reviews', pr: Loaded): Entry => {
    const rowTarget = pullKey(space, pr);
    const { subject, context } = pullHeading(pr.title ?? '');
    const at = pr.repo + ' #' + pr.number;
    return {
      id: rowTarget,
      space,
      target: rowTarget,
      name: subject || at,
      detail: [context, pr.title && at, spaces[space]].filter(Boolean).join(' · '),
      also: [pr.repo + '#' + pr.number, pr.title, pr.author, pr.state].filter(Boolean).join(' '),
    };
  };

  const checks: Entry[] = [];
  const waits = waitingList({ questionEntries: [], verifications: view.verifications }, board);
  const projects = new Map<string, number>();
  for (const { kind, title } of view.verifications) {
    if (kind === 'trust') projects.set(title, (projects.get(title) ?? 0) + 1);
  }
  view.verifications.forEach((item, index) => {
    if (item.kind === 'trust' && board.desktop.access && !offline) {
      const count = projects.get(item.title);
      if (!count) return;
      if (count > 1) {
        projects.delete(item.title);
        checks.push({
          id: 'access-list:' + index,
          space: 'machine',
          name: item.title,
          detail: 'Accès par dépôt · Ouvrir la liste',
          accessList: { target, epoch, connection },
          also: 'accès à vérifier trust',
        });
        return;
      }
    }
    checks.push({
      id: 'verification:' + item.key,
      space: 'day',
      verification: { key: waits[index].key, target, epoch },
      name: item.title,
      detail: [item.kindLabel, item.detail].filter(Boolean).join(' · '),
      also: [item.kind, item.kindLabel, item.agent && wholeName(item.agent, board), item.agent, item.note, 'a verifier']
        .filter(Boolean)
        .join(' '),
    });
  });
  if (view.omitted.total > 0) {
    checks.push({
      id: 'verification:omitted',
      space: 'day',
      verification: { target, epoch },
      name: `${view.omitted.total} besoin${view.omitted.total > 1 ? 's' : ''} hors du relevé`,
      detail: `Relevé incomplet · ${view.omitted.breakdown.join(' · ')}`,
      also: 'incomplet omis hors releve fleet control fleet topo a verifier',
    });
  }

  const agentEntries: Entry[] = roster.items.map((item, index) => {
    const detail = [
      item.project ?? (item.source === 'other' ? 'Panneau hors mission' : 'Projet non renseigné'),
      item.source === 'catalogue' ? 'Catalogue' : null,
      item.discriminator && (item.pull ? '#' + item.pull.number : item.slugTitle ?? item.missionTitle),
      item.discriminator,
      item.present,
      ...item.beside,
      datedLabel,
    ]
      .filter(Boolean)
      .join(' · ');

    return {
      // cmdk reflects its value in the DOM. Keep internal keys out of this frozen list.
      id: 'agent:' + index,
      space: 'agent',
      target: 'agents',
      agentRef: item.exactRef ?? undefined,
      agentsSection: item.route === 'section',
      name: item.name,
      detail,
      also: item.searchText,
      leads: item.route === 'detail' ? undefined : 'Tous les sujets',
    };
  });

  const suspended = works.aside.filter((work) => isWork(work) && work.word === 'Suspendu');
  const finished = works.aside.filter((work) => isWork(work) && work.word !== 'Suspendu');

  return [
    ['À toi', works.waits.filter(isWork).map((work) => ofWork(work))],
    ['Sans toi', [...works.going, ...works.halted].filter(isWork).map((work) => ofWork(work))],
    ['Suspendus', suspended.map((work) => ofWork(work, true))],
    ['Finis', finished.map((work) => ofWork(work, true))],
    [
      'Projets',
      projectEntries.map((p) => ({
        id: 'project:' + (p.id || 'study'),
        space: 'project',
        project: p.id,
        name: p.name,
        detail: p.detail ?? (p.id ? 'Projet' : 'Analyse des traces'),
        also: p.id ? `projet ${p.name}` : 'analyse des traces etude ameliorations',
      })),
    ],
    ['Vues', spacesOf().map((space) => ({ id: space, space, name: spaces[space] }))],
    [
      'Décisions',
      view.questions
        .filter((q) => q.id)
        .map((q) => ({
          id: 'question:' + q.id,
          space: 'day',
          question: q,
          name: questionLabel(q.text, board),
          also: q.text,
          detail: q.project ?? shortName(q.asker, board),
        })),
    ],
    ['À vérifier', checks],
    ['Agents', agentEntries],
    [
      'Réglages',
      board.desktop.dialogue && !offline
        ? [{
            id: 'alert-settings',
            space: 'settled',
            target: 'alert-settings',
            name: 'Réglage des alertes',
            detail: 'Silence coordonné avec Herdr et Slack',
            also: 'notifications',
          }]
        : [],
    ],
    [
      'Menu',
      tools
        .filter((tool) => !tool.disabled)
        .map((tool, index) => ({
          id: 'menu:' + index,
          space: 'day',
          tool: tool.label,
          name: tool.label,
          detail: tool.detail,
        })),
    ],
    [
      'PR',
      [
        ...(board.prs?.groups ?? [])
          .flatMap((g) => g.items)
          .map((pr) => pull('personal', { ...pr, state: [pullState(pr.fact, board), pr.fact].filter(Boolean).join(' ') })),
        ...loaded.map((pr) => pull('reviews', pr)),
      ],
    ],
  ];
}

/** Accents and case never matter. */
const plain = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

/** A long list says nothing before a first word: finished works, pull requests, agents and the menu wait for it. */
const brief = new Set(['À toi', 'Sans toi', 'Vues', 'Décisions', 'À vérifier']);
const cap: Record<string, number> = { 'Sans toi': 6, Finis: 5 };

/**
 * Choose a place, a work or a tool of the menu, nothing else: no conversation, no draft. The list is
 * the one of the snapshot shown when the palette opened, so no row moves while typing.
 */
export function Palette({
  board,
  works,
  target,
  connection,
  offline = false,
  committed,
  loaded,
  tools,
  projects = [],
  go,
  create,
  close,
}: {
  board: Reading;
  works: Day;
  target: Target;
  connection: string | null;
  offline?: boolean;
  committed?: readonly string[];
  loaded: Loaded[];
  tools: Tool[];
  projects?: readonly ProjectEntry[];
  go: (goal: Goal) => void;
  create?: (text: string) => void;
  close: () => void;
}) {
  const [groups] = useState(() => list(board, works, loaded, target, connection, offline, tools, committed, projects));
  const [query, setQuery] = useState('');
  const letters = useSingleKeys();
  const input = useRef<HTMLInputElement>(null);
  const words = plain(query).split(/\s+/).filter(Boolean);
  const matched = groups
    .filter(([name]) => words.length > 0 || brief.has(name))
    .map(([name, entries]): [string, Entry[]] => {
      const kept = entries.filter((e) => {
        const text = plain([e.name, e.detail, e.also].join(' '));
        return words.every((word) => text.includes(word));
      });
      return [name, cap[name] ? kept.slice(0, cap[name]) : kept];
    });
  const shownPulls = new Set(
    matched.flatMap(([, entries]) =>
      entries.flatMap(({ work }) => (work?.leads.to === 'pull' ? [work.leads.target] : [])),
    ),
  );
  const shown = matched
    .map(([name, entries]): [string, Entry[]] => [
      name,
      name === 'PR' ? entries.filter((e) => !e.target || !shownPulls.has(e.target)) : entries,
    ])
    .filter(([, entries]) => entries.length > 0);
  return (
    <Dialog
      label="Rechercher"
      header={null}
      close={close}
      focus={input}
      className="mt-[min(14vh,8rem)] mb-auto max-h-[min(72vh,34rem)] w-[min(94vw,36rem)]"
      footer={
        !host && (
          <p aria-hidden className="m-0 mr-auto flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
            <span>
              <Kbd>↑</Kbd> <Kbd>↓</Kbd> Choisir
            </span>
            <span>
              <Kbd>Entrée</Kbd> Ouvrir
            </span>
            <span>
              <Kbd>Échap</Kbd> Fermer
            </span>
          </p>
        )
      }
    >
      <Command label="Destinations" shouldFilter={false} loop vimBindings={false}>
        <div className="sticky top-0 z-10 flex items-center gap-2 bg-background pt-4 pb-2">
          <div className="relative min-w-0 flex-1">
            <Search aria-hidden className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" />
            {/* `asChild` keeps a real search box: the library would announce a combobox. */}
            <Command.Input value={query} onValueChange={setQuery} asChild>
              <Input
                ref={input}
                type="search"
                role="searchbox"
                aria-label="Rechercher une destination"
                aria-labelledby={undefined}
                aria-expanded={undefined}
                placeholder="Un travail, un projet, une vue ou un agent"
                className="h-10 pl-9 text-base phone:h-11"
                onKeyDown={(event) => {
                  if (event.key !== 'Enter' || composing(event.nativeEvent) || shown.length > 0 || !create || !query.trim()) return;
                  event.preventDefault();
                  create(query.trim());
                }}
              />
            </Command.Input>
          </div>
          <Button
            variant="ghost"
            size="icon"
            aria-label="Fermer"
            onClick={close}
            onKeyDown={(event) => {
              // cmdk would open the highlighted destination on Enter.
              if (event.key === 'Enter') event.stopPropagation();
            }}
          >
            <X className="size-4" aria-hidden />
          </Button>
        </div>
        <Command.List label="Destinations">
          {shown.map(([name, entries]) => (
            <Command.Group
              key={name}
              heading={name}
              className="[&>[cmdk-group-heading]]:px-2 [&>[cmdk-group-heading]]:pt-3 [&>[cmdk-group-heading]]:pb-1 [&>[cmdk-group-heading]]:text-xs [&>[cmdk-group-heading]]:text-muted-foreground"
            >
              {entries.map((entry) => (
                <Command.Item
                  key={entry.id}
                  value={entry.id}
                  onSelect={() => go(entry)}
                  className="relative flex cursor-pointer scroll-mt-18 scroll-mb-12 items-center gap-3 rounded-sm px-2 py-2 text-sm/5 text-foreground"
                >
                  <div className="flex min-w-0 flex-1 items-center gap-3">
                    {entry.work &&
                      (entry.work.at === undefined ? (
                        <StatusMark tone={entry.work.mark} className="size-4.5 animate-none" />
                      ) : (
                        <Ring at={entry.work.at} tone={entry.work.mark} />
                      ))}
                    <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-0.5">
                      <span className="line-clamp-2 min-w-0 flex-1 basis-[min(100%,6rem)] wrap-break-word">{entry.name}</span>
                      {entry.detail && (
                        <span className="ml-auto max-w-[min(100%,18rem)] text-right text-xs/5 text-muted-foreground wrap-break-word">
                          {[entry.detail, entry.leads].filter(Boolean).join(' · ')}
                        </span>
                      )}
                    </div>
                  </div>
                  {entry.id === entry.space && letters && !host && <Kbd aria-hidden>{keyOf(entry.space, spacesOf())}</Kbd>}
                </Command.Item>
              ))}
            </Command.Group>
          ))}
        </Command.List>
        <p role="status" className="m-0 px-2 py-3 text-sm text-muted-foreground">
          {shown.length === 0
            ? create && query.trim()
              ? 'Rien ne porte ce nom. Entrée en fait un nouveau travail.'
              : `Aucun résultat pour « ${query.trim()} ».`
            : words.length === 0 && 'Écris un mot pour trouver aussi un travail fini, une PR ou un agent.'}
        </p>
      </Command>
    </Dialog>
  );
}
