import { ArrowUpRight, Check, Minus, X } from 'lucide-react';
import { useId, useState, type ReactNode, type Ref, type SVGProps } from 'react';
import { StatusLabel, StatusMark, type Tone } from '#components/status-label';
import { Running } from '#components/turning';
import { Button, usePast, type Variant } from '#components/ui/button';
import { cn } from '#lib/utils';
import type { Member, Scope } from './desktop';
import { canReadCheckName, orderCheckTarget } from './checkLogs';
import { FailedCheckRow, type CheckLogNewer } from './CheckLog';
import { age, axes, contestedIn, expectationNames, factText, fails, isContested, isGiven, isStarting, pieceName, say, severity, sinceOf, took, type Check as Required, type Expectation, type FullOrder, type OrderRow, type Piece } from './factory';
import { crossingsOf, objections, owedOf, sameVersion, waived, type Flow, type Heard, type Mark, type Place, type Step, type StepPhase } from './flow';
import { Exactly } from './ProposalDetail';
import { ToFiles } from './PullSection';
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

/** The state of a step, on the line of its order. */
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

/** Fleet has looked at a PR three times by then: its owner left it as it was. */
const patience = 60_000;

/**
 * Opens the PR on GitHub. The merge itself stays there: where the act has room for words, it says that it waits for it.
 * It is not off meanwhile, and opens the PR again.
 */
export function PullButton({ pr, merge, verb, variant = 'outline', short, className }: { pr: Pick<NonNullable<OrderRow['pr']>, 'number' | 'url'>; merge: boolean; verb?: string; variant?: Variant; short?: boolean; className?: string }) {
  const { activate, failure } = useWebLink(pr.url);
  const [asked, ask] = useState<{ since: number; last: number }>();
  const lasts = usePast(asked?.since, 300);
  const over = usePast(asked?.last, patience);
  const waits = merge && !short && lasts && !over && !failure;
  return (
    <>
      <Button
        variant={variant}
        role="link"
        className={cn('whitespace-nowrap', short && 'py-0.25', className)}
        onKeyDown={(e) => {
          if (e.repeat && /^(Enter| )$/.test(e.key)) e.preventDefault();
        }}
        onClick={() => {
          const now = Date.now();
          ask({ since: waits ? asked!.since : now, last: now });
          activate();
        }}
      >
        {waits ? (
          <>
            <Running className="[--rest:color-mix(in_srgb,currentColor_30%,transparent)] [--running:currentColor]" />
            <span>
              Attend GitHub…<span className="sr-only"> Ouvrir à nouveau la PR #{pr.number}</span>
            </span>
          </>
        ) : (
          <span>
            {verb ?? (merge ? 'Fusionner' : 'Ouvrir')}
            <span className={short ? 'sr-only' : undefined}> #{pr.number}</span>
            {!short && <span data-part="where"> sur GitHub</span>}
          </span>
        )}
        <ArrowUpRight aria-hidden className="size-4" />
      </Button>
      {failure}
    </>
  );
}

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

/** The sign of a state. What is to come has a point, and nothing to say yet. What is done and left to read has one in ink. */
export type Look = Tone | 'next' | 'read';

/** The sign of a line. One that changes under the eye is drawn in its place: a check that is given, a review that objects. */
export function Sigil({ tone, className }: { tone: Look; className?: string }) {
  const [was, keep] = useState(tone);
  const [changed, change] = useState(false);
  if (was !== tone) {
    keep(tone);
    change(true);
  }
  if (tone === 'next' || tone === 'read') return <i aria-hidden data-tone={tone} className={cn('order-next', className)} />;
  return <StatusMark tone={tone} className={cn(changed && 'drawn', className)} />;
}

const rank: Look[] = ['destructive', 'warning', 'running', 'next', 'success', 'muted'];
/** What failed first, then what goes on. */
const ordered = <T,>(all: T[], tone: (one: T) => Look) => [...all].sort((a, b) => rank.indexOf(tone(a)) - rank.indexOf(tone(b)));

const checkTones: Record<Required['state'], Look> = { passed: 'success', failed: 'destructive', skipped: 'destructive', running: 'running', missing: 'next', unread: 'next' };
/** Skipped, a check that nothing requires refuses nothing. */
const checkTone = (state: Required['state'], { caution }: OrderRow): Look => (state === 'skipped' && caution ? 'muted' : checkTones[state]);
const checkSays: Record<Required['state'], string> = {
  passed: 'réussi', failed: 'en échec', skipped: 'sauté', running: 'en cours', missing: 'pas lancé', unread: 'à relire',
};
/** A review that only its agent answered is for its owner to settle, as long as the order waits for them. */
const toneOf = (piece: Piece, mark: Mark): Look =>
  fails(piece) ? 'destructive' : isGiven(piece) ? 'success' : piece.state === 'unread' ? 'muted' : mark === 'mine' && isContested(piece) ? 'warning' : / runs$/.test(piece.why ?? '') ? 'running' : 'next';

/** One line of a part: its sign, its name, what is said of it at the right, and under them what is longer. */
export function Fact({ tone, name, says, children }: { tone: Look; name: ReactNode; says?: ReactNode; children?: ReactNode }) {
  return (
    <li>
      <Sigil tone={tone} />
      <span data-part="name">{name}</span>
      {says && <span data-part="says">{says}</span>}
      {children && <span data-part="why">{children}</span>}
    </li>
  );
}

/** A part of the page of an order, where one of its steps leads. What it holds can say more itself in `header` or `slot` beside its title. */
export function Part({ step, name, says, header, slot, children }: { step?: string; name: string; says?: ReactNode; header?: ReactNode; slot?: Ref<HTMLDivElement>; children?: ReactNode }) {
  const id = useId();
  return (
    <section data-part="order-part" data-step={step} data-target={step ?? name} aria-labelledby={id}>
      <div>
        <h2 id={id} tabIndex={-1}>{name}</h2>
        {says && <p>{says}</p>}
        {header}
        {slot && <div ref={slot} className="contents" />}
      </div>
      {children}
    </section>
  );
}

const stands: Record<Expectation['state'], [Look, string]> = { shown: ['success', 'montré'], contradicted: ['destructive', 'contredit'], unchecked: ['warning', 'non vérifié'] };
const unheard: Record<Exclude<Heard, 'read'>, [Look, string]> = { next: ['next', 'à venir'], again: ['muted', 'à relire'], never: ['muted', 'sans réponse'] };
/** What the review says of all that the owner expected: the worst of it, once it is heard. */
export function standOf(all: Expectation[], heard: Heard): [Look, string] {
  const worst = (['contradicted', 'unchecked', 'shown'] as const).find((one) => all.some(({ state }) => state === one)) ?? 'unchecked';
  return heard === 'read' ? stands[worst] : unheard[heard];
}
const hears: Record<Heard, string> = {
  next: 'que la relecture vérifiera',
  read: 'd’après la relecture',
  again: 'que Fleet relit avec la PR',
  never: 'sans réponse de la relecture',
};

/** The expectations list alone, for `ResultSection`. */
export function Expectations({ all, heard }: { all: Expectation[]; heard: Heard }) {
  return (
    <ul aria-label="Tes attentes" className="order-facts">
      {all.map(({ name, text, state, place }) => {
        const [tone, says] = heard === 'read' ? stands[state] : unheard[heard];
        return (
          <Fact
            key={name}
            tone={tone}
            name={
              <>
                <span className="text-muted-foreground">{expectationNames[name] ?? name} :</span> {text}
              </>
            }
            says={(heard === 'read' || heard === 'again') && [says, place?.replace(/:(\d+)$/, ', ligne $1')].filter(Boolean).join(', ')}
          />
        );
      })}
    </ul>
  );
}

export const resultHeard = (heard: Heard) => `tes attentes, ${hears[heard]}`;

function Proofs({ pieces, mark }: { pieces: Piece[]; mark: Mark }) {
  if (!pieces.length) return null;
  return (
    <ul aria-label="Preuves" className="order-facts">
      {pieces.map((piece) => (
        <Fact
          key={piece.name}
          tone={toneOf(piece, mark)}
          name={pieceName(piece.name)}
          says={piece.state === 'declared' ? 'dit par l’agent' : piece.state === 'unread' ? 'à relire' : isGiven(piece) ? 'acquis' : undefined}
        >
          {/* What the agent wrote of its own piece is long, and in its own words: the PR has it. */}
          {!isGiven(piece) && piece.why && say(piece.why)}
        </Fact>
      ))}
    </ul>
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
interface Shown {
  step: Step;
  order: OrderRow;
}

const said = ({ phase, mark }: Step) => leads[phase][mark] ?? leads[phase].next;
/** Before a step starts, all that it owes is said in one sentence. */
const quiet = ({ mark, pieces }: Step) => mark === 'next' && pieces.every((piece) => !isGiven(piece) && !isContested(piece) && !fails(piece));

/** Its agent is there, as far as the daemon says. */
const isThere = ({ thread }: OrderRow) => !!thread && !['starting', 'failed'].includes(thread);
/** Which of its two steps the plan is at: its agent starts, then writes it. */
export const planAt = ({ mark }: Step, order: OrderRow) => (mark === 'now' || mark === 'mine' ? `étape ${isThere(order) ? 2 : 1} sur 2` : undefined);

/** A start that goes on longer than most of them. */
function Slow({ since, skew }: { since: number; skew: number }) {
  return useSecond() + skew - since < 30_000 ? null : (
    <p role="status" className="arrive m-0 text-muted-foreground">
      Plus long que d’habitude. Fleet essaie encore tout seul, tu n’as rien à faire.
    </p>
  );
}

/** The plan, as long as no version follows from it: its agent, that Fleet starts, then what it writes. The one that it is at has the `look` of its step. */
export function Plan({ step, look, order, by, skew, offline }: Shown & { look: Look; by: string; skew: number; offline: boolean }) {
  const starts = !offline && isStarting(order);
  const agent = by === 'Son agent' ? 'son agent' : by;
  const there = isThere(order) || step.mark === 'done';
  const asked = 'Lire le code concerné et écrire le plan';
  return (
    <Part step="planning" name={step.name} says={step.mark === 'now' ? 'pas encore écrit' : said(step)}>
      <ul aria-label="Étapes du plan" className="order-facts">
        <Fact
          tone={there ? 'success' : look}
          name={there ? `${by} lancé` : <b>{starts ? 'Fleet lance' : 'Lancer'} {agent}</b>}
          says={starts && <Since at={sinceOf(order)} skew={skew} />}
        />
        {step.pieces.map((piece) => (
          <Fact
            key={piece.name}
            tone={isGiven(piece) || fails(piece) ? toneOf(piece, step.mark) : there ? look : 'next'}
            name={isGiven(piece) ? pieceName(piece.name) : there ? <b>{asked}</b> : asked}
          >
            {!isGiven(piece) && piece.why && say(piece.why)}
          </Fact>
        ))}
      </ul>
      {starts && <Slow since={sinceOf(order)} skew={skew} />}
    </Part>
  );
}

/** The other live work on the files of an order. */
function Crossings({ works, more, unknown }: NonNullable<ReturnType<typeof crossingsOf>>) {
  return (
    <section aria-label="Travaux voisins" className="max-w-(--line) text-pretty text-muted-foreground">
      {works.length > 0 && (
        <>
          <p className="m-0 text-foreground">D’autres travaux changent les mêmes fichiers. Cela ne retient rien.</p>
          <ul className="m-0 mt-1 grid list-none gap-1 p-0">
            {works.map(({ name, files }) => (
              <li key={name} className="break-words">
                <span className="font-medium text-foreground">{name}</span> : {files}
              </li>
            ))}
          </ul>
        </>
      )}
      {more && <p className="mt-1 mb-0">{more}</p>}
      {unknown && <p className="mt-1 mb-0">{unknown}</p>}
    </section>
  );
}

/** The files of the version, as `children`, which count themselves in the `slot`, and the commit that they are of. What it still owes comes over them. */
export function Change({ step, order, crossed, head, slot, draft, children }: Shown & { crossed: OrderRow; head?: string; slot: Ref<HTMLDivElement>; draft?: ReactNode; children?: ReactNode }) {
  const { pr } = order;
  const owed = step.pieces.filter((piece) => !isGiven(piece));
  const crossings = crossingsOf(crossed);
  /** Its agent pushed since, or Fleet did not see it yet. While a version is being written, that goes without saying. */
  const apart = step.mark === 'done' && head && pr?.head && head !== pr.head;
  return (
    <Part step="building" name={pr || order.tally.versions > 0 ? 'Changement' : step.name} says={children || (pr && step.mark === 'done') ? undefined : said(step)} slot={slot}>
      {pr && <Proofs pieces={owed} mark={step.mark} />}
      {apart && <p className="m-0">Ces fichiers sont ceux de {shortRevision(head, [pr.head])}. Les contrôles et la relecture portent sur {shortRevision(pr.head!, [head])}.</p>}
      {crossings && <Crossings {...crossings} />}
      {children ?? (pr && <ToFiles pull={pr} />)}
      {draft}
    </Part>
  );
}

/** What GitHub checked of the version, then what nothing asks for. */
export function Checks({
  step,
  order,
  caution,
  scope,
  newer,
}: Shown & { caution?: string; scope?: Scope; newer?: CheckLogNewer }) {
  const all = order.pr?.checks ?? [];
  /** Two apps can give a check the same name. */
  const checks = all.map((check, i) => ({ ...check, key: `${check.name} ${all.slice(0, i).filter(({ name }) => name === check.name).length}` }));
  /** Named one by one, the checks need no sum of them, but for why more of them are waited for. */
  const pieces = checks.length ? step.pieces.filter(({ name, why = '' }) => (name === 'checks.required' ? / can still come$/.test(why) : true)) : step.pieces;
  const optional = order.pr?.optional;
  const optionalFailed = (optional?.failed ?? []).map((name, i, list) => ({
    name,
    key: `${name} ${list.slice(0, i).filter((n) => n === name).length}`,
  }));
  const failedCounts = new Map<string, number>();
  for (const { name, state } of all) {
    if (state === 'failed') failedCounts.set(name, (failedCounts.get(name) ?? 0) + 1);
  }
  for (const name of optional?.failed ?? []) failedCounts.set(name, (failedCounts.get(name) ?? 0) + 1);
  const again = step.mark === 'done' && order.stale;
  const plain = step.mark === 'done' && checks.length > 0;
  /** Before a version, GitHub has nothing to say of it. */
  const early = step.mark === 'next' && !checks.length && !pieces.some(fails);
  const logTarget = scope?.board.desktop.checkLog ? orderCheckTarget(order) : null;
  const checksUrl = logTarget && order.pr ? `${order.pr.url.replace(/\/+$/, '')}/checks` : null;
  return (
    <Part step="checking" name={step.name} says={again ? 'Fleet relit la PR, et ses contrôles avec elle.' : plain ? undefined : step.mark === 'done' && order.caution ? 'Les contrôles qui ont tourné sur cette version passent.' : said(step)}>
      {checks.length > 0 && (
        <ul aria-label={order.caution ? 'Contrôles de la PR' : 'Contrôles exigés'} className="order-facts">
          {ordered(checks, ({ state }) => checkTone(state, order)).map(({ key, name, state }) => {
            /** What passed on an earlier reading is read once more. */
            const unread = state === 'unread' || (state === 'passed' && order.stale);
            if (logTarget && scope && state === 'failed' && canReadCheckName(name)) {
              return (
                <FailedCheckRow
                  key={key}
                  scope={scope}
                  target={logTarget}
                  name={name}
                  fallbackUrl={checksUrl}
                  sharedName={(failedCounts.get(name) ?? 0) > 1}
                  status={checkSays.failed}
                  newer={newer}
                />
              );
            }
            return <Fact key={key} tone={unread ? 'muted' : checkTone(state, order)} name={name} says={checkSays[unread ? 'unread' : state]} />;
          })}
        </ul>
      )}
      {!early && <Proofs pieces={pieces} mark={step.mark} />}
      {caution && (
        <StatusLabel as="p" tone="warning" className="m-0 max-w-(--line) text-pretty">
          {caution}
        </StatusLabel>
      )}
      {optional && (optional.failed.length > 0 || optional.running || !optional.whole) && (
        <>
          <h3>Facultatifs</h3>
          <ul aria-label="Contrôles facultatifs" className="order-facts">
            {optionalFailed.map(({ key, name }) =>
              logTarget && scope && canReadCheckName(name) ? (
                <FailedCheckRow
                  key={key}
                  scope={scope}
                  target={logTarget}
                  name={name}
                  fallbackUrl={checksUrl}
                  sharedName={(failedCounts.get(name) ?? 0) > 1}
                  status="en échec"
                  newer={newer}
                />
              ) : (
                <Fact key={key} tone="destructive" name={name} says="en échec" />
              ),
            )}
            {optional.more > 0 && <Fact tone="destructive" name={`${optional.more} de plus`} says="en échec" />}
            {optional.running && <Fact tone="running" name="D’autres" says="en cours" />}
            {!optional.whole && <Fact tone="warning" name="Les autres" says="pas encore lus" />}
          </ul>
        </>
      )}
    </Part>
  );
}

/** From the version that a review read to the one now proposed. Two dots compare them as they are, also after a rebase. */
export function Changed({ head, pr }: { head?: string; pr?: OrderRow['pr'] }) {
  if (!head || !pr?.head) return null;
  if (head === pr.head) return <p className="m-0">Le code n’a pas changé depuis la version {shortRevision(head, [])}.</p>;
  return (
    <p className="m-0">
      <WebLink
        href={`${pr.url.replace(/\/pull\/\d+.*$/, '')}/compare/${head}..${pr.head}`}
        text={`Ce qui a changé depuis, de ${shortRevision(head, [pr.head])} à ${shortRevision(pr.head, [head])}`}
      />
    </p>
  );
}

/** The words of the agent as it wrote them, read as no page. Any space shows as one, and what would not show is named. */
export function Answer({ text, by }: { text: string; by?: string }) {
  const who = by && by !== 'Son agent' ? by : 'son agent';
  const name = by ? `Réponse de ${who}, non vérifiée` : 'Ce que répond son agent, sans vérification';
  const Heading = by ? 'h4' : 'h3';
  return (
    <section aria-label={name} className="order-found">
      <Heading>{name}</Heading>
      <p className="border-l-2 border-border pl-4 whitespace-pre-wrap">
        <Exactly text={text.replace(/[\t\p{Zs}]/gu, ' ')} />
      </p>
    </section>
  );
}

/**
 * What a review found. With its `pr`, only what its owner has to settle: what it calls grave, or all that it says when
 * it refuses, calls nothing so and came whole. Its `rest` is said after.
 */
export function Found({ axis, round: n, head, findings, questions, notReviewed, omitted, refused, pr, rest, inCard }: Review & { refused: boolean; pr?: OrderRow['pr']; rest?: boolean; inCard?: boolean }) {
  const found = [...(findings ?? []), ...(questions ?? [])];
  const grave = found.filter(({ severity }) => severity === 'high');
  const blocks = grave.length || omitted ? grave : found;
  const all = pr ? blocks : rest ? found.filter((one) => !blocks.includes(one)) : found;
  const unread = notReviewed ?? [];
  if (!all.length && !unread.length && !pr) return null;
  const more = rest ? ', le reste' : '';
  const heading = inCard
    ? `Relecture ${axis === 'threat' ? 'de sécurité' : axis === 'logic' ? 'de la logique' : axes[axis] ?? axis}`
    : axes[axis] ?? axis;
  const Heading = inCard ? 'h4' : 'h3';
  return (
    <section aria-label={(axes[axis] ?? axis) + more} className="order-found">
      <Heading>
        {heading}
        {n ? `, tour ${n}` : ''}
        {pr && head && `, sur la version ${shortRevision(head, [pr.head])}`}
        {more}
      </Heading>
      {pr && !grave.length && !omitted && <p>Le relecteur refuse cette version sans dire ce qui est grave.</p>}
      {all.length > 0 && (
        <ul>
          {all.map((one, i) => (
            <li key={i}>
              <b>
                {refused && blocks.includes(one) && <Sigil tone="destructive" className="-mt-0.5 mr-2 inline" />}
                {severity(one.severity)}
              </b>
              <p className="whitespace-pre-line">{one.text}</p>
            </li>
          ))}
        </ul>
      )}
      {omitted > 0 && !rest && <p className="text-muted-foreground">{omitted} de plus dans le rapport.</p>}
      {unread.length > 0 && (
        <p className="break-words text-muted-foreground">
          Non lu : {unread.slice(0, 20).join(', ')}
          {unread.length > 20 && ` et ${unread.length - 20} de plus`}.
        </p>
      )}
    </section>
  );
}

/** The round of a review that runs. */
const goesOn = ({ why = '' }: Piece) => /^round (\d+) runs$/.exec(why)?.[1];
/** What became of a review, in a few words: its line. */
function reviewSays(piece: Piece, round?: number | null) {
  const n = contestedIn(piece);
  if (n) return n > 1 ? `${n} objections contestées` : 'une objection contestée';
  if (piece.state === 'declared') return 'dit par l’agent';
  if (piece.state === 'unread') return 'à relire';
  if (!isGiven(piece)) return goesOn(piece) && `tour ${goesOn(piece)}, en cours`;
  return round ? `tour ${round}, rien de bloquant` : 'acquis';
}

/** What another model says of the version. What was reviewed, its version and what its agent answered are of one reading, the `full` one. */
export function Reviews({ step, order, full, inCard }: Shown & { full?: FullOrder; inCard?: boolean }) {
  const { mark, pieces } = step;
  const reviews = full?.reviews ?? [];
  const contested = reviews.filter(({ axis }) => full?.evidence.some((piece) => piece.name === `review.${axis}` && isContested(piece)));
  /** Its last round, when that is what gave the piece. */
  const roundOf = ({ name, state }: Piece) =>
    full && sameVersion(full, order) && full.evidence.some((piece) => piece.name === name && piece.state === state) ? reviews.find(({ axis }) => name === `review.${axis}`)?.round : undefined;
  const owed = owedOf(order);
  /** Nothing else goes on there: it waits for its owner, will once the checks pass, or ended there. */
  const settles = (mark === 'mine' && objections(order) > 0) || (owed === 'decision' && pieces.some(isContested) && ['mine', 'next', 'stopped'].includes(mark));
  const read = owed === 'nothing' && (mark === 'mine' || (mark === 'next' && order.phase === 'checking'));
  const lead = settles
    ? 'La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.'
    : mark === 'next' && (owed === 'unsure' || owed === 'decision')
      ? 'Cette étape vient quand les contrôles passent.'
      : leads.reviewing[read ? 'done' : mark === 'mine' && owed === 'unsure' ? 'stopped' : mark] ?? leads.reviewing.next;
  const rest = reviews.map((one) => <Found key={one.axis} {...one} refused={mark === 'bad'} rest={contested.includes(one)} />);
  const lifted = waived(order);
  return (
    <Part step="reviewing" name={step.name} says={mark === 'done' ? 'par un autre modèle' : lead}>
      {!quiet(step) && (
        <ul aria-label="Relectures" className="order-facts">
          {pieces.map((piece) => (
            <Fact key={piece.name} tone={toneOf(piece, mark)} name={axes[piece.name.replace('review.', '')] ?? pieceName(piece.name)} says={reviewSays(piece, roundOf(piece))}>
              {!isGiven(piece) && !isContested(piece) && !goesOn(piece) && piece.why && say(piece.why)}
            </Fact>
          ))}
        </ul>
      )}
      {lifted > 0 && (
        <StatusLabel as="p" tone="warning" className="m-0 max-w-(--line) text-pretty">
          Le Chief a levé {lifted > 1 ? `${lifted} objections graves` : 'une objection grave'} à ta place, en répondant à son agent.
        </StatusLabel>
      )}
      {!inCard && contested.map((one) => <Found key={one.axis} {...one} notReviewed={null} refused pr={full?.pr} />)}
      {!inCard && [...new Set(contested.map(({ head }) => head))].map((head) => <Changed key={head} head={head} pr={full?.pr} />)}
      {!inCard && contested.length > 0 && full?.answer && <Answer text={full.answer} />}
      {rest}
    </Part>
  );
}

/** How the order went: what came before its version, and what it took. What happened is told in its talk. */
export function Course({ flow: { steps: [plan, code] }, order, started }: { flow: Flow; order: OrderRow; started: boolean }) {
  const counts = took(order.tally);
  if (!started && !counts.length) return null;
  return (
    <Part step={started ? 'planning' : undefined} name="Parcours" says={counts.length ? `En tout : ${counts.join(', ')}.` : undefined}>
      {started && <Proofs pieces={[...plan.pieces, ...code.pieces.filter(isGiven)]} mark={plan.mark} />}
    </Part>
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
