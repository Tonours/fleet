import type { Ref } from 'react';
import { CopyButton } from '#components/copy-button';
import { StatusLabel } from '#components/status-label';
import { dated, hostOf } from './board';
import type { Scope } from './desktop';
import { knownInstall, ordersOf, type InstallKind, type Outage } from './factory';
import { Since } from './OrderFlow';
import { host } from './phone';

/** What puts Fleet back, by how it was installed, and where to run it: `docs/install.md`. The command itself can be what is gone, so none starts with it. */
const ways = [
  ['Installé depuis un clone', 'dans ce clone', 'bin/fleet-service update'],
  ['Installé avec le plugin de Herdr', undefined, 'herdr plugin action invoke fleet-update --plugin fleet'],
  ['Lancé depuis un dossier relié', 'dans ce dossier', 'git pull --ff-only; sh plugin/fleet.sh build; bin/fleet restart'],
] as const;

const byInstall: Record<InstallKind, (typeof ways)[number]> = {
  clone: ways[0],
  plugin: ways[1],
  linked: ways[2],
};

/** Fleet's own command does not run: one line for all the orders that wait for it. */
export function OutageRow({ ref, outage: { held, since }, open, skew, offline }: { ref: Ref<HTMLLIElement>; outage: Outage; open: () => void; skew: number; offline: boolean }) {
  return (
    <li ref={ref} data-outage className="order-row">
      <button type="button" data-item className="order-pick" onClick={open}>
        <span className="text-base">La commande de Fleet</span>
        <span className="sr-only">, en panne</span>
      </button>
      <span className="min-w-0 text-muted-foreground">
        {ordersOf(held.length)} {held.length > 1 ? 'l’attendent' : 'l’attend'}
      </span>
      <span className="order-doing">
        <StatusLabel tone="destructive" className="font-medium">
          En panne
        </StatusLabel>
        {!offline && (
          <span className="shrink-0 text-muted-foreground">
            <span className="phone:sr-only">depuis </span>
            <Since at={since} skew={skew} />
          </span>
        )}
      </span>
    </li>
  );
}

/** What is missing, then what puts it back. The orders that wait for it are over it, where `up` leads. */
export function OutagePage({ ref, outage: { file, failure, since, machine, install }, target, now, up }: { ref: Ref<HTMLElement>; outage: Outage; target: Scope['target']; now: string; up: () => void }) {
  /** The computer runs the command: a phone only shows it. */
  const copies = !host;
  const where = machine ?? hostOf(target);
  const known = knownInstall(install) ? byInstall[install] : undefined;
  const commands = known ? [known] : ways;
  return (
    <article
      ref={ref}
      data-part="outage"
      aria-label="La commande de Fleet"
      className="mt-4 grid gap-6 border-t pt-6 *:max-w-[44rem]"
      onKeyDown={(e) => {
        if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !['ArrowLeft', 'Escape'].includes(e.key)) return;
        e.preventDefault();
        up();
      }}
    >
      <div>
        <h2 tabIndex={-1} className="m-0 text-2xl font-semibold tracking-tight text-balance text-foreground">La commande de Fleet ne se lance plus</h2>
        <p className="mt-0.5 mb-0 text-base text-muted-foreground">
          <span className="font-medium text-foreground">En panne</span> {dated('depuis', since, now)}
        </p>
      </div>
      <section aria-labelledby="outage-cause" className="grid gap-2">
        <h3 id="outage-cause" className="m-0 text-base font-semibold text-foreground">
          {file ? 'Son fichier a disparu' : 'Elle échoue'}
        </h3>
        <p className="m-0 text-base text-pretty text-foreground">
          {!file && 'L’erreur\u00a0: '}
          <code>{file ?? failure}</code>
          {file && ' n’est plus là'}. Les agents se servent de cette commande à chaque étape. Sans elle, tout ce qu’ils veulent lancer est refusé, et Fleet ne les réveille
          plus.
        </p>
      </section>
      <section aria-labelledby="outage-ways" className="grid gap-3">
        <h3 id="outage-ways" className="m-0 text-base font-semibold text-foreground">
          {file ? 'Remets-le en place' : 'Répare-la'}
        </h3>
        <p className="m-0 text-base text-pretty text-foreground">
          {file && 'Si un antivirus l’a retiré, autorise d’abord ce fichier, sinon il l’enlèvera encore. '}
          {known ? `Lance sur ${where}\u00a0:` : `Lance sur ${where} la commande de ton installation\u00a0:`}
        </p>
        <ul className="m-0 grid list-none gap-4 p-0">
          {commands.map(([name, where, command]) => (
            <li key={command} className="grid justify-items-start gap-1.5">
              <span className="text-muted-foreground">
                <span className="font-medium text-foreground">{name}</span>
                {where && `, ${where}`}
              </span>
              <span className="flex max-w-full items-center gap-1">
                <code className="min-w-0 rounded-md bg-secondary px-3 py-2 text-sm select-all">{command}</code>
                {copies && <CopyButton compact value={command} label={`Copier la commande\u00a0: ${name.toLowerCase()}`} />}
              </span>
            </li>
          ))}
        </ul>
        <p className="m-0 text-base text-muted-foreground">Fleet réessaie tout seul, et reprend ces ordres dès que la commande répond.</p>
      </section>
    </article>
  );
}
