import { pullHeading, questionLabel } from './Titles';
import { Command } from 'cmdk';
import { Search, X } from 'lucide-react';
import { Button } from '#components/ui/button';
import { useRef, useState } from 'react';
import { Dialog } from '#components/ui/dialog';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import type { Tool } from '#components/tool-menu';
import { observedAgents, type AgentExactRef } from './agents';
import { present, type Question, type Target, type VerificationKind } from './board';
import { keyOf, pullKey, spaces, type Reading, type Space } from './desktop';
import { useSingleKeys } from './singleKeys';

export interface VerificationGoal {
  kind?: VerificationKind;
  title?: string;
  detail?: string;
  omitted?: boolean;
  target: Target;
  epoch: string;
}

/** Where the palette leads: a space, and the row, card, or dated local view to reach. */
export interface Goal {
  space: Space;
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
  agentName?: string;
  /** Open the dated "Activités observées" section directly. */
  agentsSection?: boolean;
}

/** A pull request loaded in Reviews. */
export interface Loaded {
  repo: string;
  number: number;
  title?: string;
}

interface Entry extends Goal {
  id: string;
  name: string;
  /** What tells this entry from its namesakes. Shown, and searched too. */
  detail?: string;
  /** Searched, never shown. */
  also?: string;
}

function list(
  board: Reading,
  loaded: Loaded[],
  target: Target,
  connection: string | null,
  offline: boolean,
  tools: Tool[],
  committed?: readonly string[],
): { groups: [string, Entry[]][]; agentCount: number } {
  const view = present(board, { committed });
  const epoch = board.desktop.feed.cursor.epoch;
  const roster = observedAgents(board, { offline, target, connection });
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
      also: [pr.repo + '#' + pr.number, pr.title].join(' '),
    };
  };

  const checks: Entry[] = [];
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
          space: 'chief',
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
      space: 'chief',
      target: index === 0 ? 'verifications' : 'verifications:more',
      verification: {
        kind: item.kind,
        title: item.title,
        detail: item.detail,
        target,
        epoch,
      },
      name: item.title,
      detail: [item.kindLabel, item.detail, 'Section À vérifier'].filter(Boolean).join(' · '),
      also: [item.kind, item.kindLabel, item.detail, item.note, 'section a verifier'].filter(Boolean).join(' '),
    });
  });
  if (view.omitted.total > 0) {
    checks.push({
      id: 'verification:omitted',
      space: 'chief',
      target: view.verifications.length > 0 ? 'verifications:more' : 'verifications',
      verification: {
        omitted: true,
        target,
        epoch,
      },
      name: `${view.omitted.total} besoin${view.omitted.total > 1 ? 's' : ''} hors du relevé`,
      detail: `Relevé incomplet · ${view.omitted.breakdown.join(' · ')} · Section À vérifier`,
      also: 'incomplet omis hors releve fleet control fleet topo section a verifier',
    });
  }

  const agentEntries: Entry[] = roster.items.map((item, index) => {
    const destination = item.route === 'detail' ? null : 'Section Activités observées';
    const detail = [
      item.project ?? (item.source === 'other' ? 'Panneau hors mission' : 'Projet non renseigné'),
      item.source === 'catalogue' ? 'Catalogue' : null,
      item.discriminator && (item.pull ? '#' + item.pull.number : item.slugTitle ?? item.missionTitle),
      item.discriminator,
      item.statusLabel,
      datedLabel,
      destination,
    ]
      .filter(Boolean)
      .join(' · ');

    return {
      // cmdk reflects its value in the DOM. Keep internal keys out of this frozen list.
      id: 'agent:' + index,
      space: 'chief',
      target: 'agents',
      agentRef: item.exactRef ?? undefined,
      agentName: item.name,
      agentsSection: item.route === 'section',
      name: item.name,
      detail,
      also: item.searchText,
    };
  });

  agentEntries.push({
    id: 'agents:section',
    space: 'chief',
    target: 'agents',
    agentsSection: true,
    name: 'Toutes les activités observées',
    detail: `${roster.items.length} activité${roster.items.length > 1 ? 's' : ''} · ${datedLabel} · Section Activités observées`,
    also: 'agents activites observees liste catalogue panneau tous',
  });

  return {
    agentCount: roster.items.length,
    groups: [
      ['Espaces', (Object.keys(spaces) as Space[]).map((space) => ({ id: space, space, name: spaces[space] }))],
      [
        'Décisions',
        view.questions
          .filter((q) => q.id)
          .map((q) => ({
            id: 'question:' + q.id,
            space: 'chief',
            target: 'question:' + q.id,
            question: q,
            name: questionLabel(q.text),
            also: q.text,
            detail: q.project ?? q.asker,
          })),
      ],
      ['À vérifier', checks],
      ['Agents', agentEntries],
      [
        'Réglages',
        board.desktop.dialogue && !offline
          ? [{
              id: 'alert-settings',
              space: 'chief',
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
            space: 'chief',
            tool: tool.label,
            name: tool.label,
            detail: tool.detail,
          })),
      ],
      [
        'PR',
        [
          ...(board.prs?.groups ?? []).flatMap((g) => g.items).map((pr) => pull('personal', pr)),
          ...loaded.map((pr) => pull('reviews', pr)),
        ],
      ],
    ],
  };
}

/** Accents and case never matter. */
const plain = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

/** A long list says nothing before a first word: pull requests, agents and the menu wait for it. */
const brief = new Set(['Espaces', 'Décisions', 'À vérifier']);

/**
 * Choose a place or a tool of the menu, nothing else: no conversation, no draft. The list is
 * the one of the snapshot shown when the palette opened, so no row moves while typing.
 */
export function Palette({
  board,
  target,
  connection,
  offline = false,
  committed,
  loaded,
  tools,
  go,
  openAgents,
  close,
}: {
  board: Reading;
  target: Target;
  connection: string | null;
  offline?: boolean;
  committed?: readonly string[];
  loaded: Loaded[];
  tools: Tool[];
  go: (goal: Goal) => void;
  openAgents?: () => void;
  close: () => void;
}) {
  const [{ groups, agentCount }] = useState(() => list(board, loaded, target, connection, offline, tools, committed));
  const [query, setQuery] = useState('');
  const letters = useSingleKeys();
  const input = useRef<HTMLInputElement>(null);
  const words = plain(query).split(/\s+/).filter(Boolean);
  const shown = groups
    .filter(([name]) => words.length > 0 || brief.has(name))
    .map(([name, entries]): [string, Entry[]] => [
      name,
      entries.filter((e) => {
        const text = plain([e.name, e.detail, e.also].join(' '));
        return words.every((word) => text.includes(word));
      }),
    ])
    .filter(([, entries]) => entries.length > 0);
  return (
    <Dialog
      label="Rechercher"
      header={null}
      close={close}
      focus={input}
      className="h-[min(80vh,34rem)] max-h-none w-[min(94vw,36rem)]"
      footer={
        <>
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
          {openAgents && (
            <Button
              variant="ghost"
              className="text-muted-foreground hover:text-foreground"
              onClick={openAgents}
            >
              Activités observées ({agentCount})
            </Button>
          )}
        </>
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
                placeholder="Espace, décision, PR, vérification ou agent"
                className="h-10 pl-9 text-base phone:h-11"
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
                  className="relative flex cursor-pointer scroll-mt-18 scroll-mb-12 items-baseline gap-3 rounded-sm px-2 py-2 text-sm/5 text-foreground"
                >
                  <span className="min-w-0 flex-1">{entry.name}</span>
                  {entry.detail && (
                    <span className="max-w-[60%] text-right text-xs/5 text-muted-foreground">
                      {entry.detail}
                    </span>
                  )}
                  {!entry.target && !entry.tool && letters && <Kbd aria-hidden>{keyOf(entry.space)}</Kbd>}
                </Command.Item>
              ))}
            </Command.Group>
          ))}
        </Command.List>
        <p role="status" className="m-0 px-2 py-3 text-sm text-muted-foreground">
          {shown.length === 0
            ? `Aucun résultat pour « ${query.trim()} ».`
            : words.length === 0 && 'Écris un mot pour trouver aussi une PR ou un agent.'}
        </p>
      </Command>
    </Dialog>
  );
}
