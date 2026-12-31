import { ArrowUpRight, Check, Circle, CircleDot, Minus, X } from 'lucide-react';
import { Fragment, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode, type SVGProps } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Running } from '#components/turning';
import { Button, type Variant } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dateLabel, dated } from './board';
import type { DiscussionAction } from './Conversation';
import type { Member } from './desktop';
import { age, axes, costOf, expectationNames, factText, fails, isContested, isGiven, isMine, pieceName, say, severity, sinceOf, span, tokens, took, type Check as Required, type Expectation, type FullOrder, type OrderRow, type Piece } from './factory';
import { asks, cautionOf, crossingsOf, flowOf, main, markSays, objections, optionalOf, owedOf, remarksLeft, wayBack, type Flow, type Mark, type State, type Step, type StepPhase } from './flow';
import { Exactly } from './ProposalDetail';
import { shortRevision } from './Revision';
import { useSecond } from './useOrders';
import { useWebLink, WebLink } from './WebLink';

const signs: Partial<Record<Mark, typeof Check>> = { done: Check, bad: X, stopped: Minus };

/** Its agent asks something. */
const QuestionMark = (props: SVGProps<SVGSVGElement>) => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeLinecap="round" {...props}>
    <path d="M7.5 8.5a4.5 4.5 0 1 1 6.8 3.9c-1.4.8-2.3 1.6-2.3 3.1M12 20.5h.01" />
  </svg>
);

/** The state of a step: the same mark on the line of an order and on its way. */
export function Sign({ mark, ask }: { mark: Mark; ask?: boolean }) {
  const Icon = ask && mark === 'mine' ? QuestionMark : signs[mark];
  return (
    <span aria-hidden data-mark={mark} className="step-mark">
      {Icon && <Icon strokeWidth={2.75} />}
    </span>
  );
}

/** How long ago, told each second. The hour of the daemon can differ from the one of this window. */
export function Since({ at, skew, ago }: { at: number | null; skew: number; ago?: boolean }) {
  const now = useSecond();
  return at === null ? null : (
    <span className="shrink-0 text-muted-foreground tabular-nums">
      {ago && 'il y a '}
      {age(now + skew - at)}
    </span>
  );
}

/** Opens the PR on GitHub. The merge itself stays there. */
export function PullButton({ pr, merge, variant = 'outline', short }: { pr: Pick<NonNullable<OrderRow['pr']>, 'number' | 'url'>; merge: boolean; variant?: Variant; short?: boolean }) {
  const { activate, failure } = useWebLink(pr.url);
  return (
    <>
      <Button variant={variant} role="link" className={cn('whitespace-nowrap', short && 'py-0.25')} onClick={activate}>
        <span>
          {merge ? 'Fusionner' : 'Ouvrir'}
          <span className={short ? 'sr-only' : undefined}> #{pr.number}</span>
        </span>
        <ArrowUpRight aria-hidden className="size-4" />
      </Button>
      {failure}
    </>
  );
}

type Tone = 'done' | 'bad' | 'mine' | 'run' | 'wait' | 'off';
const rank: Tone[] = ['bad', 'mine', 'run', 'wait', 'done', 'off'];
/** What failed first, then what goes on. */
const ordered = <T,>(all: T[], tone: (one: T) => Tone) => [...all].sort((a, b) => rank.indexOf(tone(a)) - rank.indexOf(tone(b)));
const icons: Record<Tone, [typeof Check, string]> = {
  done: [Check, 'text-success'],
  bad: [X, 'text-destructive'],
  mine: [CircleDot, 'text-attention'],
  run: [CircleDot, ''],
  wait: [Circle, 'text-muted-foreground'],
  off: [Minus, 'text-muted-foreground'],
};
const checkTones: Record<Required['state'], Tone> = { passed: 'done', failed: 'bad', skipped: 'bad', running: 'run', missing: 'wait', unread: 'wait' };
/** Skipped, a check that nothing requires refuses nothing. */
const checkTone = (state: Required['state'], { caution }: OrderRow): Tone => (state === 'skipped' && caution ? 'off' : checkTones[state]);
const checkSays: Record<Required['state'], string> = {
  passed: '', failed: 'en échec', skipped: 'sauté', running: 'en cours', missing: 'pas lancé', unread: 'à relire',
};
/** A review that only its agent answered is for its owner to settle, as long as the order waits for them. */
const toneOf = (piece: Piece, mark: Mark): Tone =>
  fails(piece) ? 'bad' : isGiven(piece) ? 'done' : mark === 'mine' && isContested(piece) ? 'mine' : / runs$/.test(piece.why ?? '') ? 'run' : 'wait';

/** Inside a tab nothing is a list: its words are its name. */
function Item({ tone, as: Tag = 'li', children }: { tone: Tone; as?: 'li' | 'span'; children: ReactNode }) {
  const [Icon, color] = icons[tone];
  return (
    <Tag className="flex gap-2">
      <Icon aria-hidden className={cn('mt-0.5 size-4 shrink-0', color)} />
      <span className={cn('min-w-0', tone === 'bad' && 'text-destructive', (tone === 'wait' || tone === 'off') && 'text-muted-foreground')}>{children}</span>
    </Tag>
  );
}

const names: Record<string, string> = { 'review.logic': 'Logique', 'review.threat': 'Sécurité', 'review.attack_tests': 'Tests d’attaque' };
const shortPiece = (name: string) => names[name] ?? pieceName(name);

/** What its agent does now, as far as Fleet sees. */
export function Live({ member, skew }: { member?: Member; skew: number }) {
  if (!member?.activity?.tool) return null;
  const { tool, at, stalled } = member.activity;
  return (
    <span className="flex gap-2">
      <span className="min-w-0 truncate">{stalled ? 'Silencieux depuis' : tool}</span>
      <Since at={at ? Date.parse(at) : null} skew={skew} ago={!stalled} />
    </span>
  );
}

/** Three lines at most: the panel under it holds the rest. */
function Lines({ step, order, member, skew }: { step: Step; order: OrderRow; member?: Member; skew: number }) {
  const { phase, mark, pieces } = step;
  if (phase === 'ready') return mark === 'mine' ? <span>La PR t’attend</span> : null;
  if (phase === 'planning' || phase === 'building') {
    if (mark === 'now') return <Live member={member} skew={skew} />;
    if (mark !== 'done') return null;
    const n = order.tally.versions;
    return <span>{phase === 'planning' ? 'Plan prêt' : n > 1 ? `${n} versions remises` : 'Version remise'}</span>;
  }
  if (mark === 'again') return <span className="text-muted-foreground">À refaire sur la prochaine version</span>;
  const checks = phase === 'checking' ? (order.pr?.checks ?? []) : [];
  const all: [string, Tone, string][] = checks.length
    ? checks.map(({ name, state }) => [name, checkTone(state, order), checkSays[state]])
    : // The plan is put away last, and says nothing of the review.
      pieces.filter(({ name }) => name !== 'plan.archived').map((piece) => [shortPiece(piece.name), toneOf(piece, mark), '']);
  if (mark === 'next') return <span className="line-clamp-3 text-muted-foreground">{all.map(([name]) => name).join(', ')}</span>;
  const shown = ordered(all, ([, tone]) => tone).slice(0, all.length > 3 ? 2 : 3);
  return (
    <span className="grid gap-0.5">
      {shown.map(([name, tone, says], i) => (
        <Item key={i} as="span" tone={tone}>
          <span className="line-clamp-1 break-all">
            {name}
            {says && <span className="sr-only"> {says}</span>}
          </span>
        </Item>
      ))}
      {all.length > shown.length && <span className="pl-6 text-muted-foreground">{all.length - shown.length} de plus</span>}
    </span>
  );
}

function Proof({ piece, mark }: { piece: Piece; mark: Mark }) {
  const says = piece.state === 'declared' ? 'dit par l’agent' : piece.state === 'unread' ? 'à relire' : undefined;
  return (
    <Item tone={toneOf(piece, mark)}>
      <span className="text-foreground">{pieceName(piece.name)}</span>
      {isGiven(piece) && <span className="sr-only"> · acquis</span>}
      {says && <span className="text-muted-foreground"> · {says}</span>}
      {/* What the agent wrote of its own piece is long, and in its own words: the PR has it. */}
      {!isGiven(piece) && piece.why && <span className="block text-muted-foreground">{say(piece.why)}</span>}
    </Item>
  );
}

const stands: Record<Expectation['state'], [Tone, string]> = { shown: ['done', 'montré'], contradicted: ['bad', 'contredit'], unchecked: ['wait', 'non vérifié'] };

/** What the owner wrote at the start, each with the word of the review. */
function Expected({ all }: { all: Expectation[] }) {
  return (
    <section aria-label="Tes attentes" className="grid gap-2">
      <h4 className="m-0 text-sm/5 font-medium">Tes attentes, d’après la relecture</h4>
      <ul className="m-0 grid max-w-[64ch] list-none gap-1.5 p-0">
        {all.map(({ name, text, state, place }) => {
          const [tone, says] = stands[state];
          return (
            <Item key={name} tone={tone}>
              <span className="text-foreground">
                {expectationNames[name] ?? name} : {text}
              </span>
              <span className={cn('block', tone === 'done' && 'text-muted-foreground')}>
                {says}
                {place && ` · ${place}`}
              </span>
            </Item>
          );
        })}
      </ul>
    </section>
  );
}

/** Nobody is at this step while its order waits for its owner, or is put aside. */
const still = (words: string) => ({ mine: words, stopped: words });
const leads: Record<StepPhase, Partial<Record<Mark, string>> & { next: string }> = {
  planning: {
    done: 'Le plan couvre la demande. Fleet l’a vérifié avant de laisser écrire le code.',
    now: 'Son agent étudie la demande et écrit le plan. Le code commence quand Fleet l’a vérifié.',
    ...still('Le code commence quand Fleet a vérifié le plan.'),
    next: 'Le plan vient avant le code.',
  },
  building: {
    done: 'Le changement est écrit et remis. Les contrôles disent ensuite s’il tient.',
    now: 'Son agent travaille dans sa propre copie du projet, sur une branche à part.',
    ...still('Le changement s’écrit dans une copie à part du projet, sur sa propre branche.'),
    next: 'Le code commence quand le plan est prêt.',
  },
  checking: {
    done: 'Tous les contrôles exigés passent sur cette version.',
    now: 'GitHub vérifie cette version. La suite attend que tout passe.',
    ...still('La suite attend que les contrôles passent sur cette version.'),
    bad: 'GitHub a refusé cette version. Elle est revenue à son agent, avec ce qui suit.',
    again: 'Ils passaient sur la version relue. La correction les relance tous.',
    next: 'GitHub les lance quand une version est remise.',
  },
  reviewing: {
    done: 'La relecture n’a plus rien de bloquant contre cette version.',
    now: 'Un agent qui n’a rien écrit du changement le relit.',
    mine: 'Un agent qui n’a rien écrit du changement doit le relire.',
    bad: 'La relecture a renvoyé cette version à son agent, avec ce qui suit.',
    stopped: 'Cette étape n’est pas allée au bout.',
    next: 'Un agent qui n’a rien écrit du changement le relit, quand les contrôles passent.',
  },
  ready: {
    done: 'La PR est fusionnée, l’ordre est clos.',
    mine: 'Tout le reste est acquis sur cette version de la PR. Fleet voit ta fusion et clôt l’ordre.',
    next: 'Toi seul fusionnes, quand tout le reste est acquis.',
  },
};

type Review = FullOrder['reviews'][number];

/** From the version that a review read to the one now proposed. Two dots compare them as they are, also after a rebase. */
function Changed({ head, pr }: { head?: string; pr?: OrderRow['pr'] }) {
  if (!head || !pr?.head) return null;
  if (head === pr.head) return <p className="m-0 text-base text-foreground">Le code n’a pas changé depuis la version {shortRevision(head, [])}.</p>;
  return (
    <p className="m-0 text-base">
      <WebLink
        href={`${pr.url.replace(/\/pull\/\d+.*$/, '')}/compare/${head}..${pr.head}`}
        text={`Ce qui a changé depuis, de ${shortRevision(head, [pr.head])} à ${shortRevision(pr.head, [head])}`}
      />
    </p>
  );
}

/** The words of the agent as it wrote them, read as no page. Any space shows as one, and what would not show is named. */
function Answer({ text }: { text: string }) {
  const name = 'Ce que répond son agent, sans vérification';
  return (
    <section aria-label={name} className="grid gap-2">
      <h4 className="m-0 text-sm/5 font-medium">{name}</h4>
      <p className="m-0 max-w-[64ch] border-l-2 border-border pl-4 text-base whitespace-pre-wrap text-foreground">
        <Exactly text={text.replace(/[\t\p{Zs}]/gu, ' ')} />
      </p>
    </section>
  );
}

/**
 * What a review found. With its `pr`, only what its owner has to settle: what it calls grave, or all that it says when
 * it refuses, calls nothing so and came whole. Its `rest` is said after.
 */
function Found({ axis, round: n, head, findings, questions, notReviewed, omitted, refused, pr, rest }: Review & { refused: boolean; pr?: OrderRow['pr']; rest?: boolean }) {
  const found = [...(findings ?? []), ...(questions ?? [])];
  const grave = found.filter(({ severity }) => severity === 'high');
  const blocks = grave.length || omitted ? grave : found;
  const all = pr ? blocks : rest ? found.filter((one) => !blocks.includes(one)) : found;
  const unread = notReviewed ?? [];
  if (!all.length && !unread.length && !pr) return null;
  const more = rest ? ', le reste' : '';
  return (
    <section aria-label={(axes[axis] ?? axis) + more} className="grid gap-2">
      <h4 className="m-0 text-sm/5 font-medium">
        {axes[axis] ?? axis}
        {n ? `, tour ${n}` : ''}
        {pr && head && `, sur la version ${shortRevision(head, [pr.head])}`}
        {more}
      </h4>
      {pr && !grave.length && !omitted && <p className="m-0 text-base text-foreground">Le relecteur refuse cette version sans dire ce qui est grave.</p>}
      {all.map((one, i) => (
        <p key={i} className="m-0 flex max-w-[64ch] gap-2 text-base whitespace-pre-line text-foreground">
          <X aria-hidden className={cn('mt-1 size-4 shrink-0', refused ? 'text-destructive' : 'text-muted-foreground')} />
          <span className="min-w-0">
            <span className="font-medium">{severity(one.severity)}</span> · {one.text}
          </span>
        </p>
      ))}
      {omitted > 0 && !rest && <p className="m-0 text-muted-foreground">{omitted} de plus dans le rapport.</p>}
      {unread.length > 0 && (
        <p className="m-0 break-words text-muted-foreground">
          Non lu : {unread.slice(0, 20).join(', ')}
          {unread.length > 20 && ` et ${unread.length - 20} de plus`}.
        </p>
      )}
    </section>
  );
}

/** What the chosen step has to show. What was reviewed, its version and what its agent answered are of one reading, the `full` one. */
function Panel({ step, order, full, work }: { step: Step; order: OrderRow; full?: FullOrder; work?: () => void }) {
  const { phase, mark, ms, name } = step;
  const checks = phase === 'checking' ? (order.pr?.checks ?? []) : [];
  /** Named one by one, the checks need no sum of them, but for why more of them are waited for. */
  const pieces = checks.length ? step.pieces.filter(({ name, why = '' }) => name !== 'checks.required' || / can still come$/.test(why)) : step.pieces;
  const counts = phase === 'building' ? took(order.tally) : [];
  const reviews = phase === 'reviewing' ? (full?.reviews ?? []) : [];
  const contested = reviews.filter(({ axis }) => full?.evidence.some((piece) => piece.name === `review.${axis}` && isContested(piece)));
  const owed = phase === 'reviewing' ? owedOf(order) : undefined;
  /** Nothing else goes on there: it waits for its owner, will once the checks pass, or ended there. */
  const settles = (mark === 'mine' && objections(order) > 0) || (owed === 'decision' && pieces.some(isContested) && ['mine', 'next', 'stopped'].includes(mark));
  const read = owed === 'nothing' && (mark === 'mine' || (mark === 'next' && order.phase === 'checking'));
  const lead = settles
    ? 'La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.'
    : phase === 'checking' && mark === 'done' && order.caution
      ? 'Les contrôles qui ont tourné sur cette version passent.'
      : mark === 'next' && (owed === 'unsure' || owed === 'decision')
        ? 'Cette étape vient quand les contrôles passent.'
        : (leads[phase][read ? 'done' : mark === 'mine' && owed === 'unsure' ? 'stopped' : mark] ?? leads[phase].next);
  const used = order.cost?.steps[phase];
  const spent = [ms !== undefined && `${span(ms)} en tout`, used && tokens(used)].filter(Boolean).join(' · ');
  return (
    <>
      <h3 className="m-0 flex items-baseline gap-3 text-base font-semibold text-foreground">
        {name}
        {spent && <span className="text-sm/5 font-normal text-muted-foreground tabular-nums">{spent}</span>}
      </h3>
      {/* The findings say it better. */}
      {!(mark === 'bad' && reviews.some(({ findings }) => findings?.length)) && <p className="m-0 max-w-[62ch] text-base text-pretty text-foreground">{lead}</p>}
      {checks.length > 0 && (
        <ul aria-label={order.caution ? 'Contrôles de la PR' : 'Contrôles exigés'} className="m-0 grid list-none gap-1.5 p-0">
          {ordered(checks, ({ state }) => checkTone(state, order)).map(({ name, state }, i) => (
            <Item key={i} tone={checkTone(state, order)}>
              <span className="text-foreground">{name}</span>
              {checkSays[state] && <span className="text-muted-foreground"> · {checkSays[state]}</span>}
            </Item>
          ))}
        </ul>
      )}
      {contested.map((one) => <Found key={one.axis} {...one} notReviewed={null} refused pr={full?.pr} />)}
      {[...new Set(contested.map(({ head }) => head))].map((head) => <Changed key={head} head={head} pr={full?.pr} />)}
      {contested.length > 0 && full?.answer && <Answer text={full.answer} />}
      {reviews.map((one) => <Found key={one.axis} {...one} refused={mark === 'bad'} rest={contested.includes(one)} />)}
      {phase === 'ready' && order.expectations && <Expected all={order.expectations} />}
      {pieces.length > 0 && (
        <ul aria-label="Preuves" className="m-0 grid list-none gap-1.5 p-0">
          {pieces.map((piece) => <Proof key={piece.name} piece={piece} mark={mark} />)}
        </ul>
      )}
      {counts.length > 0 && <p className="m-0 text-muted-foreground">En tout : {counts.join(', ')}.</p>}
      {work && (phase === 'building' || (phase === 'planning' && mark === 'now')) && (
        <Button variant="outline" className="justify-self-start" onClick={work}>
          Voir son travail
        </Button>
      )}
    </>
  );
}

function Journal({ order, now }: { order: FullOrder; now: string }) {
  // A look that changed nothing is no step of the order.
  const facts = order.facts.filter(({ kind, phase }) => kind !== 'pull' || phase);
  const [known] = useState(facts.length);
  const rows = facts.map((fact, i) => (
    <li key={i} className={cn('flex gap-3', i >= known && 'arrive')}>
      <time className="min-w-10 shrink-0 text-muted-foreground tabular-nums">{fact.at !== null && dateLabel(fact.at, now)}</time>
      <span>{factText(fact)}</span>
    </li>
  ));
  const latest = rows.slice(-8).reverse();
  const older = rows.slice(0, -8).reverse();
  return (
    <section aria-label="Journal de l’ordre" className="order-log grid content-start gap-2">
      <h3 className="m-0 text-sm/5 font-medium text-muted-foreground">Journal de l’ordre</h3>
      <ol className="m-0 grid list-none gap-1.5 p-0">{latest}</ol>
      {(older.length > 0 || order.earlier > 0) && (
        <Disclosure summary="Plus ancien" className="border-0">
          <ol className="m-0 grid list-none gap-1.5 p-0">{older}</ol>
          {order.earlier > 0 && <p className="text-muted-foreground">Le début du journal n’est pas affiché.</p>}
        </Disclosure>
      )}
    </section>
  );
}

interface Props {
  order: OrderRow;
  /** What only its own reading has. */
  full?: FullOrder;
  /** The later reading of it, which tells the other work on its files. */
  crossed: OrderRow;
  /** The same as on its line. */
  state: State;
  /** Its agent, when Fleet sees it. */
  member?: Member;
  by: string;
  now: string;
  skew: number;
  /** While nothing is read, nothing is told as going on. */
  offline: boolean;
  /** Opens the terminal of its agent. */
  work?: () => void;
  acts?: ReactNode;
  /** Back to the line of the order. */
  up: () => void;
  /** A link leads to one of its steps. */
  aim?: { step?: StepPhase };
  /** The step that its owner chooses to read. None when they follow the order. */
  looked: (step?: StepPhase) => void;
  /** The link that leads here has its page. */
  arrived: (page: HTMLElement) => void;
  talk?: DiscussionAction;
}

/** One order: where it is, what comes next, its way in five steps, and what the chosen step has to show. */
export function OrderFlow({ order, full, crossed, state: { mark, now: head, then }, member, by, now, skew, offline, work, acts, up, aim, looked, arrived, talk }: Props) {
  const flow = flowOf(order);
  const [first] = useState(head);
  /** The step that the owner chose to read. Without one, the panel follows the order. */
  const [chosen, choose] = useState<StepPhase>();
  const [followed, setFollowed] = useState<Props['aim']>();
  if (aim !== followed) {
    setFollowed(aim);
    if (aim) choose(aim.step === main(flow) ? undefined : aim.step);
  }
  const read = chosen ?? main(flow);
  function look(step: StepPhase) {
    const own = step === main(flow) ? undefined : step;
    choose(own);
    looked(own);
  }
  const page = useRef<HTMLElement>(null);
  const tabs = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    if (aim) arrived(page.current!);
  }, [aim]);
  const way = wayBack(flow, by);
  const { steps, at } = flow;
  const reading = steps.findIndex(({ phase }) => phase === read);
  const who = [by, by, 'GitHub', 'Un autre agent', 'Toi, sur GitHub'];
  const missing = order.phase === 'delivered' ? (full?.missingAtMerge ?? []) : [];
  const caution = cautionOf(order);
  const crossings = crossingsOf(crossed);
  const title = order.title || order.slug;
  const cost = costOf(order);
  const optional = optionalOf(order);
  const left = remarksLeft(order);

  /** Back at the code, the step says what it is for. */
  const called = (i: number) => (i === 1 && at === 1 && order.closedAt === null && flow.from ? 'Correction' : steps[i].name);

  function key(e: KeyboardEvent) {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const to = { ArrowLeft: reading - 1, ArrowRight: reading + 1, Home: 0, End: steps.length - 1 }[e.key];
    if (to !== undefined) {
      const next = steps[Math.max(0, Math.min(steps.length - 1, to))].phase;
      look(next);
      tabs.current?.querySelector<HTMLElement>(`[data-step=${next}]`)?.focus();
    } else if (e.key === 'ArrowUp' || e.key === 'Escape') up();
    else if (e.key === 'ArrowDown') panel.current?.focus();
    else return;
    e.preventDefault();
  }

  return (
    <article ref={page} tabIndex={-1} aria-label={title} className="order-one">
      <div className="flex flex-wrap items-start justify-between gap-x-8 gap-y-3">
        <div className="min-w-0 flex-1 basis-96">
          <h2 key={head} className={cn('m-0 text-2xl font-semibold tracking-tight text-balance text-foreground', head !== first && 'arrive')}>
            {mark === 'running' && <Running className="mr-2.5 inline size-[0.8em] align-[-0.05em]" />}
            {head}
          </h2>
          <p className="mt-0.5 mb-0 max-w-[75ch] text-base text-pretty text-muted-foreground">
            <span className="font-medium text-foreground">{title}.</span> {then}
          </p>
          {(order.closedAt !== null || cost) && (
            <p className="mt-1 mb-0 text-muted-foreground tabular-nums">
              {order.closedAt === null ? `${cost} jusqu’ici` : [`${order.phase === 'delivered' ? 'Fusionné' : 'Abandonné'} ${dated('à', order.closedAt, now)}`, cost].filter(Boolean).join(' · ')}
            </p>
          )}
          {optional && (
            <StatusLabel as="p" tone={optional.tone} className={cn('mt-1 mb-0 max-w-[75ch] break-words', order.closedAt === null && 'text-base', !optional.tone && 'text-muted-foreground')}>
              {optional.words}.
            </StatusLabel>
          )}
          {left && <p className="mt-1 mb-0 text-base text-muted-foreground">{left}.</p>}
        </div>
        <div className="flex flex-wrap items-start gap-2">
          {talk && (
            <Button
              variant="outline"
              onClick={() => {
                const step = called(reading);
                talk.open({
                  label: `${title}, ${step}`,
                  canonical: `order:${order.id} « ${title.replace(/\s+/g, ' ')} » (${order.project}), ${step}`,
                });
              }}
            >
              {talk.label}
            </Button>
          )}
          {acts}
        </div>
      </div>
      {missing.length > 0 && (
        <StatusLabel as="p" tone="warning" className="mt-3 mb-0">
          Fusionné alors qu’il manquait encore ceci : {missing.map(pieceName).join(', ').toLowerCase()}.
        </StatusLabel>
      )}
      {caution && (
        <StatusLabel as="p" tone="warning" className="mt-3 mb-0 max-w-[75ch] text-pretty">
          {caution}
        </StatusLabel>
      )}
      {crossings && (
        <section aria-label="Travaux voisins" className="mt-3 max-w-[75ch] text-pretty text-muted-foreground">
          {crossings.works.length > 0 && (
            <>
              <p className="m-0 text-foreground">D’autres travaux changent les mêmes fichiers. Cela ne retient rien.</p>
              <ul className="m-0 mt-1 grid list-none gap-1 p-0">
                {crossings.works.map(({ name, files }) => (
                  <li key={name} className="break-words">
                    <span className="font-medium text-foreground">{name}</span> : {files}
                  </li>
                ))}
              </ul>
            </>
          )}
          {crossings.more && <p className="mt-1 mb-0">{crossings.more}</p>}
          {crossings.unknown && <p className="mt-1 mb-0">{crossings.unknown}</p>}
        </section>
      )}

      <div className="order-way" data-from={way.from} data-on={way.on || undefined}>
        {/* Once all is given nothing goes back. */}
        {at < 4 && order.closedAt === null && (
          <>
            <i aria-hidden />
            <span>{way.words}</span>
          </>
        )}
      </div>
      <div ref={tabs} role="tablist" aria-label="Étapes" className="order-flow" onKeyDown={key} style={{ '--at': Math.min(at, 4), '--read': reading } as CSSProperties}>
        {steps.map((step, i) => {
          const here = i === at && order.closedAt === null;
          const name = called(i);
          return (
            <Fragment key={step.phase}>
              <button
                type="button"
                role="tab"
                id={`step-${step.phase}`}
                data-step={step.phase}
                data-mark={step.mark}
                data-here={here || undefined}
                // The seconds that go by and what the panel says better are not in its name.
                aria-label={`${name}, ${markSays[step.mark]}`}
                aria-selected={step.phase === read}
                aria-controls="step-panel"
                tabIndex={step.phase === read ? 0 : -1}
                className="order-step"
                onClick={() => look(step.phase)}
              >
                <span className="flex items-center gap-2 text-base font-semibold">
                  <Sign mark={step.mark} ask={asks(order)} />
                  <span className="min-w-0 truncate" data-part="step-name">{name}</span>
                  {here && !offline && (
                    <span data-part="step-time" className="ml-auto text-sm/5 font-normal whitespace-nowrap">
                      <Since at={sinceOf(order)} skew={skew} />
                    </span>
                  )}
                </span>
                <span className="mb-1.5 text-muted-foreground">{who[i]}</span>
                <Lines step={step} order={order} member={offline ? undefined : member} skew={skew} />
              </button>
              {i < steps.length - 1 && <i aria-hidden className="order-link" data-done={i < at || undefined} />}
            </Fragment>
          );
        })}
        {order.closedAt === null && <i aria-hidden className="order-cursor" data-mine={isMine(order) || undefined} />}
        <i aria-hidden className="order-read" />
      </div>

      <div className="order-under">
        <section
          ref={panel}
          id="step-panel"
          role="tabpanel"
          tabIndex={0}
          aria-labelledby={`step-${read}`}
          className="grid content-start gap-3 rounded-sm outline-none"
          onKeyDown={(e) => {
            if (e.key !== 'Escape' || e.defaultPrevented) return;
            e.preventDefault();
            tabs.current?.querySelector<HTMLElement>('[aria-selected=true]')?.focus();
          }}
        >
          <Panel step={steps[reading]} order={order} full={full} work={work} />
        </section>
        {full && <Journal order={full} now={now} />}
      </div>
    </article>
  );
}

/** The five marks of an order on its line, for who sees them. The words are said beside. */
export function Marks({ flow, ask }: { flow: Flow; ask: boolean }) {
  return (
    <span aria-hidden className="order-marks">
      {flow.steps.map(({ phase, mark }) => <Sign key={phase} mark={mark} ask={ask} />)}
    </span>
  );
}
