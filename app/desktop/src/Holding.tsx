import { ArrowUpRight, CornerDownLeft, MessageSquare } from 'lucide-react';
import { useEffect, useId, useState, type MouseEvent, type ReactNode, type Ref, type RefObject } from 'react';
import { Command } from '#components/command';
import { Button, useFalls, useFollowed, type Wait } from '#components/ui/button';
import { Textarea } from '#components/ui/textarea';
import { matches, targetOf } from './AgentDialogue';
import { dated, hostOf, inSentence, unsent } from './board';
import { hears, isFinished, type Member, type Scope } from './desktop';
import { cachePrefix, exchange, operationId, type AgentTarget } from './dialogue';
import { draftAt, Unkept } from './draft';
import { silence } from './facts';
import type { FullOrder, OrderRow } from './factory';
import { refusedBeforeSending, type OrderActs } from './FactoryLine';
import { holdOf, silentSince, waysOut, type Cause, type Does, type Hold, type Way } from './holds';
import type { Place } from './flow';
import { Fact, Part } from './OrderFlow';
import { host } from './phone';
import { until, WaitingLine, whyNot } from './waiting-line';
import { useWebLink } from './WebLink';
import { limited } from './writing';

const command = /Mac|iP/.test(navigator.userAgent) ? '⌘' : 'Ctrl';

interface Held {
  scope: Scope;
  order: OrderRow;
  /** Its agent, when Fleet sees it. */
  member?: Member;
  acts: OrderActs;
  offline: boolean;
  /** The hour that the dates are told from. */
  now: string;
  /** Opens the page of a new work. */
  start?: () => void;
  /** The order is to be read again. */
  acted: () => void;
  /** Its agent has what its owner wrote. */
  onSent: () => void;
}

/** Where the agent of an order is written to, once it hears. */
export const agentOf = (scope: Scope, member?: Member) =>
  scope.board.desktop.agentSend && member?.generation && !isFinished(member) && hears(member)
    ? targetOf(scope, { memberId: member.id, generation: member.generation, privateRoot: member.privateRoot ?? null })
    : null;

/** Delivers one agent message with idempotent receipt check on lost reply. */
export async function deliverAgentMessage({
  scope, target, operation, message, says, told,
}: {
  scope: Scope;
  target: AgentTarget;
  operation: string;
  message: string;
  says: string;
  told: (wait?: Wait) => void;
}) {
  const request = { target, epoch: scope.board.desktop.feed.cursor.epoch, operation };
  const { message: confirmed } = await until(exchange(scope, 'agent-message', { ...request, message }), {
    says,
    told,
    certain: refusedBeforeSending,
    async receipt() {
      const found = await exchange(scope, 'agent-message', request);
      return found.message ? found : undefined;
    },
  });
  if (!confirmed || !matches(target, confirmed) || confirmed.operation !== operation || confirmed.message !== message) {
    throw new Error();
  }
  return confirmed;
}

/** What holds an order, as its page says it. */
export const heldBy = (cause: Cause, { scope, order, full, member, by, now, start }: Pick<Held, 'scope' | 'order' | 'member' | 'now' | 'start'> & { full?: FullOrder; by: string }) =>
  holdOf(cause, order, full, {
    by, host: order.held?.machine ?? hostOf(scope.target), at: (ms) => dated('à', ms, now), read: Date.parse(now),
    acts: !!scope.board.desktop.lines, writes: !!agentOf(scope, member), starts: !!start,
    session: member?.session ?? undefined, jumps: !!scope.board.desktop.jump, phone: host !== undefined,
  });

/** What its owner tells its agent before it goes on. This device keeps it until both have left. */
interface Hint {
  text: string;
  /** Of the message that has it: sent again, it is the same one. */
  operation?: string;
  /** The agent that it went to. Another one has nothing of it. */
  to?: string;
  /** That agent has it. */
  sent?: boolean;
}
const hintAt = (scope: Scope, { id }: OrderRow) => draftAt<Hint>(`${cachePrefix(scope)}order:${id}:hint:draft`);

/** Where it was read, and when. */
function Seen({ says, url, open }: { says: string; url?: string; open?: () => void }) {
  const { activate, failure } = useWebLink(url);
  const leads = url ? activate : open;
  if (!leads) return <p data-part="seen">{says}</p>;
  return (
    <div data-part="seen">
      <Button variant="link" role={url ? 'link' : undefined} className="gap-1 border-0 p-0 text-left text-[0.78125rem]/4.5 font-normal" onClick={leads}>
        {says}
        {url && <ArrowUpRight aria-hidden className="size-3.5" />}
      </Button>
      {failure}
    </div>
  );
}

async function showTerminal(scope: Scope, session: string, tell: (result: { says?: string; problem?: string }) => void) {
  tell({});
  try {
    await exchange(scope, 'jump', { session });
    tell({ says: `Son terminal est affiché dans herdr${scope.target === 'local' ? '' : `, sur ${scope.target}`}.` });
  } catch (error) {
    tell({ problem: error === 'rejected' ? 'Cet agent n’a pas de terminal ouvert.' : 'Son terminal n’a pas pu être affiché.' });
  }
}

interface Row extends Held {
  way: Way;
  /** The likeliest: its act is the one that is filled. */
  main: boolean;
}

/** One way out: its name, its command, what its act waits for, then the act. */
function Out({ scope, order, member, acts, offline, now, start, acted, way: { name, says, command, does }, main }: Row) {
  const id = useId();
  const link = useWebLink(does?.act === 'open' ? does.url : undefined);
  /** What came of the last press. */
  const [told, tell] = useState<{ says?: string; problem?: string }>({});
  const own = does && does.act === acts.about ? acts : undefined;
  const look = { variant: main ? 'default' : 'outline', 'aria-describedby': id } as const;

  async function read() {
    tell({});
    try {
      const found = await exchange(scope, 'orders', { order: order.id });
      tell({ says: `Ordre relu ${dated('à', found.at, now)}.` });
      acted();
    } catch (error) {
      tell({ problem: `${whyNot(error)}.` });
    }
  }
  const acting = (does?: Does): ReactNode => {
    switch (does?.act) {
      case 'retry':
        return (
          <Button {...look} atOnce {...acts.during('retry', 'Relance…')} onClick={() => acts.send({ act: 'retry', id: order.id }, does.says)}>
            {does.label}
          </Button>
        );
      case 'abandon':
        return (
          <Button {...look} ref={acts.stopping} aria-haspopup="dialog" {...acts.during('abandon', 'Abandon…')} onClick={() => acts.ask('abandon', does)}>
            {does.label}
          </Button>
        );
      case 'open':
        return (
          <Button {...look} role="link" onClick={link.activate}>
            {does.label}
            <ArrowUpRight aria-hidden className="size-4" />
          </Button>
        );
      case 'jump':
        return (
          <Button {...look} disabled={offline} onClick={() => showTerminal(scope, member!.session!, tell)}>
            Ouvrir son terminal
          </Button>
        );
      case 'start':
        return (
          <Button {...look} onClick={start}>
            Nouveau travail
          </Button>
        );
      case 'look':
        return (
          <Button {...look} disabled={offline} during="Lecture…" onClick={read}>
            Vérifier
          </Button>
        );
    }
  };
  return (
    <li className="order-way" data-command={command !== undefined || undefined}>
      <h3 id={id}>{name}</h3>
      {command !== undefined && says && <p>{says}</p>}
      {command !== undefined && <Command text={command} of={name} />}
      <WaitingLine wait={own?.wait} problem={own?.problem ?? told.problem}>
        <p aria-live="polite">{told.says ?? (command === undefined && says)}</p>
      </WaitingLine>
      {acting(does)}
      {link.failure}
    </li>
  );
}

const nudge = 'Où en es-tu ? Reprends le travail si tu peux.';

/** A running agent cannot be retried. The same silence gets the same message, even after a lost reply. */
export function Silent(props: Pick<Held, 'scope' | 'member' | 'offline' | 'onSent'>) {
  const { member } = props;
  const at = silentSince(member);
  const falls = useFalls(at);
  if (!at || !member) return null;
  return <Quiet key={JSON.stringify([member.id, member.generation, at])} {...props} member={member} at={at} falls={falls} />;
}

function Quiet({ scope, member, at, falls, offline, onSent }: Pick<Held, 'scope' | 'offline' | 'onSent'> & { member: Member; at: string; falls: (e: MouseEvent) => boolean }) {
  const title = useId();
  const target = agentOf(scope, member);
  const kept = draftAt<{ at: string; operation: string; sent?: boolean }>(`${cachePrefix(scope)}agent:${JSON.stringify(target)}:wake:draft`);
  const last = kept.use();
  const [problem, fail] = useState('');
  const [terminal, tell] = useState<{ says?: string; problem?: string }>({});
  const jump = host === undefined && scope.board.desktop.jump && member.session;
  const sent = last?.at === at && last.sent;
  const name = silence(member.activity, scope.board.at).replace('Sans activité', 'Plus rien ne bouge');
  async function wake() {
    if (!target || sent) return;
    const operation = last?.at === at ? last.operation : operationId();
    kept.set({ at, operation });
    fail('');
    try {
      const { message } = await exchange(scope, 'agent-message', { target, epoch: scope.board.desktop.feed.cursor.epoch, operation, message: nudge });
      if (!message || !matches(target, message) || message.operation !== operation || message.message !== nudge) throw new Error();
      if (kept.get()?.operation === operation) kept.set({ at, operation, sent: true });
      onSent();
    } catch (error) {
      fail(`Envoi non confirmé : ${inSentence(whyNot(error))}.`);
    }
  }
  return (
    <section aria-labelledby={title} className="order-held grid gap-2 text-sm/5" onClickCapture={(e) => falls(e) && e.stopPropagation()}>
      <h3 id={title} className="font-semibold">{name}</h3>
      <p>Une commande prend peut-être du temps. Vérifie son terminal sur {hostOf(scope.target)}.</p>
      {target && <p>Relancer lui envoie ce message : « {nudge} »</p>}
      <div className="flex flex-wrap gap-2">
        {target && <Button variant="default" className="phone:min-h-11" disabled={offline || scope.disabled || scope.board.paused || !!sent} atOnce during="Relance…" onClick={wake}>Relancer</Button>}
        {jump && <Button variant="outline" className="phone:min-h-11" disabled={offline} onClick={() => showTerminal(scope, jump, tell)}>Ouvrir son terminal</Button>}
      </div>
      <p role="status" className="empty:hidden">{terminal.says ?? terminal.problem}</p>
      <p role="status" className="empty:hidden">{sent ? 'Message envoyé. Fleet attend un signe de son agent.' : problem}</p>
    </section>
  );
}

/** What unblocks its agent, in the words of its owner, who can also say nothing. `late` once the work went on without them. */
function Hinted({ scope, order, member, acts, offline, onSent, way: { name, says, does }, main, late }: Row & { late: boolean }) {
  const id = useId();
  const kept = hintAt(scope, order);
  const hint = kept.use();
  const [sending, follow] = useFollowed();
  const [wait, tell] = useState<Wait>();
  const [problem, fail] = useState('');
  const { tip = '', proposes = '', says: goesOn = '' } = does?.act === 'hint' ? does : {};
  const text = hint?.text ?? proposes;
  const words = text.trim();
  const heavy = limited(words, { bytes: 8192 });
  const limit = heavy.past ? heavy : limited(words, { characters: 4096 });
  const target = agentOf(scope, member);
  const to = target ? JSON.stringify(target) : undefined;
  /** What has left went to the agent that is there now. */
  const went = (hint?: Hint | null) => !!hint?.operation && hint.to === to;
  const own = acts.about === 'retry' ? acts : undefined;

  /** The same words are always the same message: its agent never has them twice. */
  async function deliver(told: (wait?: Wait) => void) {
    const last = kept.get();
    if (went(last) && last?.sent) return;
    const operation = (went(last) && last?.operation) || operationId();
    kept.set({ text, operation, to });
    await deliverAgentMessage({
      scope,
      target: target!,
      operation,
      message: words,
      says: 'Fleet transmet ton indice. Tu peux aller ailleurs.',
      told,
    });
    kept.set({ text, operation, to, sent: true });
    onSent();
  }
  const drop = () => kept.set(null);
  async function relaunch() {
    fail('');
    const stays = () => (went(kept.get()) && kept.get()?.sent ? 'Ton indice est arrivé, il ne partira pas deux fois.' : 'Ton indice reste ici.');
    if (await acts.send({ act: 'retry', id: order.id }, goesOn, words ? { call: deliver, stays } : undefined)) drop();
  }
  async function send() {
    fail('');
    try {
      await deliver(tell);
      drop();
    } catch (error) {
      fail(unsent(error) ?? `Pas parti : ${inSentence(whyNot(error))}. Ton indice reste ici.`);
    }
  }
  const paused = scope.board.paused || scope.disabled;
  const said = offline || scope.disabled ? `${scope.lost ?? 'Hors connexion'} : ton indice reste ici.` : paused ? 'Fleet est en pause. Ton indice reste ici.' : went(hint) && hint?.sent ? 'Il a déjà ton indice, qui ne partira pas deux fois.' : late ? says : tip;
  const press = acts.during('retry', 'Relance…');
  /** The order can stop again before the reply to a message sent on its own. */
  const alone = late || sending;
  const label = limit.past ? 'Indice trop long' : alone ? 'Envoyer' : 'Relancer';
  return (
    <li>
      <form className="order-way" onSubmit={(e) => e.preventDefault()}>
        <h3 id={id}>{name}</h3>
        <div>
          <Textarea
            rows={2}
            aria-labelledby={id}
            aria-describedby={`${id}said`}
            readOnly={acts.waits || sending}
            limit={limit}
            value={text}
            onChange={(e) => {
              const { value } = e.currentTarget;
              const last = kept.get();
              const same = !!last && value.trim() === last.text.trim();
              kept.set(value || proposes || late ? (same ? { ...last, text: value } : { text: value }) : null);
            }}
          />
          {kept.refused() && <Unkept />}
        </div>
        <WaitingLine wait={alone ? wait : own?.wait} problem={problem || (!alone ? own?.problem : undefined)}>
          <p id={`${id}said`}>{said}</p>
        </WaitingLine>
        {alone ? (
          <div data-part="late">
            <Button variant="ghost" disabled={sending} onClick={drop}>
              Retirer
            </Button>
            <Button type="submit" variant="outline" disabled={press.disabled || paused || !words || !!limit.past || !target} wait={wait} waiting={sending && 'Envoi…'} onClick={() => follow(send())}>
              {label}
            </Button>
          </div>
        ) : (
          <Button type="submit" variant={main ? 'default' : 'outline'} atOnce {...press} disabled={press.disabled || paused || !!limit.past} onClick={relaunch}>
            {label}
            <kbd aria-hidden className="inline-flex items-center gap-1 font-sans font-normal opacity-70 phone:hidden">
              {command}
              <CornerDownLeft className="size-3" />
            </kbd>
          </Button>
        )}
      </form>
    </li>
  );
}

/** A work that went on by itself leaves to its owner what they were writing. */
const late: Way = { name: 'Ton indice n’est pas parti', says: 'Le travail a avancé sans lui.', does: { act: 'hint', tip: '', says: '' } };

/**
 * What holds an order until its owner does something: the cause and its proof, then the ways out, the likeliest first.
 * Without a cause, only the hint that was still being written.
 */
export function Holding({ ref, cause, hold, go, falls, ...all }: Held & {
  ref: Ref<HTMLDivElement>;
  cause?: Cause;
  hold?: Hold;
  /** Leads to a part of the page. */
  go: (step: Place) => void;
  /** Whether a press was meant for what stood here a moment ago. */
  falls: (e: MouseEvent) => boolean;
}) {
  const { scope, order, acts } = all;
  const kept = hintAt(scope, order);
  const hint = kept.use();
  const unsent = !cause && !!hint && !acts.waits && order.who !== 'nobody';
  const [writing, write] = useState(false);
  const left = unsent && !hint.sent && (!!hint.text.trim() || writing);
  useEffect(() => {
    write(left);
    if (unsent && !left) kept.set(null);
  }, [unsent, left]);
  const ways = hold?.ways ?? (left ? [late] : []);
  if (!ways.length) return null;
  return (
    <div ref={ref} className="order-held" onClickCapture={(e) => falls(e) && e.stopPropagation()}>
      {cause && hold && (
        <Part step="held" name={cause.title} says={hold.place}>
          <p>{hold.why}</p>
          {hold.quote && <blockquote lang="en">{hold.quote}</blockquote>}
          {hold.proofs.length > 0 && (
            <ul aria-label="Ce qui le montre" className="order-facts">
              {hold.proofs.map(({ tone, name, says }) => <Fact key={name} tone={tone} name={name} says={says} />)}
            </ul>
          )}
          <Seen says={hold.seen.says} url={hold.seen.url} open={hold.seen.step && (() => go(hold.seen.step!))} />
        </Part>
      )}
      <Part step="ways" name={hold ? waysOut(ways.length) : 'Ce que tu écrivais'}>
        <ul aria-label="Façons de repartir" className="order-ways">
          {ways.map((way, i) => {
            const does = way.does?.act;
            return does === 'hint' ? <Hinted key="hint" {...all} way={way} main={!i} late={!hold} /> : <Out key={way.name} {...all} way={way} main={!i} />;
          })}
        </ul>
      </Part>
    </div>
  );
}

/** On a small page the ways out are further down: its foot leads there. It is filled as long as none of them shows. */
export function Choose({ box, go, write }: { box: RefObject<HTMLElement | null>; go: () => void; write?: () => void }) {
  const [there, see] = useState(false);
  useEffect(() => {
    const root = box.current!;
    const ways = root.querySelector('.order-ways');
    if (!ways) return;
    const { height } = root.querySelector('.order-foot')!.getBoundingClientRect();
    const looks = new IntersectionObserver(([{ isIntersecting }]) => see(isIntersecting), { root, rootMargin: `-56px 0px ${-Math.round(height) - 96}px` });
    looks.observe(ways);
    return () => looks.disconnect();
  }, []);
  return (
    <section data-part="act" data-step="ready" aria-label="Reprendre ce travail">
      <div data-part="does" data-folds data-pen={!!write || undefined}>
        {write && (
          <Button variant="outline" size="icon" aria-label="Écrire à son agent, et lire tout l’échange" onClick={write}>
            <MessageSquare aria-hidden className="size-4" />
          </Button>
        )}
        <Button variant={there ? 'outline' : 'default'} onClick={go}>
          Choisir comment repartir
        </Button>
      </div>
    </section>
  );
}
