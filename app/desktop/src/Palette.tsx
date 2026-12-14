import { missionTitle, pullHeading, questionLabel, statusText } from './Titles';
import { Command } from 'cmdk';
import { useRef, useState } from 'react';
import { Dialog } from '#components/ui/dialog';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import type { Question } from './board';
import { keyOf, label, missionOf, pullKey, spaces, type Reading, type Space } from './desktop';

/** Where the palette leads: a space, and the row or the card to reach in it. */
export interface Goal {
  space: Space;
  /** The `data-target` of that row. */
  target?: string;
  /** The decision that Fil must show first. */
  question?: Question;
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

function list(board: Reading, loaded: Loaded[]): [string, Entry[]][] {
  const d = board.desktop;
  const pull = (space: 'personal' | 'reviews', pr: Loaded): Entry => {
    const target = pullKey(space, pr);
    const {subject, context} = pullHeading(pr.title ?? "");
    const at = pr.repo + ' #' + pr.number;
    return {
      id: target,
      space,
      target,
      name: subject || at,
      detail: [context, pr.title && at, spaces[space]].filter(Boolean).join(' · '),
      also: [pr.repo + '#' + pr.number, pr.title].join(' '),
    };
  };
  return [
    ['Espaces', (Object.keys(spaces) as Space[]).map((space) => ({ id: space, space, name: spaces[space] }))],
    [
      'Décisions',
      board.needsYou.questions.items
        .filter((q) => q.id)
        .map((q) => ({
          id: 'question:' + q.id,
          space: 'feed',
          target: 'question:' + q.id,
          question: q,
          name: questionLabel(q.text),
          also: q.text,
          detail: q.project ?? q.asker,
        })),
    ],
    [
      'Missions',
      d.missions.map((m) => ({
        id: 'mission:' + m.id,
        space: 'fleet',
        target: 'mission:' + m.id,
        name: missionTitle(m.name),
        also: [m.name, m.fact, statusText(m.fact), ...m.members.map((x) => x.project)].join(' '),
      })),
    ],
    [
      'PR',
      [
        ...(board.prs?.groups ?? []).flatMap((g) => g.items).map((pr) => pull('personal', pr)),
        ...loaded.map((pr) => pull('reviews', pr)),
      ],
    ],
    [
      'Agents',
      [
        ...d.missions.flatMap((m) =>
          m.members.map((x): Entry => {
            const target = 'member:' + x.id;
            const name = x.pane?.agent || missionTitle(x.slug);
            return {
              id: target,
              space: 'fleet',
              target,
              name,
              detail: missionTitle(m.name),
              also: [x.slug, x.project, m.name].join(' '),
            };
          }),
        ),
        ...d.others.map((p): Entry => {
          const target = 'session:' + p.session;
          return {
            id: target,
            space: 'fleet',
            target,
            name: p.name,
            detail: label(p.state),
            also: p.session,
          };
        }),
        ...d.agents
          .filter((a) => !missionOf(d.missions, a))
          .map((a): Entry => {
            const target = 'agent:' + JSON.stringify([a.project, a.name]);
            const detail = [a.project, 'Sans mission'].filter(Boolean).join(' · ');
            return { id: target, space: 'fleet', target, name: a.name, detail };
          }),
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

/** A long list says nothing before a first word: pull requests and agents wait for it. */
const brief = new Set(['Espaces', 'Décisions', 'Missions']);

/**
 * Choose a place, nothing else: no command, no conversation, no draft. The list is
 * the one of the snapshot shown when the palette opened, so no row moves while typing.
 */
export function Palette({
  board,
  loaded,
  go,
  close,
}: {
  board: Reading;
  loaded: Loaded[];
  go: (goal: Goal) => void;
  close: () => void;
}) {
  const [groups] = useState(() => list(board, loaded));
  const [query, setQuery] = useState('');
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
      header={<h1 className="m-0 text-[0.9375rem]/5 font-semibold">Rechercher</h1>}
      close={close}
      focus={input}
      className="h-[min(80vh,34rem)] max-h-none w-[min(94vw,36rem)]"
      footer={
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
      }
    >
      <Command label="Destinations" shouldFilter={false} loop vimBindings={false}>
        {/* `asChild` keeps a real search box: the library would announce a combobox. */}
        <Command.Input value={query} onValueChange={setQuery} asChild>
          <Input
            ref={input}
            type="search"
            role="searchbox"
            aria-label="Rechercher une destination"
            aria-labelledby={undefined}
            aria-expanded={undefined}
            placeholder="Espace, mission, décision, PR ou agent"
            className="sticky top-0 z-10 focus-visible:border-foreground focus-visible:outline-1 focus-visible:outline-offset-0"
          />
        </Command.Input>
        <Command.List label="Destinations" className="mt-2">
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
                  className="relative flex cursor-pointer scroll-my-12 items-baseline gap-3 rounded-md px-2 py-1.5 text-sm/5 text-foreground before:absolute before:inset-y-2 before:left-0 before:w-0.5 before:rounded-full data-[selected=true]:bg-surface-strong data-[selected=true]:before:bg-foreground"
                >
                  <span className="min-w-0 flex-1">{entry.name}</span>
                  {entry.detail && (
                    <span className="max-w-1/2 text-right text-xs/5 text-muted-foreground">
                      {entry.detail}
                    </span>
                  )}
                  {!entry.target && <Kbd aria-hidden>{keyOf(entry.space)}</Kbd>}
                </Command.Item>
              ))}
            </Command.Group>
          ))}
        </Command.List>
        <p role="status" className="m-0 px-2 py-3 text-[0.8125rem]/5 text-muted-foreground">
          {shown.length === 0
            ? `Aucun résultat pour « ${query.trim()} ».`
            : words.length === 0 && 'Écris un mot pour trouver aussi une PR ou un agent.'}
        </p>
      </Command>
    </Dialog>
  );
}
