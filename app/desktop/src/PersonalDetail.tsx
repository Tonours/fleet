import { memberPull } from './agents';
import { Revision } from './Revision';
import { PullLink } from './WebLink';
import { missionDisplay, PullTitle, statusText } from './Titles';
import { Markdown, Reply } from './Markdown';
import {
  ArrowUpRight,
  ChevronRight,
  CircleCheck,
  CircleDashed,
  CircleX,
  Clock3,
  GitBranch,
  GitPullRequest,
  RefreshCw,
} from 'lucide-react';
import { useState, useEffect, useLayoutEffect, useRef } from 'react';
import { Button } from '#components/ui/button';
import { CopyButton } from '#components/copy-button';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { dateLabel } from './board';
import type { Discuss, Personal, Scope } from './desktop';
import type { DiscussionAction } from './Conversation';
import type { ReviewResult } from './proofs';
import { identity } from './requests';
import { exchange } from './dialogue';

type Discussion = {
  partial: boolean;
  items: { text: string; author: string | null; at: string | null; url: string | null }[];
};
type Detail = {
  body: string;
  author: string;
  branch: string;
  baseBranch: string;
  changed: number;
  comments: Discussion;
  threads: {
    path: string;
    line: number | null;
    originalLine?: number | null;
    resolved: boolean | null;
    outdated: boolean | null;
    discussion: Discussion;
  }[];
  partial: boolean;
  checks: {
    partial: boolean;
    summary: string | null;
    items: { name: string; status: string; url: string | null }[];
  };
};
type ChangedFile = { path: string; status: string; patch: string | null; partial: boolean };
type Page = {
  state: string;
  head?: string;
  base?: string;
  at?: string;
  detail?: Detail;
  files?: ChangedFile[];
  demo?: string | null;
  availability?: 'pending' | 'failed' | 'inactive' | null;
};
export type PersonalRead = [
  {
    repo: string;
    number: number;
    head: string;
    epoch: string;
    base?: string;
    files?: number;
    demo?: boolean;
  },
  Page,
];

function Comments({ data, now, repo }: { data: Discussion; now: string; repo: string }) {
  return (
    <div className="divide-y divide-border">
      {data.items.map((row, i) => (
        <article data-part="pr-comment" tabIndex={-1} className="py-3.5 first:pt-1" key={row.url ?? i}>
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
            <span>
              <strong className="text-foreground">{row.author ?? 'Auteur inconnu'}</strong> ·{' '}
              {row.at ? dateLabel(row.at, now) : 'Date inconnue'}
            </span>
            {row.url?.startsWith('https://github.com/') && (
              <CopyButton compact value={row.url} label="Copier le lien du commentaire" />
            )}
          </div>
          <Reply repo={repo} body={row.text} />
        </article>
      ))}
      {data.partial && <p className="pt-2 text-sm">Commentaires ou extraits partiels</p>}
    </div>
  );
}

const sections = ['Description', 'Commentaires', 'CI', 'Fichiers', 'Démo'] as const;
const fileLabels: Record<string, string> = {
  modified: 'Modifié',
  added: 'Ajouté',
  removed: 'Supprimé',
  renamed: 'Renommé',
  copied: 'Copié',
};
const checks: Record<string, string> = {
  SUCCESS: 'Réussi',
  FAILURE: 'Échec',
  PENDING: 'En attente',
  IN_PROGRESS: 'En cours',
  QUEUED: 'En file',
  WAITING: 'En attente',
  REQUESTED: 'Demandé',
  EXPECTED: 'Attendu',
  CANCELLED: 'Annulé',
  SKIPPED: 'Ignoré',
  TIMED_OUT: 'Délai dépassé',
  STARTUP_FAILURE: 'Échec au démarrage',
  ACTION_REQUIRED: 'Action requise',
  NEUTRAL: 'Neutre',
  ERROR: 'Erreur',
};

const checkRank = (status: string) => {
  switch (status) {
    case 'FAILURE':
    case 'ERROR':
    case 'TIMED_OUT':
    case 'STARTUP_FAILURE':
    case 'ACTION_REQUIRED':
      return 0;
    case 'IN_PROGRESS':
    case 'QUEUED':
    case 'PENDING':
    case 'WAITING':
    case 'REQUESTED':
    case 'EXPECTED':
      return 1;
    case 'SUCCESS':
      return 2;
    case 'CANCELLED':
    case 'NEUTRAL':
      return 3;
    case 'SKIPPED':
      return 4;
    default:
      return 3;
  }
};

function CheckIcon({ status }: { status: string }) {
  switch (status) {
    case 'FAILURE':
    case 'ERROR':
    case 'TIMED_OUT':
    case 'STARTUP_FAILURE':
    case 'ACTION_REQUIRED':
      return <CircleX aria-hidden className="size-4 shrink-0 text-destructive" />;
    case 'IN_PROGRESS':
    case 'QUEUED':
    case 'PENDING':
    case 'WAITING':
    case 'REQUESTED':
    case 'EXPECTED':
      return <Clock3 aria-hidden className="size-4 shrink-0 text-warning" />;
    case 'SUCCESS':
      return <CircleCheck aria-hidden className="size-4 shrink-0 text-success" />;
    default:
      return <CircleDashed aria-hidden className="size-4 shrink-0 text-muted-foreground" />;
  }
}

function CheckRow({ check }: { check: { name: string; status: string; url: string | null } }) {
  return (
    <div className="flex items-center justify-between gap-3 border-b border-border py-2 text-sm last:border-0">
      <div className="flex min-w-0 items-center gap-2.5">
        <CheckIcon status={check.status} />
        <span className="min-w-0 wrap-anywhere text-foreground">{check.name}</span>
      </div>
      <div className="flex shrink-0 items-center gap-2">
        <span className="text-xs text-muted-foreground">{checks[check.status] ?? check.status}</span>
        {check.url?.startsWith('https://') && (
          <CopyButton compact value={check.url} label={'Copier le lien de ' + check.name} />
        )}
      </div>
    </div>
  );
}

export function PersonalDetail({
  scope,
  pr,
  active,
  inspect,
  discuss,
  talkAbout,
  omitted,
  outsideHour,
}: {
  scope: Scope;
  pr: Personal;
  active: boolean;
  omitted: boolean;
  outsideHour: boolean;
  inspect?: ReviewResult;
  discuss?: Discuss;
  talkAbout?: DiscussionAction;
}) {
  const [section, select] = useState<(typeof sections)[number]>('Description');
  const [commentHead, setCommentHead] = useState<string>();

  const [page, setPage] = useState<Page>();
  const [files, list] = useState<ChangedFile[]>([]);
  const [fileTime, stamp] = useState('');
  const [demo, preview] = useState<Page>();
  const [busy, wait] = useState(false);
  const [problem, warn] = useState('');
  const now = scope.board.at;
  const stale =
    omitted || scope.disabled || scope.board.sources.some((s) => s.name.toLowerCase() === 'github' && s.stale);
  const trigger = useRef<HTMLElement | null>(null);
  const focused = useRef<HTMLElement | null>(null);
  const tabs = useRef<HTMLDivElement>(null);
  const checksTab = useRef<HTMLButtonElement>(null);
  function showSection(name: (typeof sections)[number], fromInspector = false) {
    setCommentHead(undefined);
    select(name);
    // On compact windows the inspector's shortcut disappears on the CI tab.
    if (fromInspector) checksTab.current?.focus({ preventScroll: true });
    const bar = tabs.current;
    const viewport = bar?.closest('main')?.getBoundingClientRect();
    if (!bar || !viewport) return;
    const bounds = bar.getBoundingClientRect();
    if (bounds.top < viewport.top || bounds.bottom > viewport.top + viewport.height / 2)
      bar.scrollIntoView({ block: 'start' });
  }
  const generation = useRef(0);
  const revision = useRef(pr.head);
  useLayoutEffect(() => {
    if (revision.current === pr.head) return;
    revision.current = pr.head;
    generation.current++;
    setPage(undefined);
    list([]);
    stamp('');
    preview(undefined);
    warn('');
    wait(false);
  }, [pr.head]);
  useLayoutEffect(() => {
    if (busy) return;
    const origin = trigger.current;
    trigger.current = null;
    const previous = focused.current;
    const disabled = previous?.matches(':disabled');
    // When the PR leaves the list, the result dialog restores its matching request.
    if (!active || (omitted && previous?.matches('[data-part=pr-result]'))) return;
    if (document.activeElement !== document.body && !(disabled && document.activeElement === previous)) return;
    // Chromium drops focus while the pressed button is disabled for a remote read.
    if (origin?.isConnected && !origin.matches(':disabled')) {
      origin.focus({ preventScroll: true });
    } else if (origin || disabled || (previous && !previous.isConnected)) {
      tabs.current?.querySelector<HTMLElement>('[aria-pressed=true]')?.focus({ preventScroll: true });
    }
  });
  const detail = page?.head === pr.head ? page?.detail : undefined;
  const blocked = busy || stale || !!problem;
  async function load(section: 'detail' | 'files' | 'demo') {
    if (busy || !pr.head || stale) return;
    const started = generation.current;
    trigger.current = document.activeElement === focused.current ? focused.current : null;
    wait(true);
    try {
      const result = await exchange(scope, 'personal', {
        repo: pr.repo,
        number: pr.number,
        head: pr.head,
        epoch: scope.board.desktop.feed.cursor.epoch,
        ...(section === 'detail' ? {} : { base: page?.base }),
        ...(section === 'files'
          ? { files: files.length / 20 + 1 }
          : section === 'demo'
            ? { demo: true }
            : {}),
      });
      if (started !== generation.current) return;
      if (result.state === 'changed') {
        setPage(undefined);
        list([]);
        preview(undefined);
        stamp('');
        // A retargeted base needs fresh detail even when the listed head stays the same.
        warn(section === 'detail' ? 'La révision a changé. Actualise Mes PR.' : '');
        return;
      }
      if (
        result.state !== 'ok' ||
        result.head !== pr.head ||
        !result.base ||
        !result.at ||
        (section !== 'detail' && page?.base !== result.base)
      )
        throw new Error();
      if (section === 'detail') {
        if (!result.detail) throw new Error();
        setPage(result);
        list([]);
        stamp('');
        preview(undefined);
      } else if (section === 'files') {
        if (!result.files || !detail || result.files.length !== Math.min(20, detail.changed - files.length))
          throw new Error();
        list([...files, ...result.files]);
        stamp(result.at);
      } else preview(result);
      warn('');
    } catch {
      if (started !== generation.current) return;
      warn('Lecture GitHub incomplète. Actualise le détail avant de poursuivre.');
    } finally {
      if (started === generation.current) wait(false);
    }
  }
  const valid = !!pr.head && /^[0-9a-f]{40}$/i.test(pr.head);
  // Said from the first frame, before the space reads: the line would move what is below it.
  const unread = valid && !stale && !problem && !busy && !page;
  useEffect(() => {
    if (active && unread) void load('detail');
  }, [active, unread]);
  const sortedChecks = detail
    ? [...detail.checks.items].sort((a, b) => checkRank(a.status) - checkRank(b.status))
    : [];
  const activeChecks = sortedChecks.filter((c) => c.status !== 'SKIPPED');
  const skippedChecks = sortedChecks.filter((c) => c.status === 'SKIPPED');
  const inspectorChecks = (activeChecks.length ? activeChecks : sortedChecks).slice(0, 5);
  const failedCount = sortedChecks.filter((c) => checkRank(c.status) === 0).length;
  const runningCount = sortedChecks.filter((c) => checkRank(c.status) === 1).length;
  const passedCount = sortedChecks.filter((c) => c.status === 'SUCCESS').length;
  const otherCount = activeChecks.length - failedCount - runningCount - passedCount;
  const ciCounts = [
    failedCount > 0 && `${failedCount} en échec`,
    runningCount > 0 && `${runningCount} en cours`,
    passedCount > 0 && `${passedCount} réussi${passedCount > 1 ? 's' : ''}`,
    otherCount > 0 && `${otherCount} autre${otherCount > 1 ? 's' : ''}`,
    skippedChecks.length > 0 && `${skippedChecks.length} ignoré${skippedChecks.length > 1 ? 's' : ''}`,
  ]
    .filter(Boolean)
    .join(' · ');
  const matches = scope.board.desktop.missions.filter((mission) =>
    mission.members.some((member) => {
      const pull = memberPull(member);
      return pull && identity(pull) === identity(pr);
    }),
  );
  const linkedMission = matches.length === 1 ? matches[0] : undefined;
  const general = detail?.comments.items.length ?? 0;
  const threads = detail?.threads ?? [];
  const resolved = threads.filter(t => t.resolved === true).length;
  const open = threads.filter(t => t.resolved === false).length;
  const unknown = threads.length - resolved - open;
  const partial = detail?.partial || detail?.comments.partial || threads.some(t => t.discussion.partial);
  const received = sortedChecks.length;
  const sample = received ? received + (received === 1 ? ' contrôle reçu' : ' contrôles reçus') : 'Aucun contrôle reçu';
  return (
    <div
      className="min-w-0 min-[64rem]:grid min-[64rem]:grid-cols-[minmax(0,1fr)_clamp(270px,21.5cqw,390px)]"
      onFocusCapture={(event) => {
        focused.current = event.target;
        trigger.current = null;
      }}
      data-pull={identity(pr)}
    >
      <section
        aria-label="Détail GitHub"
        className="min-w-0 space-y-4 wrap-anywhere px-[clamp(1.25rem,3cqw,4rem)] pb-8"
      >
        <div className="flex min-h-14 flex-wrap items-center justify-between gap-2 py-2 text-xs text-muted-foreground">
          <span className="flex items-center gap-1.5">
            <span>{pr.repo}</span>
            <ChevronRight aria-hidden className="size-3.5" />
            <span className="font-medium text-foreground"><PullLink repo={pr.repo} number={pr.number} /></span>
          </span>
          {(detail || problem) && (
            <Button
              variant="ghost"
              className="h-8 gap-1.5 px-2 text-xs"
              disabled={busy || stale}
              onClick={() => {
                setCommentHead(undefined);
                void load('detail');
              }}
            >
              <RefreshCw aria-hidden className="size-3.5" />
              {detail ? 'Actualiser le détail' : 'Lire sur GitHub'}
            </Button>
          )}
        </div>
        <PullTitle text={pr.title} detail />
        {commentHead && commentHead !== pr.head && section === 'Commentaires' && (
          <p role="status" tabIndex={-1} data-part="changed-comment" className="scroll-my-2 text-sm text-foreground">
            La révision a changé. Vérifie les commentaires de la nouvelle version.
          </p>
        )}
        <div className="flex min-h-5 flex-col gap-1.5 pt-1.5 text-xs text-muted-foreground">
          {detail && page?.at ? (
            <p className="m-0 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
              <GitBranch aria-hidden className="size-3.5 shrink-0" />
              <span className="font-medium text-foreground">{detail.author}</span>
              <code className="rounded bg-secondary px-1 py-0.5 text-[0.75rem] text-foreground">
                {detail.branch} → {detail.baseBranch}
              </code>
              <span>· GitHub lu le {dateLabel(page.at, now)}</span>
            </p>
          ) : busy || unread ? (
            <p role="status" className="m-0 text-xs text-muted-foreground">
              Lecture en cours…
            </p>
          ) : null}
          <p className="m-0 text-xs text-muted-foreground">
            <Revision head={pr.head} peers={[page?.base, ...(scope.board.prs?.groups ?? []).flatMap(g => g.items.map(item => item.head))]} />
          </p>
        </div>
        {outsideHour && <p role="status" className="text-sm/5">Hors du filtre « Dernière heure »</p>}
        {!valid && <p>Lecture détaillée indisponible sans révision complète.</p>}
        {busy && detail && (
          <p role="status" className="text-xs">
            Lecture en cours…
          </p>
        )}
        {(problem || stale) && (
          <StatusLabel as="p" tone="warning" className="text-sm">
            {problem ||
              (detail
                ? omitted && scope.board.prs
                  ? 'Dernière lecture disponible · PR absente du relevé partiel'
                  : 'Dernière lecture disponible · Hors connexion ou données anciennes'
                : 'Aucune lecture disponible pour cette PR.')}
          </StatusLabel>
        )}
        {valid && (
          <div
            ref={tabs}
            role="group"
            aria-label="Sections GitHub"
            className="flex scroll-mt-20 flex-wrap gap-1"
          >
            {sections.map((name) => {
              const count = name === 'Fichiers' && detail?.changed ? String(detail.changed) : '';
              return (
                <Button
                  variant="ghost"
                  key={name}
                  ref={name === 'CI' ? checksTab : undefined}
                  aria-pressed={section === name}
                  className="border-0 px-2.5 py-1.5 text-[0.8125rem] font-medium aria-pressed:bg-secondary aria-pressed:font-semibold aria-pressed:text-foreground"
                  onClick={() => showSection(name)}
                >
                  {name}
                  {count && (
                    <span aria-hidden className="ml-1 text-xs font-normal text-muted-foreground tabular-nums">
                      {count}
                    </span>
                  )}
                </Button>
              );
            })}
          </div>
        )}
        {detail && (
          <>
            <div className="space-y-1">
              <p className="text-sm">
                {general} {general > 1 ? 'commentaires généraux' : 'commentaire général'} · {threads.length} {threads.length === 1 ? 'fil' : 'fils'}
                {threads.length > 0 && (
                  <> · {open} ouvert{open > 1 && 's'} · {resolved} résolu{resolved > 1 && 's'}
                    {unknown > 0 && ` · ${unknown} de statut inconnu`}</>
                )}
                {partial && <span className="text-warning"> · Discussions partielles</span>}
              </p>
              {section !== 'CI' && (
                <p className="text-sm">
                  <span className={detail.checks.partial ? 'text-warning' : undefined}>
                    {detail.checks.partial ? 'CI partielle' : 'CI GitHub'}
                  </span> · {sample}{ciCounts && ' · ' + ciCounts}
                </p>
              )}
            </div>
            {section === 'Description' && (
              <>
                <h3 className="sr-only">Description</h3>
                {detail.body.trim() ? (
                  <Markdown repo={pr.repo} body={detail.body} className="max-w-[78ch]" />
                ) : (
                  <p>Aucune description.</p>
                )}
              </>
            )}
            {section === 'CI' && (
              <>
                <div className="flex flex-wrap items-baseline justify-between gap-2">
                  <h3>Contrôles GitHub</h3>
                  {ciCounts && <span className="text-sm text-muted-foreground tabular-nums">{ciCounts}</span>}
                </div>
                {detail.checks.partial ? (
                  <StatusLabel as="p" tone="warning" className="text-sm">
                    Contrôles partiels · {sample} · 50 au maximum
                  </StatusLabel>
                ) : (
                  <p>
                    {sample} · {detail.checks.summary
                      ? (checks[detail.checks.summary] ?? detail.checks.summary)
                      : 'Bilan inconnu'}
                  </p>
                )}
                {activeChecks.length > 0 ? (
                  <>
                    <div>
                      {activeChecks.map((check, i) => (
                        <CheckRow key={check.name + ':' + i} check={check} />
                      ))}
                    </div>
                    {skippedChecks.length > 0 && (
                      <Disclosure
                        className="border-t border-b-0 pt-1"
                        summary={`${skippedChecks.length} contrôle${skippedChecks.length > 1 ? 's' : ''} ignoré${skippedChecks.length > 1 ? 's' : ''}`}
                      >
                        <div>
                          {skippedChecks.map((check, i) => (
                            <CheckRow key={check.name + ':s:' + i} check={check} />
                          ))}
                        </div>
                      </Disclosure>
                    )}
                  </>
                ) : (
                  <div>
                    {sortedChecks.map((check, i) => (
                      <CheckRow key={check.name + ':' + i} check={check} />
                    ))}
                  </div>
                )}
              </>
            )}
            {section === 'Commentaires' && (
              <>
                <h3>Commentaires généraux</h3>
                {detail.comments.partial && (
                  <p className="text-sm">Les 20 derniers commentaires au maximum, 750 caractères par commentaire.</p>
                )}
                <Comments repo={pr.repo} data={detail.comments} now={now} />
                <h3 className="pt-2">Fils de review</h3>
                {detail.partial && (
                  <p className="text-sm">
                    Lecture partielle · 20 premiers fils, 5 commentaires par fil et 750 caractères par
                    commentaire au maximum.
                  </p>
                )}
                {detail.threads.map((thread, i) => (
                  <div key={i} className="rounded-md border border-border p-3.5">
                    <p className="m-0 text-sm text-muted-foreground">
                      {thread.path}
                      {thread.line != null
                        ? ' · ' + thread.line
                        : thread.originalLine != null
                          ? ' · ligne d’origine ' + thread.originalLine
                          : ''}{' '}
                      ·{' '}
                      {thread.resolved == null
                        ? 'Résolution inconnue'
                        : thread.resolved
                          ? 'Résolu'
                          : 'Ouvert'}
                      {thread.outdated
                        ? ' · Obsolète'
                        : thread.outdated == null
                          ? ' · Révision inconnue'
                          : ''}
                    </p>
                    <Comments repo={pr.repo} data={thread.discussion} now={now} />
                  </div>
                ))}
              </>
            )}
            {section === 'Démo' && (
              <>
                <h3>Démo de cette révision</h3>
                {demo?.at && (
                  <p>
                    {dateLabel(demo.at, now)} ·{' '}
                    {demo.demo?.startsWith('https://') ? (
                      <CopyButton label="Copier le lien de la démo" value={demo.demo} />
                    ) : (
                      <>
                        {demo.availability === 'pending'
                          ? 'Déploiement en cours.'
                          : demo.availability === 'failed'
                            ? 'Échec du déploiement.'
                            : demo.availability === 'inactive'
                              ? 'Démo inactive.'
                              : 'Aucune démo confirmée.'}{' '}
                        Consulte les captures dans les preuves Fleet si elles sont disponibles.
                      </>
                    )}
                  </p>
                )}
                <Button variant="outline" disabled={blocked} onClick={() => void load('demo')}>
                  Chercher une démo
                </Button>
              </>
            )}
            {section === 'Fichiers' && (
              <>
                <h3>
                  Fichiers · {files.length} sur {detail.changed}
                </h3>
                {fileTime && <p>Dernière page lue le {dateLabel(fileTime, now)}</p>}
                {files.map((file) => (
                  <Disclosure
                    key={file.path}
                    summary={file.path + ' · ' + (fileLabels[file.status] ?? file.status)}
                  >
                    {file.patch ? (
                      <pre className="overflow-auto rounded bg-secondary p-3 font-mono text-xs whitespace-pre-wrap">
                        {file.patch}
                      </pre>
                    ) : (
                      <p>Extrait indisponible</p>
                    )}
                    {file.patch && file.partial && <p>Extrait tronqué · 4 000 caractères maximum</p>}
                  </Disclosure>
                ))}
                {files.length < detail.changed &&
                  (files.length >= 3000 ? (
                    <p>Limite de 3 000 fichiers atteinte.</p>
                  ) : (
                    <Button variant="outline" disabled={blocked} onClick={() => void load('files')}>
                      {files.length ? 'Fichiers suivants' : 'Lire les fichiers'}
                    </Button>
                  ))}
              </>
            )}
          </>
        )}
      </section>
      <aside
        aria-label="État de la PR"
        className="flex flex-col gap-5 px-[clamp(1.25rem,1.8cqw,2.25rem)] pb-8 min-[64rem]:sticky min-[64rem]:top-0 min-[64rem]:h-[calc(100dvh-6.625rem)] min-[64rem]:max-h-[calc(100dvh-6.625rem)] min-[64rem]:overflow-y-auto min-[64rem]:border-l min-[64rem]:bg-surface-subtle overscroll-contain wrap-anywhere"
      >
        <div className="flex h-14 shrink-0 items-center gap-2 text-xs text-muted-foreground">
          <GitPullRequest aria-hidden className="size-4" />
          <h2 className="m-0 text-xs font-medium text-muted-foreground">État de la PR</h2>
        </div>
        <p className="m-0 text-base font-semibold tracking-tight text-foreground">{statusText(pr.fact)}</p>
        <div className={section === 'CI' ? 'pt-1 max-[64rem]:hidden' : 'pt-1'}>
          <div className="flex items-baseline justify-between gap-2">
            <h3 className="text-sm font-semibold text-foreground">CI GitHub</h3>
            {ciCounts && <span className="text-sm text-muted-foreground tabular-nums">{ciCounts}</span>}
          </div>
          <p className="mt-1 text-sm text-muted-foreground">
            {detail?.checks.partial
              ? 'Lecture partielle · ' + sample
              : detail?.checks.summary
                ? (checks[detail.checks.summary] ?? detail.checks.summary)
                : 'Bilan inconnu'}
          </p>
          {inspectorChecks.length > 0 && (
            <ul className="mt-3 space-y-2 text-[0.8125rem]">
              {inspectorChecks.map((check, i) => (
                <li key={check.name + ':' + i} className="flex items-start gap-2 text-foreground">
                  <span className="mt-0.5">
                    <CheckIcon status={check.status} />
                  </span>
                  <span className="min-w-0 flex-1 wrap-anywhere">
                    {check.name}
                    <span className="ml-1.5 text-xs text-muted-foreground">
                      · {checks[check.status] ?? check.status}
                    </span>
                  </span>
                </li>
              ))}
            </ul>
          )}
          {detail && detail.checks.items.length > 5 && (
            <Button variant="link" className="mt-2 px-0 text-sm" onClick={() => showSection('CI', true)}>
              Tous les contrôles lus
            </Button>
          )}
        </div>
        {linkedMission && (
          <div className="pt-1">
            <h3 className="text-sm font-semibold text-foreground">Mission liée</h3>
            <p className="mt-1 text-xs text-muted-foreground">
              {missionDisplay(linkedMission, scope.board).title} · {statusText(linkedMission.fact)}
            </p>
          </div>
        )}
        {(talkAbout || (discuss && linkedMission)) && (
          <div className="pt-1 max-[64rem]:order-first">
            <h3 className="text-sm font-semibold text-foreground">Chief of Staff</h3>
            <Button
              variant="soft"
              data-part="pr-discussion"
              className="mt-2.5 scroll-my-2"
              onClick={(event) => {
                setCommentHead(section === 'Commentaires' && detail ? pr.head ?? undefined : undefined);
                event.currentTarget.focus({ preventScroll: true });
                talkAbout
                  ? talkAbout.open({
                      label: `PR #${pr.number} · ${pr.repo}`,
                      canonical: `pr:${pr.repo}#${pr.number}`,
                    })
                  : linkedMission && discuss?.(linkedMission.id, linkedMission.name);
              }}
            >
              {talkAbout?.label ?? 'En parler à Fleet'}
              <ArrowUpRight aria-hidden className="size-3.5" />
            </Button>
          </div>
        )}
        {inspect && (
          <div className="pt-1">
            <h3 className="text-sm font-semibold text-foreground">Vérifications Fleet</h3>
            <Button
              variant="soft"
              className="mt-2.5"
              data-part="pr-result"
              onClick={(event) => {
                setCommentHead(section === 'Commentaires' && detail ? pr.head ?? undefined : undefined);
                event.currentTarget.focus({ preventScroll: true });
                inspect({ repo: pr.repo, number: pr.number });
              }}
            >
              Voir le résultat
            </Button>
          </div>
        )}
      </aside>
    </div>
  );
}
