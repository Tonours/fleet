import { ChevronLeft } from 'lucide-react';
import type { ReactNode, Ref } from 'react';
import { CopyButton } from '#components/copy-button';
import { Button } from '#components/ui/button';
import { dated, hostOf } from './board';
import type { Scope } from './desktop';
import { knownInstall, ordersOf, type InstallKind, type OrderRow, type Outage } from './factory';
import { flowOf } from './flow';
import { host } from './phone';
import { Ring } from './Ring';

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

/** Standalone sheet for a Fleet command outage: what is missing, what puts it back, and the works waiting for it. */
export function OutagePage({
  outage,
  recovered,
  target,
  now,
  heading,
  strip,
  notes,
  back,
  backLabel = 'Aujourd’hui',
  openOrder,
  write,
}: {
  outage?: Outage;
  /** Without an outage: a work that the command held goes on again. */
  recovered: boolean;
  target: Scope['target'];
  now: string;
  heading?: Ref<HTMLHeadingElement>;
  strip?: ReactNode;
  notes?: ReactNode;
  back: () => void;
  backLabel?: string;
  openOrder: (order: OrderRow) => void;
  write?: () => void;
}) {
  /** The computer runs the command: a phone only shows it. */
  const copies = !host;
  const where = hostOf(target);
  const known = outage && knownInstall(outage.install) ? byInstall[outage.install] : undefined;
  const commands = known ? [known] : ways;

  return (
    <section
      data-part="outage"
      data-sheet-page=""
      aria-label="La commande de Fleet"
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
    >
      {strip && <div data-part="strip">{strip}</div>}
      <article className="grid min-w-0 max-w-[44rem] grid-cols-[minmax(0,1fr)] gap-6 pt-6 pb-10">
        <header className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
          <div className="min-w-0">
            <p className="fact">
              {outage ? `${ordersOf(outage.held.length)} ${outage.held.length > 1 ? 'l’attendent' : 'l’attend'}` : 'La commande de Fleet'}
            </p>
            <h1
              ref={heading}
              tabIndex={-1}
              className="mt-1 mb-0 text-2xl font-semibold tracking-tight text-balance text-foreground outline-none phone:text-[1.375rem]"
              onKeyDown={(e) => {
                if (e.key !== 'Enter' || e.repeat || !write) return;
                e.preventDefault();
                write();
              }}
            >
              {outage ? 'La commande de Fleet ne se lance plus' : recovered ? 'La commande de Fleet répond de nouveau' : 'La commande de Fleet'}
            </h1>
            {outage && (
              <p className="mt-0.5 mb-0 text-base text-muted-foreground">
                <span className="font-medium text-foreground">En panne</span> {dated('depuis', outage.since, now)}
              </p>
            )}
          </div>
          <Button variant="ghost" className="-mx-2.5" onClick={back}>
            <ChevronLeft className="size-4" />
            {backLabel}
          </Button>
        </header>
        {notes}
        {outage ? (
          <>
            <p role="status" className="sr-only">
              La commande de Fleet ne se lance plus.
            </p>
            <section aria-labelledby="outage-cause" className="grid min-w-0 gap-2">
              <h2 id="outage-cause" className="m-0 text-base font-semibold text-foreground">
                {outage.file ? 'Son fichier a disparu' : 'Elle échoue'}
              </h2>
              <p className="m-0 text-base text-pretty text-foreground">
                {!outage.file && 'L’erreur\u00a0: '}
                <code>{outage.file ?? outage.failure}</code>
                {outage.file && ' n’est plus là'}. Les agents se servent de cette commande à chaque étape. Sans elle, tout ce qu’ils veulent lancer est refusé, et Fleet ne les réveille
                plus.
              </p>
            </section>
            <section aria-labelledby="outage-ways" className="grid min-w-0 gap-3">
              <h2 id="outage-ways" className="m-0 text-base font-semibold text-foreground">
                {outage.file ? 'Remets-le en place' : 'Répare-la'}
              </h2>
              <p className="m-0 text-base text-pretty text-foreground">
                {outage.file && 'Si un antivirus l’a retiré, autorise d’abord ce fichier, sinon il l’enlèvera encore. '}
                {known ? `Lance sur ${where}\u00a0:` : `Lance sur ${where} la commande de ton installation\u00a0:`}
              </p>
              <ul className="m-0 grid min-w-0 list-none gap-4 p-0">
                {commands.map(([name, location, command]) => (
                  <li key={command} className="grid min-w-0 justify-items-start gap-1.5">
                    <span className="text-muted-foreground">
                      <span className="font-medium text-foreground">{name}</span>
                      {location && `, ${location}`}
                    </span>
                    <span className="flex max-w-full items-center gap-1">
                      <code className="min-w-0 overflow-x-auto rounded-md bg-secondary px-3 py-2 text-sm select-all">{command}</code>
                      {copies && <CopyButton compact value={command} label={`Copier la commande\u00a0: ${name.toLowerCase()}`} />}
                    </span>
                  </li>
                ))}
              </ul>
              <p className="m-0 text-base text-muted-foreground">Fleet réessaie tout seul, et reprend ces ordres dès que la commande répond.</p>
            </section>
            <section aria-labelledby="outage-held" className="grid min-w-0 gap-2 border-t border-border pt-4">
              <h2 id="outage-held" className="m-0 text-base font-semibold text-foreground">
                Ceux qui l’attendent
              </h2>
              <ul className="m-0 grid min-w-0 list-none gap-1 p-0">
                {outage.held.map((one) => (
                  <li key={one.id} data-work={`order:${one.id}`} className="min-w-0">
                    <Button variant="ghost" size="row" data-item className="items-start" onClick={() => openOrder(one)}>
                      <Ring at={flowOf(one).at} tone="muted" className="h-lh" />
                      <span className="min-w-0">
                        <span className="block truncate font-medium">{one.title || one.slug}</span>
                        <span className="fact block">
                          {one.project}
                          {one.pr && ` #${one.pr.number}`}
                        </span>
                      </span>
                    </Button>
                  </li>
                ))}
              </ul>
            </section>
          </>
        ) : (
          <p className="m-0 text-base text-muted-foreground">
            {recovered ? 'Elle se lance de nouveau. Chaque travail qui l’attendait repart tout seul.' : 'Plus aucun travail ne l’attend.'}
          </p>
        )}
      </article>
    </section>
  );
}
